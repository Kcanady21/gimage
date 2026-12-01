// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws markup strokes over an `LpImage` without taking input.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::{gdk, graphene, gsk};

use crate::deps::*;
use crate::markup::geometry::{Size, Transform};
use crate::markup::state::MarkupState;
use crate::markup::stroke::Stroke;
use crate::widgets::LpImage;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct LpMarkupOverlay {
        pub(super) image: OnceCell<LpImage>,
        pub(super) state: OnceCell<MarkupState>,
        pub(super) source_size: Cell<(f64, f64)>,
        pub(super) operations: RefCell<Option<Arc<glycin::Operations>>>,
        pub(super) live_stroke: RefCell<Option<Stroke>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for LpMarkupOverlay {
        const NAME: &'static str = "GimageMarkupOverlay";
        type Type = super::LpMarkupOverlay;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for LpMarkupOverlay {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();

            // The overlay only draws. Events must reach the LpImage below, so
            // scrolling and the drawing gesture both work there.
            obj.set_can_target(false);
            obj.set_focusable(false);
        }
    }

    impl WidgetImpl for LpMarkupOverlay {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let Some(image) = self.image.get() else {
                return;
            };
            let Some(state) = self.state.get() else {
                return;
            };

            let (origin_x, origin_y) = image.widget_to_img_coord((0., 0.));
            let (one_x, _) = image.widget_to_img_coord((1., 0.));
            let zoom = 1. / (one_x - origin_x);
            // The overlay is a sibling of the scrolled window. The image is
            // normally at (0,0) inside it, but an RTL scrollbar can shift it.
            let (image_x, image_y) = image
                .compute_point(&*self.obj(), &graphene::Point::new(0., 0.))
                .map(|point| (point.x() as f64, point.y() as f64))
                .unwrap_or((0., 0.));

            if !zoom.is_finite() || zoom <= 0. {
                return;
            }

            let source_size = self.source_size.get();
            let source_size = Size::new(source_size.0, source_size.1);
            if source_size.width <= 0. || source_size.height <= 0. {
                return;
            }

            let operations = self.operations.borrow();
            let transform = Transform::new(operations.as_deref(), source_size);
            let final_size = transform.final_size();

            if final_size.width <= 0. || final_size.height <= 0. {
                return;
            }

            let strokes = state.strokes();
            let live_stroke = self.live_stroke.borrow();

            snapshot.save();
            snapshot.translate(&graphene::Point::new(
                (image_x - origin_x * zoom) as f32,
                (image_y - origin_y * zoom) as f32,
            ));
            snapshot.scale(zoom as f32, zoom as f32);
            snapshot.push_clip(&graphene::Rect::new(
                0.,
                0.,
                final_size.width as f32,
                final_size.height as f32,
            ));

            for stroke in &strokes {
                draw_stroke(snapshot, &transform, stroke);
            }
            if let Some(stroke) = &*live_stroke {
                draw_stroke(snapshot, &transform, stroke);
            }

            snapshot.pop();
            snapshot.restore();
        }
    }

    fn draw_stroke(snapshot: &gtk::Snapshot, transform: &Transform, stroke: &Stroke) {
        if stroke.points.is_empty() {
            return;
        }

        let (r, g, b) = stroke.color;
        let color = gdk::RGBA::new(r as f32, g as f32, b as f32, 1.);

        if stroke.points.len() == 1 {
            let (x, y) = transform.forward(stroke.points[0]);
            let width = stroke.width;
            snapshot.append_color(
                &color,
                &graphene::Rect::new(
                    (x - width / 2.) as f32,
                    (y - width / 2.) as f32,
                    width as f32,
                    width as f32,
                ),
            );
            return;
        }

        let builder = gsk::PathBuilder::new();
        let (x, y) = transform.forward(stroke.points[0]);
        builder.move_to(x as f32, y as f32);

        for point in stroke.points.iter().skip(1) {
            let (x, y) = transform.forward(*point);
            builder.line_to(x as f32, y as f32);
        }

        let path = builder.to_path();
        let gsk_stroke = gsk::Stroke::new(stroke.width as f32);
        gsk_stroke.set_line_cap(gsk::LineCap::Round);
        gsk_stroke.set_line_join(gsk::LineJoin::Round);

        snapshot.append_stroke(&path, &gsk_stroke, &color);
    }
}

glib::wrapper! {
    pub struct LpMarkupOverlay(ObjectSubclass<imp::LpMarkupOverlay>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for LpMarkupOverlay {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl LpMarkupOverlay {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_image(&self, image: &LpImage) {
        let imp = self.imp();
        if imp.image.set(image.clone()).is_err() {
            return;
        }

        image.connect_notify_local(
            Some("zoom"),
            glib::clone!(
                #[weak(rename_to = overlay)]
                self,
                move |_, _| overlay.queue_draw()
            ),
        );

        let hadj = image.hadj();
        hadj.connect_value_changed(glib::clone!(
            #[weak(rename_to = overlay)]
            self,
            move |_| overlay.queue_draw()
        ));

        let vadj = image.vadj();
        vadj.connect_value_changed(glib::clone!(
            #[weak(rename_to = overlay)]
            self,
            move |_| overlay.queue_draw()
        ));
    }

    pub fn set_state(&self, state: &MarkupState) {
        let imp = self.imp();
        if imp.state.set(state.clone()).is_err() {
            return;
        }

        state.connect_local(
            "changed",
            false,
            glib::clone!(
                #[weak(rename_to = overlay)]
                self,
                #[upgrade_or]
                None,
                move |_| {
                    overlay.queue_draw();
                    None
                }
            ),
        );
    }

    pub fn set_source_size(&self, size: (f64, f64)) {
        self.imp().source_size.set(size);
        self.queue_draw();
    }

    pub fn set_operations(&self, operations: Option<Arc<glycin::Operations>>) {
        self.imp().operations.replace(operations);
        self.queue_draw();
    }

    pub fn set_live_stroke(&self, stroke: Option<Stroke>) {
        self.imp().live_stroke.replace(stroke);
        self.queue_draw();
    }
}
