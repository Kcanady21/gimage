// SPDX-License-Identifier: GPL-3.0-or-later

pub type Point = (f64, f64);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    #[default]
    Pen,
    Highlighter,
    Arrow,
    Rectangle,
}

impl Shape {
    pub(super) fn opacity(self) -> f64 {
        if self == Self::Highlighter { 0.4 } else { 1. }
    }
}

pub fn drag_endpoint(shape: Shape, from: Point, to: Point, shift: bool) -> Point {
    if !shift {
        return to;
    }

    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    match shape {
        Shape::Arrow => {
            let step = std::f64::consts::FRAC_PI_4;
            let angle = (dy.atan2(dx) / step).round() * step;
            let length = dx.hypot(dy);
            (from.0 + length * angle.cos(), from.1 + length * angle.sin())
        }
        Shape::Rectangle => {
            let side = dx.abs().max(dy.abs());
            (from.0 + side.copysign(dx), from.1 + side.copysign(dy))
        }
        _ => to,
    }
}

pub(super) fn rectangle(from: Point, to: Point) -> [Point; 4] {
    let (left, right) = (from.0.min(to.0), from.0.max(to.0));
    let (top, bottom) = (from.1.min(to.1), from.1.max(to.1));
    [(left, top), (right, top), (right, bottom), (left, bottom)]
}

pub(super) fn arrow_head(from: Point, tip: Point, width: f64) -> Option<(Point, [Point; 3])> {
    let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
    let length = dx.hypot(dy);
    if length == 0. {
        return None;
    }

    let (ux, uy) = (dx / length, dy / length);
    let head_length = (3. * width).min(length);
    let half_head_width = head_length * 0.55;
    let base = (tip.0 - ux * head_length, tip.1 - uy * head_length);
    let wing = (uy * half_head_width, -ux * half_head_width);
    let shaft_end = (
        base.0 + ux * head_length / 4.,
        base.1 + uy * head_length / 4.,
    );
    Some((
        shaft_end,
        [
            tip,
            (base.0 + wing.0, base.1 + wing.1),
            (base.0 - wing.0, base.1 - wing.1),
        ],
    ))
}

fn cross(a: Point, b: Point, p: Point) -> f64 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

fn distance_squared(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length_squared = dx * dx + dy * dy;
    let t = if length_squared > 0. {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length_squared).clamp(0., 1.)
    } else {
        0.
    };
    (p.0 - (a.0 + t * dx)).powi(2) + (p.1 - (a.1 + t * dy)).powi(2)
}

pub(super) fn segments_touch((a, b): (Point, Point), (c, d): (Point, Point), radius: f64) -> bool {
    let opposite = |x: f64, y: f64| (x < 0. && y > 0.) || (x > 0. && y < 0.);
    if opposite(cross(a, b, c), cross(a, b, d)) && opposite(cross(c, d, a), cross(c, d, b)) {
        return true;
    }

    let radius_squared = radius * radius;
    [
        distance_squared(a, c, d),
        distance_squared(b, c, d),
        distance_squared(c, a, b),
        distance_squared(d, a, b),
    ]
    .into_iter()
    .any(|distance| distance <= radius_squared)
}

pub(super) fn triangle_contains([a, b, c]: [Point; 3], p: Point) -> bool {
    let signs = [cross(a, b, p), cross(b, c, p), cross(c, a, p)];
    signs.iter().all(|&cross| cross >= 0.) || signs.iter().all(|&cross| cross <= 0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_head_scales_with_width_and_fits_short_arrows() {
        let (shaft, [tip, left, right]) = arrow_head((0., 0.), (30., 0.), 4.).unwrap();
        assert_eq!(tip, (30., 0.));
        assert_eq!(shaft, (21., 0.));
        assert_eq!((left.0, right.0), (18., 18.));
        assert!((left.1 + 6.6).abs() < 1e-9);
        assert_eq!(left.1, -right.1);
        assert_eq!(arrow_head((0., 0.), (2., 0.), 4.).unwrap().1[1].0, 0.);
        assert!(arrow_head((1., 1.), (1., 1.), 4.).is_none());
    }

    #[test]
    fn shift_snaps_arrow_and_squares_rectangle_in_all_quadrants() {
        for (x, y) in [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)] {
            let to = (x * 8., y * 6.);
            let snapped = drag_endpoint(Shape::Arrow, (0., 0.), to, true);
            assert!((snapped.0.abs() - snapped.1.abs()).abs() < 1e-9);
            assert!((snapped.0.hypot(snapped.1) - 10.).abs() < 1e-9);
            assert_eq!((snapped.0.signum(), snapped.1.signum()), (x, y));
            assert_eq!(
                drag_endpoint(Shape::Rectangle, (0., 0.), to, true),
                (x * 8., y * 8.)
            );
            assert_eq!(drag_endpoint(Shape::Arrow, (0., 0.), to, false), to);
        }
        let axis = drag_endpoint(Shape::Arrow, (0., 0.), (10., 1.), true);
        assert_eq!(axis.1, 0.);
    }

    #[test]
    fn rectangle_normalizes_backwards_drags() {
        assert_eq!(
            rectangle((7., 9.), (3., 2.)),
            [(3., 2.), (7., 2.), (7., 9.), (3., 9.)]
        );
    }
}
