// SPDX-License-Identifier: GPL-3.0-or-later
//! Strokes: what a mark is, how it is smoothed, and how it is drawn into
//! pixels on save.

use std::borrow::Cow;

use cairo::{Context, Format, ImageSurface};

use super::geometry::{Size, Transform};
use super::shape::{Point, Shape, arrow_head, rectangle, segments_touch, triangle_contains};

/// One freehand stroke or geometric mark.
///
/// `points` are in oriented original image pixels. `width` is in the same
/// unit, converted from screen pixels when the stroke starts, so a stroke
/// keeps the thickness it had when it was drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub shape: Shape,
    pub points: Vec<Point>,
    pub width: f64,
    pub color: (f64, f64, f64),
}

impl Stroke {
    pub fn new(points: Vec<(f64, f64)>, width: f64, color: (f64, f64, f64)) -> Self {
        Self {
            shape: Shape::Pen,
            points,
            width,
            color,
        }
    }

    pub fn with_shape(mut self, shape: Shape) -> Self {
        self.shape = shape;
        self
    }

    fn outline(&self) -> (Cow<'_, [Point]>, bool, Option<[Point; 3]>) {
        if let [from, to] = self.points.as_slice() {
            match self.shape {
                Shape::Rectangle if from != to => {
                    return (Cow::Owned(rectangle(*from, *to).to_vec()), true, None);
                }
                Shape::Arrow => {
                    if let Some((end, head)) = arrow_head(*from, *to, self.render_width()) {
                        return (Cow::Owned(vec![*from, end]), false, Some(head));
                    }
                }
                _ => {}
            }
        }

        (Cow::Borrowed(&self.points), false, None)
    }

    /// Bounds of the painted shape, with padding for antialiasing.
    pub fn bounds(&self) -> Option<(Point, Point)> {
        let (outline, _, head) = self.outline();
        let mut points = outline.iter().copied().chain(head.into_iter().flatten());
        let first = points.next()?;
        let (low, high) = points.fold((first, first), |(low, high), (x, y)| {
            ((low.0.min(x), low.1.min(y)), (high.0.max(x), high.1.max(y)))
        });
        let pad = self.render_width() / 2. + 2.;
        Some(((low.0 - pad, low.1 - pad), (high.0 + pad, high.1 + pad)))
    }

    /// Whether a swept eraser touches the painted outline or filled head.
    pub fn touches(&self, from: Point, to: Point, radius: f64) -> bool {
        let sweep = (from, to);
        let (outline, closed, head) = self.outline();
        let outline_radius = radius + self.render_width() / 2.;

        if let [point] = outline.as_ref() {
            return segments_touch(sweep, (*point, *point), outline_radius);
        }

        if outline
            .windows(2)
            .any(|edge| segments_touch(sweep, (edge[0], edge[1]), outline_radius))
            || (closed
                && segments_touch(
                    sweep,
                    (outline[outline.len() - 1], outline[0]),
                    outline_radius,
                ))
        {
            return true;
        }

        head.is_some_and(|head| {
            triangle_contains(head, from)
                || triangle_contains(head, to)
                || (0..3).any(|i| segments_touch(sweep, (head[i], head[(i + 1) % 3]), radius))
        })
    }

    /// The width actually painted, in image pixels.
    ///
    /// A mark is never thinner than one image pixel: below that, the saved
    /// mark is only a faint fraction of a pixel while a vector line looks
    /// crisp. One pixel looks blocky on a tiny image but is the same on screen
    /// and in the file.
    pub fn render_width(&self) -> f64 {
        self.width.max(1.)
    }

    /// The same stroke mapped into the previewed image space.
    pub fn transformed(&self, transform: &Transform) -> Self {
        Self {
            points: self
                .points
                .iter()
                .map(|&point| transform.forward(point))
                .collect(),
            shape: self.shape,
            width: self.width,
            color: self.color,
        }
    }
}

