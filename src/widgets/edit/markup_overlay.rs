// SPDX-License-Identifier: GPL-3.0-or-later
//! Draws markup strokes over an `LpImage` without taking input.
//!
//! The marks are rendered with the same Cairo code and settings as the save
//! path, into the image's own pixel grid (after the session's crop, rotate and
//! flip). The resulting layer is then scaled exactly like the picture. That
//! makes what the Markup page shows the same as the saved file, including the
//! blocky one-pixel minimum width on a tiny image.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;
use std::time::Instant;

use adw::prelude::*;
use adw::subclass::prelude::*;
use cairo::{Context as CairoContext, Format, ImageSurface};
use gtk::{gdk, graphene, gsk};

use crate::deps::*;
use crate::markup::geometry::{Size, Transform};
use crate::markup::state::MarkupState;
use crate::markup::stroke::{Stroke, draw_cairo, render_transformed_strokes};
use crate::widgets::LpImage;

/// The committed marks, rendered once at image resolution.
#[derive(Debug)]
struct MarkLayer {
    texture: gdk::Texture,
}

/// The stroke currently being drawn, rendered only in its own bounding box.
#[derive(Debug)]
struct LiveLayer {
    texture: gdk::Texture,
    bounds: graphene::Rect,
}

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct LpMarkupOverlay {
        pub(super) image: OnceCell<LpImage>,
        pub(super) state: OnceCell<MarkupState>,
        pub(super) source_size: Cell<(f64, f64)>,
        pub(super) operations: RefCell<Option<Arc<glycin::Operations>>>,
        pub(super) live_stroke: RefCell<Option<Stroke>>,
        pub(super) committed_layer: RefCell<Option<MarkLayer>>,
        pub(super) committed_dirty: Cell<bool>,
        pub(super) live_layer: RefCell<Option<LiveLayer>>,
        pub(super) live_dirty: Cell<bool>,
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

            let (origin_x, _) = image.widget_to_img_coord((0., 0.));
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

            if self.committed_dirty.get() {
                let started = Instant::now();
                let strokes = state.strokes();
                let layer = build_committed_layer(final_size, &transform, &strokes);
                tracing::trace!(
                    "Markup layer: {} stroke(s), {}x{}, built in {:.2} ms",
                    strokes.len(),
                    final_size.width,
                    final_size.height,
                    started.elapsed().as_secs_f64() * 1000.,
                );
                self.committed_layer.replace(layer);
                self.committed_dirty.set(false);
            }

            if self.live_dirty.get() {
                let live = self.live_stroke.borrow();
                let started = Instant::now();
                let layer = live
                    .as_ref()
                    .and_then(|stroke| build_live_layer(final_size, &transform, stroke));
                if live.is_some() {
                    tracing::trace!(
                        "Markup live layer: built in {:.2} ms",
                        started.elapsed().as_secs_f64() * 1000.,
                    );
                }
                drop(live);
                self.live_layer.replace(layer);
                self.live_dirty.set(false);
            }

            let filter = if zoom < 1. {
                // Same filter as the image's texture at this zoom.
                gsk::ScalingFilter::Trilinear
            } else {
                gsk::ScalingFilter::Nearest
            };

            // Match `LpImage::snapshot` exactly, including its pixel rounding,
            // so the mark layer sits on the same pixels as the picture.
            let hadj = image.hadj();
            let vadj = image.vadj();
            let (display_width, display_height) = image.displayed_size();
            let content_x = -(hadj.value() - (hadj.upper() - display_width) / 2.);
            let content_y = -(vadj.value() - (vadj.upper() - display_height) / 2.);
            let origin_screen_x =
                image_x + image.round_app_px(content_x) + image.image_rendering_x();
            let origin_screen_y =
                image_y + image.round_app_px(content_y) + image.image_rendering_y();
            // The image draws its texture at this rounded size, so the mark
            // layer must use the same destination rectangle. Scaling a
            // texture node with `snapshot.scale` would filter it again and
            // blur the one-pixel mark instead of showing the saved pixels.
            let draw_width = image.image_rendering_width();
            let draw_height = image.image_rendering_height();

            snapshot.save();
            snapshot.push_clip(&graphene::Rect::new(
                origin_screen_x as f32,
                origin_screen_y as f32,
                draw_width as f32,
                draw_height as f32,
            ));

            if let Some(layer) = &*self.committed_layer.borrow() {
                snapshot.append_scaled_texture(
                    &layer.texture,
                    filter,
                    &graphene::Rect::new(
                        origin_screen_x as f32,
                        origin_screen_y as f32,
                        draw_width as f32,
                        draw_height as f32,
                    ),
                );
            }

            if let Some(layer) = &*self.live_layer.borrow() {
                let scale_x = draw_width / final_size.width;
                let scale_y = draw_height / final_size.height;
                snapshot.append_scaled_texture(
                    &layer.texture,
                    filter,
                    &graphene::Rect::new(
                        (origin_screen_x + layer.bounds.x() as f64 * scale_x) as f32,
                        (origin_screen_y + layer.bounds.y() as f64 * scale_y) as f32,
                        (layer.bounds.width() as f64 * scale_x) as f32,
                        (layer.bounds.height() as f64 * scale_y) as f32,
                    ),
                );
            }

            snapshot.pop();
            snapshot.restore();
        }
    }

    /// Render all committed strokes at the previewed image's resolution.
    fn build_committed_layer(
        final_size: Size,
        transform: &Transform,
        strokes: &[Stroke],
    ) -> Option<MarkLayer> {
        let mut surface = render_transformed_strokes(final_size, transform, strokes).ok()?;
        let texture = texture_from_surface(&mut surface)?;

        Some(MarkLayer { texture })
    }

    /// Render only the stroke in progress, in the box it touches.
    fn build_live_layer(
        final_size: Size,
        transform: &Transform,
        stroke: &Stroke,
    ) -> Option<LiveLayer> {
        let mapped = stroke.transformed(transform);

        if mapped.points.is_empty() {
            return None;
        }

        let width = mapped.render_width();
        let margin = width / 2. + 2.;

        let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
        let (mut max_x, mut max_y) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (x, y) in &mapped.points {
            min_x = min_x.min(*x);
            min_y = min_y.min(*y);
            max_x = max_x.max(*x);
            max_y = max_y.max(*y);
        }

        let x0 = (min_x - margin).floor().clamp(0., final_size.width);
        let y0 = (min_y - margin).floor().clamp(0., final_size.height);
        let x1 = (max_x + margin).ceil().clamp(0., final_size.width);
        let y1 = (max_y + margin).ceil().clamp(0., final_size.height);

        if x1 <= x0 || y1 <= y0 {
            return None;
        }

        let surface_width = (x1 - x0) as i32;
        let surface_height = (y1 - y0) as i32;
        let mut surface =
            ImageSurface::create(Format::ARgb32, surface_width, surface_height).ok()?;
        {
            let context = CairoContext::new(&surface).ok()?;
            context.translate(-x0, -y0);
            draw_cairo(&context, &mapped);
        }
        surface.flush();

        let texture = texture_from_surface(&mut surface)?;

        Some(LiveLayer {
            texture,
            bounds: graphene::Rect::new(
                x0 as f32,
                y0 as f32,
                surface_width as f32,
                surface_height as f32,
            ),
        })
    }

    /// Copy a Cairo ARGB surface into a GDK texture.
    fn texture_from_surface(surface: &mut ImageSurface) -> Option<gdk::Texture> {
        surface.flush();

        let width = surface.width();
        let height = surface.height();
        let stride = surface.stride() as usize;
        let row_bytes = width as usize * 4;
        let data = surface.data().ok()?;

        let mut pixels = Vec::with_capacity(row_bytes * height as usize);
        for y in 0..height as usize {
            pixels.extend_from_slice(&data[y * stride..y * stride + row_bytes]);
        }
        drop(data);

        let bytes = glib::Bytes::from_owned(pixels);
        let format = if cfg!(target_endian = "little") {
            // Cairo's ARGB32 is premultiplied BGRA on a little-endian desktop.
            gdk::MemoryFormat::B8g8r8a8Premultiplied
        } else {
            gdk::MemoryFormat::A8r8g8b8Premultiplied
        };

        Some(
            gdk::MemoryTexture::new(width, height, format, &bytes, row_bytes)
                .upcast::<gdk::Texture>(),
        )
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
                    let imp = overlay.imp();
                    imp.committed_dirty.set(true);
                    overlay.queue_draw();
                    None
                }
            ),
        );
    }

    pub fn set_source_size(&self, size: (f64, f64)) {
        let imp = self.imp();
        imp.source_size.set(size);
        imp.committed_dirty.set(true);
        imp.live_dirty.set(true);
        self.queue_draw();
    }

    pub fn set_operations(&self, operations: Option<Arc<glycin::Operations>>) {
        let imp = self.imp();
        imp.operations.replace(operations);
        imp.committed_dirty.set(true);
        imp.live_dirty.set(true);
        self.queue_draw();
    }

    pub fn set_live_stroke(&self, stroke: Option<Stroke>) {
        let imp = self.imp();
        imp.live_stroke.replace(stroke);
        imp.live_dirty.set(true);
        self.queue_draw();
    }
}
