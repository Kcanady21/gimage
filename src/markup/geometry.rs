// SPDX-License-Identifier: GPL-3.0-or-later
//! Mapping between stroke coordinates and the previewed image.
//!
//! The mapping mirrors `src/editing/preview.rs`: a clip moves the origin and
//! shrinks the image, a mirror flips around the current width or height, and
//! a rotation turns the image by a multiple of 90° counter-clockwise. Keeping
//! this in pure functions lets the screen overlay and the full-resolution save
//! use the same rule, and makes the arithmetic testable.

use glycin::Operations;
use gufo::common::orientation::Rotation;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

impl Size {
    pub fn new(width: f64, height: f64) -> Self {
        Self { width, height }
    }

    fn rotated(self) -> Self {
        Self {
            width: self.height,
            height: self.width,
        }
    }
}

/// One of the operations the edit window can preview.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EditOp {
    Clip {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    MirrorHorizontally,
    MirrorVertically,
    Rotate(Rotation),
}

impl EditOp {
    fn apply(self, size: Size, (x, y): (f64, f64)) -> (Size, (f64, f64)) {
        match self {
            Self::Clip {
                x: clip_x,
                y: clip_y,
                width,
                height,
            } => (Size::new(width, height), (x - clip_x, y - clip_y)),
            Self::MirrorHorizontally => (size, (size.width - x, y)),
            Self::MirrorVertically => (size, (x, size.height - y)),
            Self::Rotate(rotation) => match rotation {
                Rotation::_0 => (size, (x, y)),
                Rotation::_90 => (size.rotated(), (y, size.width - x)),
                Rotation::_180 => (size, (size.width - x, size.height - y)),
                Rotation::_270 => (size.rotated(), (size.height - y, x)),
            },
        }
    }

    fn apply_inverse(self, size_before: Size, (x, y): (f64, f64)) -> (Size, (f64, f64)) {
        match self {
            Self::Clip {
                x: clip_x,
                y: clip_y,
                ..
            } => (size_before, (x + clip_x, y + clip_y)),
            Self::MirrorHorizontally => (size_before, (size_before.width - x, y)),
            Self::MirrorVertically => (size_before, (x, size_before.height - y)),
            Self::Rotate(rotation) => match rotation {
                Rotation::_0 => (size_before, (x, y)),
                // Forward: (x, y) -> (y, width - x)
                Rotation::_90 => (size_before, (size_before.width - y, x)),
                Rotation::_180 => (size_before, (size_before.width - x, size_before.height - y)),
                // Forward: (x, y) -> (height - y, x)
                Rotation::_270 => (size_before, (y, size_before.height - x)),
            },
        }
    }
}

/// The session's operations, with the image size before each one.
#[derive(Debug, Clone)]
pub struct Transform {
    steps: Vec<(EditOp, Size)>,
    final_size: Size,
}

impl Transform {
    pub fn new(operations: Option<&Operations>, source: Size) -> Self {
        let mut size = source;
        let mut steps = Vec::new();

        if let Some(operations) = operations {
            for operation in operations.operations() {
                let op = match operation {
                    glycin::Operation::Clip((x, y, width, height)) => EditOp::Clip {
                        x: f64::from(*x),
                        y: f64::from(*y),
                        width: f64::from(*width),
                        height: f64::from(*height),
                    },
                    glycin::Operation::MirrorHorizontally => EditOp::MirrorHorizontally,
                    glycin::Operation::MirrorVertically => EditOp::MirrorVertically,
                    glycin::Operation::Rotate(rotation) => EditOp::Rotate(*rotation),
                    other => {
                        // The edit window only creates these operations, but do
                        // not guess at a mapping for anything else.
                        tracing::warn!("Ignoring unsupported markup operation {other:?}");
                        continue;
                    }
                };

                steps.push((op, size));
                size = op.apply(size, (0., 0.)).0;
            }
        }

        Self {
            steps,
            final_size: size,
        }
    }

    /// Size of the picture as the preview shows it, after all operations.
    pub fn final_size(&self) -> Size {
        self.final_size
    }

    /// Map a point stored in original image pixels to the previewed image.
    pub fn forward(&self, mut point: (f64, f64)) -> (f64, f64) {
        for (op, size) in &self.steps {
            point = op.apply(*size, point).1;
        }
        point
    }