/// Light smoothing for freehand input.
///
/// One pass of a 1–2–1 average moves every interior point a quarter of the
/// way towards the midpoint of its neighbours. Endpoints stay put, so the
/// stroke still starts and ends where the pointer did. A perfectly straight
/// run is unchanged.
pub fn smooth(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut result = points.to_vec();

    if points.len() < 3 {
        return result;
    }

    for i in 1..points.len() - 1 {
        let (x0, y0) = points[i - 1];
        let (x1, y1) = points[i];
        let (x2, y2) = points[i + 1];

        result[i] = ((x0 + 2. * x1 + x2) / 4., (y0 + 2. * y1 + y2) / 4.);
    }

    result
}

/// Draw one mark into a Cairo context whose user space is image pixels.
pub fn draw_cairo(context: &Context, stroke: &Stroke) {
    let (r, g, b) = stroke.color;
    let width = stroke.render_width();
    let (outline, closed, head) = stroke.outline();
    let Some((&(x, y), rest)) = outline.split_first() else {
        return;
    };

    context.set_source_rgba(r, g, b, stroke.shape.opacity());
    context.set_line_width(width);
    context.set_line_cap(cairo::LineCap::Round);
    context.set_line_join(cairo::LineJoin::Round);

    if rest.iter().all(|&point| point == (x, y)) {
        context.arc(x, y, width / 2., 0., std::f64::consts::TAU);
        let _ = context.fill();
    } else {
        context.move_to(x, y);
        for &(x, y) in rest {
            context.line_to(x, y);
        }
        if closed {
            context.close_path();
        }
        // One Cairo stroke composites its coverage once, including where
        // a translucent highlighter intersects itself.
        let _ = context.stroke();
    }

    if let Some([tip, left, right]) = head {
        context.move_to(tip.0, tip.1);
        context.line_to(left.0, left.1);
        context.line_to(right.0, right.1);
        context.close_path();
        let _ = context.fill();
    }
}

/// Render strokes onto a fresh image surface. Used by the save pipeline and
/// by the pixel tests.
pub fn render_strokes(
    width: u32,
    height: u32,
    strokes: &[Stroke],
    background: (f64, f64, f64),
) -> Result<ImageSurface, cairo::Error> {
    let surface = ImageSurface::create(Format::ARgb32, width as i32, height as i32)?;
    let context = Context::new(&surface)?;

    context.set_source_rgb(background.0, background.1, background.2);
    context.paint()?;

    for stroke in strokes {
        draw_cairo(&context, stroke);
    }

    surface.flush();
    Ok(surface)
}

