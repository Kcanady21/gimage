// SPDX-License-Identifier: GPL-3.0-or-later
//! The Markup page: the image, the pen, and undo/redo.
//!
//! M3a draws a freehand stroke in red at one width. The strokes themselves
//! live in `MarkupState`, shared with the Crop page's preview overlay.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::deps::*;
use crate::markup::geometry::{Size, Transform};
use crate::markup::state::MarkupState;
use crate::markup::stroke::{Stroke, smooth};
use crate::util::root::ParentWindow;
use crate::widgets::edit::LpMarkupOverlay;
use crate::widgets::{FitMode, LpImage};

const STROKE_COLOR: (f64, f64, f64) = (1., 0.16, 0.16);
const STROKE_WIDTH_SCREEN: f64 = 5.;

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate, glib::Properties)]
    #[properties(wrapper_type = super::LpEditMarkup)]
    #[template(file = "markup.ui")]
    pub struct LpEditMarkup {
        #[template_child]
        pub(super) stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub(super) image: TemplateChild<LpImage>,
        #[template_child]
        pub(super) overlay: TemplateChild<LpMarkupOverlay>,
        #[template_child]
        pub(super) undo: TemplateChild<gtk::Button>,
        #[template_child]
        pub(super) redo: TemplateChild<gtk::Button>,

        #[property(get, construct_only)]
        pub(super) original_image: OnceCell<LpImage>,
        #[property(get, construct_only)]
        pub(super) state: OnceCell<MarkupState>,

        pub(super) source_size: Cell<(f64, f64)>,
        pub(super) live_stroke: RefCell<Option<Stroke>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LpEditMarkup {
        const NAME: &'static str = "GimageEditMarkup";
        type Type = super::LpEditMarkup;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            Self::bind_template(klass);
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for LpEditMarkup {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let original = obj.original_image();
            let state = obj.state();

            let (width, height) = original.image_size();
            self.source_size.set((width as f64, height as f64));

            self.image.duplicate_from(&original);
            // The edit pages always fill the view, enlarging small images,
            // whatever the "Enlarge Small Images" setting says.
            self.image.set_fit_mode(FitMode::LargeFit);

            if original.metadata().is_svg() {
                self.stack.set_visible_child_name("unsupported");
            }

            // Dragging on the Markup page draws; it must not pan the picture.
            self.image.set_drag_pan_enabled(false);
            self.image.set_cursor_from_name(Some("crosshair"));

            self.overlay.set_image(&self.image);
            self.overlay.set_state(&state);
            self.overlay.set_source_size(self.source_size.get());

            self.undo.set_sensitive(state.can_undo());
            self.redo.set_sensitive(state.can_redo());

            state.connect_local(
                "changed",
                false,
                glib::clone!(
                    #[weak]
                    obj,
                    #[upgrade_or]
                    None,
                    move |_| {
                        let imp = obj.imp();
                        let state = obj.state();
                        imp.undo.set_sensitive(state.can_undo());
                        imp.redo.set_sensitive(state.can_redo());
                        None
                    }
                ),
            );

            self.connect_drawing();
        }
    }

    impl WidgetImpl for LpEditMarkup {
        fn root(&self) {
            self.parent_root();
            let obj = self.obj();

            self.overlay.set_operations(obj.edit_window().operations());
            self.overlay.set_source_size(self.source_size.get());
        }
    }

    impl BinImpl for LpEditMarkup {}

    impl LpEditMarkup {
        fn connect_drawing(&self) {
            let obj = self.obj();
            let gesture = gtk::GestureDrag::builder().button(1).build();
            self.image.add_controller(gesture.clone());

            gesture.connect_drag_begin(glib::clone!(
                #[weak]
                obj,
                move |gesture, start_x, start_y| {
                    let imp = obj.imp();

                    if obj.original_image().metadata().is_svg() {
                        gesture.set_state(gtk::EventSequenceState::Denied);
                        return;
                    }

                    let point = imp.to_stroke_point((start_x, start_y));
                    // A mark is never thinner than one image pixel: on a tiny
                    // image shown at a high zoom, 5 screen pixels would
                    // otherwise save as a faint fraction of a pixel.
                    let width = (STROKE_WIDTH_SCREEN / imp.zoom()).max(1.);

                    let stroke = Stroke::new(vec![point], width, STROKE_COLOR);
                    imp.live_stroke.replace(Some(stroke.clone()));
                    imp.overlay.set_live_stroke(Some(stroke));
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                }
            ));

            gesture.connect_drag_update(glib::clone!(
                #[weak]
                obj,
                move |gesture, offset_x, offset_y| {
                    let imp = obj.imp();
                    let Some((start_x, start_y)) = gesture.start_point() else {
                        return;
                    };

                    let point = imp.to_stroke_point((start_x + offset_x, start_y + offset_y));

                    let mut live = imp.live_stroke.borrow_mut();
                    let Some(stroke) = live.as_mut() else {
                        return;
                    };

                    if let Some(last) = stroke.points.last()
                        && (last.0 - point.0).hypot(last.1 - point.1) < 0.6
                    {
                        return;
                    }

                    stroke.points.push(point);
                    let stroke = stroke.clone();
                    drop(live);

                    imp.overlay.set_live_stroke(Some(stroke));
                }
            ));

            gesture.connect_drag_end(glib::clone!(
                #[weak]
                obj,
                move |_, _, _| {
                    let imp = obj.imp();
                    let Some(stroke) = imp.live_stroke.take() else {
                        return;
                    };

                    imp.overlay.set_live_stroke(None);

                    let points = if stroke.points.len() >= 3 {
                        smooth(&stroke.points)
                    } else {
                        stroke.points
                    };

                    obj.state().add_stroke(Stroke { points, ..stroke });
                }
            ));
        }

        /// Convert a point in the image widget to original image pixels.
        fn to_stroke_point(&self, point: (f64, f64)) -> (f64, f64) {
            let (x, y) = self.image.widget_to_img_coord(point);
            let (width, height) = self.source_size.get();
            let operations = self.obj().edit_window().operations();

            Transform::new(operations.as_deref(), Size::new(width, height)).inverse((x, y))
        }

        /// Screen pixels per image pixel.
        fn zoom(&self) -> f64 {
            let (x0, _) = self.image.widget_to_img_coord((0., 0.));
            let (x1, _) = self.image.widget_to_img_coord((1., 0.));
            let zoom = 1. / (x1 - x0);

            if zoom.is_finite() && zoom > 0. {
                zoom
            } else {
                1.
            }
        }
    }
}

glib::wrapper! {
    pub struct LpEditMarkup(ObjectSubclass<imp::LpEditMarkup>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Buildable, gtk::Accessible, gtk::ConstraintTarget;
}

impl LpEditMarkup {
    pub fn new(original_image: LpImage, state: &MarkupState) -> Self {
        glib::Object::builder()
            .property("original-image", original_image)
            .property("state", state)
            .build()
    }

    pub fn image(&self) -> LpImage {
        self.imp().image.clone()
    }

    pub fn source_size(&self) -> (f64, f64) {
        self.imp().source_size.get()
    }

    pub fn set_operations(&self, operations: Option<Arc<glycin::Operations>>) {
        self.imp().overlay.set_operations(operations.clone());
        if let Err(err) = self.imp().image.set_operations(operations) {
            tracing::warn!("Failed to apply editing operations to the Markup page: {err}");
        }
    }

    pub fn is_svg(&self) -> bool {
        self.original_image().metadata().is_svg()
    }

    pub fn queue_markup_draw(&self) {
        self.imp().overlay.queue_draw();
    }
}