    /// Map a point in the previewed image back to original image pixels.
    pub fn inverse(&self, mut point: (f64, f64)) -> (f64, f64) {
        for (op, size) in self.steps.iter().rev() {
            point = op.apply_inverse(*size, point).1;
        }
        point
    }

    pub fn steps(&self) -> impl Iterator<Item = (EditOp, Size)> + '_ {
        self.steps.iter().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: f64, height: f64) -> Size {
        Size::new(width, height)
    }

    fn transform(operations: Vec<glycin::Operation>, width: f64, height: f64) -> Transform {
        let operations = Operations::new(operations);
        Transform::new(Some(&operations), size(width, height))
    }

    #[test]
    fn rotations_map_corners_counter_clockwise() {
        let t = transform(vec![glycin::Operation::Rotate(Rotation::_90)], 100., 50.);
        assert_eq!(t.forward((0., 0.)), (0., 100.));
        assert_eq!(t.forward((100., 0.)), (0., 0.));
        assert_eq!(t.forward((100., 50.)), (50., 0.));
        assert_eq!(t.final_size(), size(50., 100.));

        let t = transform(vec![glycin::Operation::Rotate(Rotation::_270)], 100., 50.);
        assert_eq!(t.forward((0., 0.)), (50., 0.));
        assert_eq!(t.forward((100., 0.)), (50., 100.));
        assert_eq!(t.final_size(), size(50., 100.));

        let t = transform(vec![glycin::Operation::Rotate(Rotation::_180)], 100., 50.);
        assert_eq!(t.forward((0., 0.)), (100., 50.));
        assert_eq!(t.final_size(), size(100., 50.));
    }

    #[test]
    fn mirrors_flip_around_current_size() {
        let t = transform(
            vec![
                glycin::Operation::MirrorHorizontally,
                glycin::Operation::MirrorVertically,
            ],
            100.,
            50.,
        );
        assert_eq!(t.forward((10., 20.)), (90., 30.));
        assert_eq!(t.inverse((90., 30.)), (10., 20.));
    }

    #[test]
    fn clip_moves_the_origin() {
        let t = transform(vec![glycin::Operation::Clip((10, 20, 30, 40))], 100., 50.);
        assert_eq!(t.final_size(), size(30., 40.));
        assert_eq!(t.forward((10., 20.)), (0., 0.));
        assert_eq!(t.forward((40., 60.)), (30., 40.));
        assert_eq!(t.inverse((0., 0.)), (10., 20.));
    }

    #[test]
    fn every_combination_round_trips() {
        let rotations = [Rotation::_0, Rotation::_90, Rotation::_180, Rotation::_270];
        let mirrors = [false, true];

        for rotation in rotations {
            for mirror_h in mirrors {
                for mirror_v in mirrors {
                    for clip in [None, Some((5, 7, 40, 21))] {
                        let mut operations = Vec::new();
                        if let Some(clip) = clip {
                            operations.push(glycin::Operation::Clip(clip));
                        }
                        if mirror_h {
                            operations.push(glycin::Operation::MirrorHorizontally);
                        }
                        if mirror_v {
                            operations.push(glycin::Operation::MirrorVertically);
                        }
                        operations.push(glycin::Operation::Rotate(rotation));

                        let t = transform(operations, 80., 60.);
                        let final_size = t.final_size();

                        for point in [
                            (0., 0.),
                            (final_size.width, 0.),
                            (0., final_size.height),
                            (final_size.width, final_size.height),
                            (final_size.width / 2., final_size.height / 3.),
                        ] {
                            let original = t.inverse(point);
                            let back = t.forward(original);
                            assert!(
                                (back.0 - point.0).abs() < 1e-9 && (back.1 - point.1).abs() < 1e-9,
                                "{rotation:?} {mirror_h} {mirror_v} {clip:?}: \
                                 {point:?} -> {original:?} -> {back:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn rotation_swaps_the_fitted_side() {
        let t = transform(vec![glycin::Operation::Rotate(Rotation::_90)], 120., 80.);
        assert_eq!(t.final_size(), size(80., 120.));
    }
}
