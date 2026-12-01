// SPDX-License-Identifier: GPL-3.0-or-later
//! The Markup page and its drawing gestures.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::BTreeSet;
use std::sync::Arc;

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::deps::*;
use crate::markup::geometry::{Size, Transform};
use crate::markup::shape::{Point, Shape, drag_endpoint};
use crate::markup::state::MarkupState;
use crate::markup::stroke::{Stroke, smooth};
use crate::util::root::ParentWindow;
use crate::widgets::edit::LpMarkupOverlay;
use crate::widgets::{FitMode, LpImage};

use super::markup_tools::{Tool, ToolControls};

const ERASER_RADIUS: f64 = 8.;

#[derive(Debug)]
enum Gesture {
    Draw(Stroke),
    Erase {
        last: Point,
        radius: f64,
        strokes: Vec<Stroke>,
        hits: BTreeSet<usize>,
    },
}

impl Gesture {
    fn preview_stroke(stroke: &Stroke) -> Stroke {
        let mut stroke = stroke.clone();
        if matches!(stroke.shape, Shape::Pen | Shape::Highlighter) {
            stroke.points = smooth(&stroke.points);
        }
        stroke
    }
}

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
        pub(super) controls: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) tools: TemplateChild<adw::ToggleGroup>,
        #[template_child]
        pub(super) widths: TemplateChild<adw::ToggleGroup>,
        #[template_child]
        pub(super) colour: TemplateChild<gtk::MenuButton>,

        #[property(get, construct_only)]
        pub(super) original_image: OnceCell<LpImage>,
        #[property(get, construct_only)]
        pub(super) state: OnceCell<MarkupState>,

        pub(super) source_size: Cell<(f64, f64)>,
        pub(super) tool_controls: OnceCell<ToolControls>,
        pub(super) gesture: RefCell<Option<Gesture>>,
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
            // The edit pages always fill the view, enlarging small images.
            self.image.set_fit_mode(FitMode::LargeFit);

            if original.metadata().is_svg() {
                self.stack.set_visible_child_name("unsupported");
                self.controls.set_visible(false);
            }

            // Dragging on the Markup page draws; it must not pan the picture.
            self.image.set_drag_pan_enabled(false);
            self.image.set_cursor_from_name(Some("crosshair"));

            self.overlay.set_image(&self.image);
            self.overlay.set_state(&state);
            self.overlay.set_source_size(self.source_size.get());

            let controls = ToolControls::new(&obj, &self.tools, &self.widths, &self.colour);
            self.tool_controls
                .set(controls)
                .expect("markup controls are initialized once");

            state.connect_local(
                "changed",
                false,
                glib::clone!(
                    #[weak]
                    obj,
                    #[upgrade_or]
                    None,
                    move |_| {
                        obj.imp().cancel_drawing();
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
        fn unmap(&self) {
            self.cancel_drawing();
            self.parent_unmap();
        }
    }

    impl BinImpl for LpEditMarkup {}

    impl LpEditMarkup {
        fn connect_drawing(&self) {
            let obj = self.obj();
            let gesture = gtk::GestureDrag::builder()
                .button(1)
                .propagation_phase(gtk::PropagationPhase::Capture)
                .build();
            self.image.add_controller(gesture.clone());

            gesture.connect_drag_begin(glib::clone!(
                #[weak]
                obj,
                move |gesture, x, y| {
                    if obj.imp().begin_drawing((x, y)) {
                        gesture.set_state(gtk::EventSequenceState::Claimed);
                    } else {
                        gesture.set_state(gtk::EventSequenceState::Denied);
                    }
                }
            ));
            gesture.connect_drag_update(glib::clone!(
                #[weak]
                obj,
                move |gesture, x, y| obj.imp().update_drawing(gesture, (x, y), false)
            ));
            gesture.connect_drag_end(glib::clone!(
                #[weak]
                obj,
                move |gesture, x, y| {
                    let imp = obj.imp();
                    if !gesture.current_event().is_some_and(|event| {
                        matches!(
                            event.event_type(),
                            gdk::EventType::ButtonRelease | gdk::EventType::TouchEnd
                        )
                    }) {
                        imp.cancel_drawing();
                        return;
                    }
                    imp.update_drawing(gesture, (x, y), true);
                    imp.finish_drawing();
                }
            ));
            gesture.connect_cancel(glib::clone!(
                #[weak]
                obj,
                move |_, _| obj.imp().cancel_drawing()
            ));
        }

        fn begin_drawing(&self, widget_point: Point) -> bool {
            let obj = self.obj();
            if obj.is_svg() || !obj.is_active_page() {
                return false;
            }

            let transform = self.transform();
            let (x, y) = self.image.widget_to_img_coord(widget_point);
            let size = transform.final_size();
            if x < 0. || x >= size.width || y < 0. || y >= size.height {
                return false;
            }

            let point = transform.inverse((x, y));
            let controls = self.tool_controls.get().expect("markup controls");
            let zoom = self.zoom();
            let action = match controls.tool() {
                Tool::Draw(shape) => {
                    let stroke =
                        Stroke::new(vec![point], controls.width() / zoom, controls.color())
                            .with_shape(shape);
                    self.overlay.set_live_stroke(Some(stroke.clone()));
                    Gesture::Draw(stroke)
                }
                Tool::Eraser => Gesture::Erase {
                    last: point,
                    radius: ERASER_RADIUS / zoom,
                    strokes: obj.state().strokes(),
                    hits: BTreeSet::new(),
                },
            };
            self.gesture.replace(Some(action));
            self.extend_drawing(point, false, false);
            true
        }

        fn update_drawing(&self, gesture: &gtk::GestureDrag, (dx, dy): Point, last: bool) {
            if let Some((x, y)) = gesture.start_point() {
                let widget = (x + dx, y + dy);
                let point = self
                    .transform()
                    .inverse(self.image.widget_to_img_coord(widget));
                let shift = gesture
                    .current_event_state()
                    .contains(gdk::ModifierType::SHIFT_MASK);
                self.extend_drawing(point, shift, last);
            }
        }

        fn extend_drawing(&self, point: Point, shift: bool, finishing: bool) {
            match self.gesture.borrow_mut().as_mut() {
                Some(Gesture::Draw(stroke)) => {
                    match stroke.shape {
                        Shape::Pen | Shape::Highlighter => {
                            let previous = stroke.points[stroke.points.len() - 1];
                            let distance = (previous.0 - point.0).hypot(previous.1 - point.1);
                            if distance == 0. || (!finishing && distance < 0.6) {
                                return;
                            }
                            stroke.points.push(point);
                        }
                        Shape::Arrow | Shape::Rectangle => {
                            let transform = self.transform();
                            let start = transform.forward(stroke.points[0]);
                            let end = transform.forward(point);
                            let end = drag_endpoint(stroke.shape, start, end, shift);
                            stroke.points.truncate(1);
                            stroke.points.push(transform.inverse(end));
                        }
                    }
                    self.overlay
                        .set_live_stroke(Some(Gesture::preview_stroke(stroke)));
                }
                Some(Gesture::Erase {
                    last,
                    radius,
                    strokes,
                    hits,
                }) => {
                    let before = hits.len();
                    for (index, stroke) in strokes.iter().enumerate() {
                        if !hits.contains(&index) && stroke.touches(*last, point, *radius) {
                            hits.insert(index);
                        }
                    }
                    *last = point;
                    if before != hits.len() {
                        self.overlay.set_erase_preview(hits.clone());
                    }
                }
                None => {}
            }
        }

        fn finish_drawing(&self) {
            match self.gesture.take() {
                Some(Gesture::Draw(stroke)) => {
                    self.overlay.set_live_stroke(None);
                    self.obj()
                        .state()
                        .add_stroke(Gesture::preview_stroke(&stroke));
                }
                Some(Gesture::Erase { hits, .. }) => {
                    self.overlay.set_erase_preview(BTreeSet::new());
                    self.obj().state().erase(&hits);
                }
                None => {}
            }
        }

        pub(super) fn cancel_drawing(&self) {
            match self.gesture.take() {
                Some(Gesture::Draw(_)) => self.overlay.set_live_stroke(None),
                Some(Gesture::Erase { .. }) => self.overlay.set_erase_preview(BTreeSet::new()),
                None => {}
            }
        }

        fn transform(&self) -> Transform {
            let (width, height) = self.source_size.get();
            let operations = self.obj().edit_window().operations();
            Transform::new(operations.as_deref(), Size::new(width, height))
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

    pub(super) fn is_active_page(&self) -> bool {
        self.edit_window().is_markup_page()
    }
}