/// Render strokes into the **previewed** image space, without a background.
///
/// The save path draws each stroke at full resolution and then applies the
/// session's crop, mirror and rotate to the surface. Those operations are
/// rigid (and a crop only clips), so drawing the points already mapped through
/// [`Transform::forward`] onto a surface of the final size produces the same
/// pixels. The Markup page shows this layer, which is what makes its preview
/// identical to the saved file.
pub fn render_transformed_strokes(
    final_size: Size,
    transform: &Transform,
    strokes: &[Stroke],
) -> Result<ImageSurface, cairo::Error> {
    let width = final_size.width.round().max(1.) as i32;
    let height = final_size.height.round().max(1.) as i32;
    let surface = ImageSurface::create(Format::ARgb32, width, height)?;
    let context = Context::new(&surface)?;

    for stroke in strokes {
        draw_cairo(&context, &stroke.transformed(transform));
    }

    surface.flush();
    Ok(surface)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(surface: &mut ImageSurface, x: i32, y: i32) -> [u8; 4] {
        let stride = surface.stride() as usize;
        let data = surface.data().unwrap();
        let offset = y as usize * stride + x as usize * 4;
        [
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ]
    }

    #[test]
    fn smoothing_keeps_endpoints_and_straight_lines() {
        let straight = [(0., 0.), (5., 5.), (10., 10.), (15., 15.)];
        assert_eq!(smooth(&straight), straight);

        let spike = [(0., 0.), (10., 20.), (20., 0.)];
        let smoothed = smooth(&spike);
        assert_eq!(smoothed.len(), spike.len());
        assert_eq!(smoothed[0], spike[0]);
        assert_eq!(smoothed[2], spike[2]);
        assert!(smoothed[1].1 < spike[1].1);
        assert!(smoothed[1].1 > 0.);
    }

    #[test]
    fn a_stroke_lands_on_the_expected_pixels() {
        let stroke = Stroke::new(vec![(5., 20.), (35., 20.)], 6., (1., 0., 0.));
        let mut surface = render_strokes(40, 40, &[stroke], (0., 0., 0.)).unwrap();

        let middle = pixel(&mut surface, 20, 20);
        assert_eq!(middle, [0, 0, 255, 255]);

        let corner = pixel(&mut surface, 0, 0);
        assert_eq!(corner, [0, 0, 0, 255]);

        // The round cap reaches a little above the line.
        let above = pixel(&mut surface, 20, 17);
        assert_eq!(above, [0, 0, 255, 255]);
    }

    #[test]
    fn a_single_point_is_a_dot() {
        let stroke = Stroke::new(vec![(20., 20.)], 8., (1., 0., 0.));
        let mut surface = render_strokes(40, 40, &[stroke], (0., 0., 0.)).unwrap();
        assert_eq!(pixel(&mut surface, 20, 20), [0, 0, 255, 255]);
    }

    #[test]
    fn a_highlighter_crossing_has_one_alpha() {
        let mark = Stroke::new(
            vec![(5., 5.), (35., 35.), (35., 5.), (5., 35.)],
            6.,
            (1., 0., 0.),
        )
        .with_shape(Shape::Highlighter);
        let mut surface = render_strokes(40, 40, &[mark], (0., 0., 0.)).unwrap();
        let single = pixel(&mut surface, 12, 12);
        assert_eq!(single[2], 102);
        assert_eq!(pixel(&mut surface, 20, 20), single);
    }

    #[test]
    fn eraser_tests_the_swept_path_against_painted_shapes() {
        let line = Stroke::new(vec![(0., 0.), (30., 0.)], 10., (0., 0., 0.));
        assert!(line.touches((12., 6.), (22., 6.), 1.));
        assert!(!line.touches((12., 7.), (22., 7.), 1.));
        assert!(line.touches((15., 40.), (15., -40.), 0.));
        assert!(!line.touches((100., 0.), (120., 0.), 1.));

        let rect =
            Stroke::new(vec![(0., 0.), (30., 30.)], 2., (0., 0., 0.)).with_shape(Shape::Rectangle);
        assert!(!rect.touches((15., 15.), (10., 20.), 1.));
        assert!(rect.touches((-10., 15.), (5., 15.), 1.));

        let arrow = line.with_shape(Shape::Arrow);
        assert!(arrow.touches((4., 11.), (4., 11.), 1.));
        assert!(!arrow.touches((22., 11.), (22., 11.), 1.));
    }

    #[test]
    fn a_sub_pixel_width_is_at_least_one_pixel() {
        assert_eq!(Stroke::new(vec![], 0.17, (1., 0., 0.)).render_width(), 1.);
        assert_eq!(Stroke::new(vec![], 5., (1., 0., 0.)).render_width(), 5.);

        let stroke = Stroke::new(vec![(5., 20.), (35., 20.)], 0.17, (1., 0., 0.));
        let mut surface = render_strokes(40, 40, &[stroke], (0., 0., 0.)).unwrap();

        // One image pixel is solid, not a faint fraction.
        let middle = pixel(&mut surface, 20, 20);
        assert!(
            middle[2] > 100,
            "a 0.17 px stroke must be at least a full pixel, got {middle:?}"
        );
        assert!(middle[0] < 60, "expected red, got {middle:?}");
    }
}
