// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure arithmetic for the fit modes and the zoom limits.
//!
//! Kept free of GTK types so the landscape/portrait, wide/tall view and
//! rotation cases can be unit-tested in a plain `cargo test`.

use super::{FitMode, MAX_ZOOM_LEVEL, ZOOM_FACTOR_BUTTON};

/// Which side of the image is made to fill the view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FitAxis {
    Width,
    Height,
}

/// Size of the image after rotation.
///
/// Matches Loupe's interpolation during a rotation animation: at 90° the
/// width and height are swapped, at 180° they are back to the original.
pub(crate) fn rotated_size((width, height): (f64, f64), rotation_degrees: f64) -> (f64, f64) {
    let rotated = rotation_degrees.to_radians().sin().abs();
    (
        (1. - rotated) * width + rotated * height,
        (1. - rotated) * height + rotated * width,
    )
}

/// Zoom level for best fit: the smaller of the two axis fits.
///
/// Best fit never enlarges: an image smaller than the view stays at 100 %,
/// as upstream. During a rotation it interpolates the two whole-image fits,
/// which is what Loupe 51.2 does, so the best-fit path through a rotation is
/// unchanged.
pub(crate) fn best_fit_zoom(image: (f64, f64), view: (f64, f64), rotation_degrees: f64) -> f64 {
    interpolated_fit(image, view, rotation_degrees, 1.)
}

/// Best fit without the 100 % cap, for `LargeFit`.
///
/// `LargeFit` is print preview and the edit pages, which always fill.
pub(crate) fn large_fit_zoom(image: (f64, f64), view: (f64, f64), rotation_degrees: f64) -> f64 {
    interpolated_fit(image, view, rotation_degrees, f64::MAX)
}

/// Interpolate the two whole-image fits, capping each at `max_zoom_factor`.
///
/// Upstream caps the orientation before interpolating, not the interpolated
/// result, so this keeps its rotation behaviour exactly. `LargeFit` passes
/// `f64::MAX` and therefore has no cap.
fn interpolated_fit(
    image: (f64, f64),
    view: (f64, f64),
    rotation_degrees: f64,
    max_zoom_factor: f64,
) -> f64 {
    let (width, height) = image;
    let normal = f64::min(component_fit(view.0, width), component_fit(view.1, height));
    let turned = f64::min(component_fit(view.0, height), component_fit(view.1, width));

    let normal = valid_zoom(normal).min(max_zoom_factor);
    let turned = valid_zoom(turned).min(max_zoom_factor);

    let rotated = rotation_degrees.to_radians().sin().abs();
    rotated * turned + (1. - rotated) * normal
}

fn component_fit(view_side: f64, image_side: f64) -> f64 {
    if image_side <= 0. || !image_side.is_finite() {
        1.
    } else {
        view_side / image_side
    }
}

/// Zoom level that makes one side of the image fill the view.
pub(crate) fn fit_axis_zoom(
    axis: FitAxis,
    image: (f64, f64),
    view: (f64, f64),
    rotation_degrees: f64,
) -> f64 {
    let (width, height) = rotated_size(image, rotation_degrees);
    let zoom = match axis {
        FitAxis::Width => view.0 / width,
        FitAxis::Height => view.1 / height,
    };
    valid_zoom(zoom)
}

fn valid_zoom(zoom: f64) -> f64 {
    // A zero-sized image or view must still give a usable level.
    if !zoom.is_finite() || zoom <= 0. {
        1.
    } else {
        zoom
    }
}

/// Zoom level for a fit mode.
///
/// Best Fit never goes above 100 %. Fit Width and Fit Height always make
/// their side fill the view, big or small. `LargeFit` (print preview and the
/// edit pages) always enlarges. Exact zooms keep upstream's 100 % best fit.
pub(crate) fn zoom_for_mode(
    fit_mode: FitMode,
    image: (f64, f64),
    view: (f64, f64),
    rotation_degrees: f64,
) -> f64 {
    match fit_mode {
        FitMode::FitWidth => fit_axis_zoom(FitAxis::Width, image, view, rotation_degrees),
        FitMode::FitHeight => fit_axis_zoom(FitAxis::Height, image, view, rotation_degrees),
        FitMode::LargeFit => large_fit_zoom(image, view, rotation_degrees),
        FitMode::BestFit | FitMode::ExactVolatile => best_fit_zoom(image, view, rotation_degrees),
    }
}

/// Safety cap for the larger, image-dependent maximum zoom.
///
/// `decoder::tiling::zoom_to_level` stores a zoom as a `u32` scaled by
/// 1_000_000, so anything above 4_294.967 would overflow. 4000 keeps a margin.
/// Images of 8 px or more on a 4K screen stay below it (8 × 3840 / 8 = 3840);
/// smaller ones are capped here rather than at the overflow.
const MAX_DERIVED_ZOOM: f64 = 4000.;

/// Maximum zoom for a raster image.
///
/// Upstream's 20× is a floor. A tiny image must still be able to grow so its
/// shorter side is 8× the matching side of the view; otherwise a 25×32 image
/// at 20× is still smaller than the window.
pub(crate) fn max_zoom(image: (f64, f64), view: (f64, f64)) -> f64 {
    let (width, height) = image;

    if width <= 0. || height <= 0. {
        return MAX_ZOOM_LEVEL;
    }

    let shorter_side = f64::min(width, height);
    // The view side along the same axis as the image's shorter side.
    let matching_view_side = if width <= height { view.0 } else { view.1 };
    let derived = 8. * matching_view_side / shorter_side;

    f64::max(MAX_ZOOM_LEVEL, derived).min(MAX_DERIVED_ZOOM)
}

/// Where a zoom instruction should leave the fit mode and best-fit flag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ZoomPlan {
    pub zoom: f64,
    pub best_fit: bool,
    pub fit_mode: Option<FitMode>,
}

/// Apply the best-fit snap rules to a requested zoom.
///
/// Upstream treats best fit as a floor: zooming out to within a quarter of a
/// step locks back to it. That is still wanted when zooming out *through* best
/// fit from above, as in upstream.
pub(crate) fn resolve_zoom(
    requested_zoom: f64,
    current_zoom: f64,
    fit_mode: FitMode,
    best_fit: f64,
    at_best_fit: bool,
    snap_best_fit: bool,
) -> ZoomPlan {
    let extended_best_fit_threshold = if snap_best_fit {
        best_fit * (1. + (ZOOM_FACTOR_BUTTON - 1.) / 4.)
    } else {
        best_fit
    };

    let resting_at_best_fit =
        at_best_fit || (current_zoom - best_fit).abs() <= f64::EPSILON * best_fit.max(1.);

    // Leaving best fit upwards must work in small steps too, such as a
    // touchpad Ctrl+scroll. Without this, the extended threshold would pull a
    // one-percent step straight back to best fit and the image would appear
    // stuck.
    if resting_at_best_fit && requested_zoom > current_zoom {
        return ZoomPlan {
            zoom: requested_zoom,
            best_fit: false,
            fit_mode: None,
        };
    }

    // Reset an exact zoom to Best Fit once it reaches the best-fit level again,
    // so a later zoom out snaps as upstream does.
    if fit_mode == FitMode::ExactVolatile && requested_zoom >= best_fit {
        return ZoomPlan {
            zoom: requested_zoom,
            best_fit: false,
            fit_mode: Some(FitMode::BestFit),
        };
    }

    if requested_zoom <= extended_best_fit_threshold && fit_mode != FitMode::ExactVolatile {
        return ZoomPlan {
            zoom: best_fit,
            best_fit: true,
            fit_mode: None,
        };
    }

    ZoomPlan {
        zoom: requested_zoom,
        best_fit: false,
        fit_mode: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LANDSCAPE: (f64, f64) = (800., 600.);
    const PORTRAIT: (f64, f64) = (600., 800.);
    const SQUARE: (f64, f64) = (600., 600.);
    const BIG: (f64, f64) = (1600., 1200.);
    const WIDE_VIEW: (f64, f64) = (1000., 800.);
    const TALL_VIEW: (f64, f64) = (800., 1000.);

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn best_fit_never_enlarges_a_small_image() {
        close(best_fit_zoom(LANDSCAPE, WIDE_VIEW, 0.), 1.);
        close(best_fit_zoom(LANDSCAPE, TALL_VIEW, 0.), 1.);
        close(best_fit_zoom(PORTRAIT, WIDE_VIEW, 0.), 1.);
        close(best_fit_zoom(PORTRAIT, TALL_VIEW, 0.), 1.);
        close(best_fit_zoom(SQUARE, WIDE_VIEW, 0.), 1.);
        close(best_fit_zoom(SQUARE, TALL_VIEW, 0.), 1.);
        close(best_fit_zoom((25., 32.), WIDE_VIEW, 0.), 1.);
    }

    #[test]
    fn best_fit_shrinks_an_image_larger_than_the_view() {
        // The smaller of 1000/1600 and 800/1200.
        close(best_fit_zoom(BIG, WIDE_VIEW, 0.), 0.625);
        // The smaller of 800/1600 and 1000/1200.
        close(best_fit_zoom(BIG, TALL_VIEW, 0.), 0.5);
    }

    #[test]
    fn large_fit_still_enlarges() {
        // Print preview and the edit pages always fill.
        close(large_fit_zoom((25., 32.), WIDE_VIEW, 0.), 25.);
        close(
            zoom_for_mode(FitMode::LargeFit, (25., 32.), WIDE_VIEW, 0.),
            25.,
        );
    }

    #[test]
    fn fit_width_landscape() {
        close(
            fit_axis_zoom(FitAxis::Width, LANDSCAPE, WIDE_VIEW, 0.),
            1.25,
        );
        close(fit_axis_zoom(FitAxis::Width, LANDSCAPE, TALL_VIEW, 0.), 1.);
    }

    #[test]
    fn fit_height_landscape() {
        close(
            fit_axis_zoom(FitAxis::Height, LANDSCAPE, WIDE_VIEW, 0.),
            800. / 600.,
        );
        close(
            fit_axis_zoom(FitAxis::Height, LANDSCAPE, TALL_VIEW, 0.),
            1000. / 600.,
        );
    }

    #[test]
    fn fit_width_and_height_for_portrait() {
        close(
            fit_axis_zoom(FitAxis::Width, PORTRAIT, WIDE_VIEW, 0.),
            1000. / 600.,
        );
        close(fit_axis_zoom(FitAxis::Height, PORTRAIT, WIDE_VIEW, 0.), 1.);
    }

    #[test]
    fn fit_width_and_height_for_square() {
        close(
            fit_axis_zoom(FitAxis::Width, SQUARE, WIDE_VIEW, 0.),
            1000. / 600.,
        );
        close(
            fit_axis_zoom(FitAxis::Height, SQUARE, WIDE_VIEW, 0.),
            800. / 600.,
        );
    }

    #[test]
    fn fit_width_and_height_for_portrait_in_tall_view() {
        close(
            fit_axis_zoom(FitAxis::Width, PORTRAIT, TALL_VIEW, 0.),
            800. / 600.,
        );
        close(
            fit_axis_zoom(FitAxis::Height, PORTRAIT, TALL_VIEW, 0.),
            1.25,
        );
    }

    #[test]
    fn fit_width_and_height_for_square_in_tall_view() {
        close(
            fit_axis_zoom(FitAxis::Width, SQUARE, TALL_VIEW, 0.),
            800. / 600.,
        );
        close(
            fit_axis_zoom(FitAxis::Height, SQUARE, TALL_VIEW, 0.),
            1000. / 600.,
        );
    }

    #[test]
    fn fit_width_and_height_always_fill() {
        let small = (25., 32.);
        let big = (4000., 3000.);

        close(
            zoom_for_mode(FitMode::FitWidth, small, WIDE_VIEW, 0.),
            1000. / 25.,
        );
        close(
            zoom_for_mode(FitMode::FitHeight, small, WIDE_VIEW, 0.),
            800. / 32.,
        );
        close(
            zoom_for_mode(FitMode::FitWidth, big, WIDE_VIEW, 0.),
            1000. / 4000.,
        );
        close(
            zoom_for_mode(FitMode::FitHeight, big, WIDE_VIEW, 0.),
            800. / 3000.,
        );
    }

    #[test]
    fn rotation_90_swaps_width_and_height() {
        // A 90° rotation turns the landscape image into 600 × 800.
        close(best_fit_zoom(LANDSCAPE, WIDE_VIEW, 90.), 1.);
        close(
            fit_axis_zoom(FitAxis::Width, LANDSCAPE, WIDE_VIEW, 90.),
            1000. / 600.,
        );
        close(
            fit_axis_zoom(FitAxis::Height, LANDSCAPE, WIDE_VIEW, 90.),
            1.,
        );
    }

    #[test]
    fn rotation_180_is_the_same_as_no_rotation() {
        close(
            best_fit_zoom(LANDSCAPE, WIDE_VIEW, 180.),
            best_fit_zoom(LANDSCAPE, WIDE_VIEW, 0.),
        );
        close(
            fit_axis_zoom(FitAxis::Width, LANDSCAPE, WIDE_VIEW, 180.),
            fit_axis_zoom(FitAxis::Width, LANDSCAPE, WIDE_VIEW, 0.),
        );
        close(
            fit_axis_zoom(FitAxis::Height, LANDSCAPE, WIDE_VIEW, 180.),
            fit_axis_zoom(FitAxis::Height, LANDSCAPE, WIDE_VIEW, 0.),
        );
    }

    #[test]
    fn best_fit_caps_each_orientation_before_interpolating() {
        // Upstream caps the normal and turned fits at 100 % separately, so a
        // small image rotating between one enlarged orientation and one
        // smaller one follows its per-orientation values.
        let view = (1000., 700.);
        let r = 45_f64.to_radians().sin().abs();
        // normal = min(1000/800, 700/600) = 1.1667 -> 1
        // turned = min(1000/600, 700/800) = 0.875
        close(
            best_fit_zoom(LANDSCAPE, view, 45.),
            r * (700. / 800.) + (1. - r),
        );
        // LargeFit has no cap, so its normal value stays 1.1667.
        close(
            large_fit_zoom(LANDSCAPE, view, 45.),
            r * (700. / 800.) + (1. - r) * (700. / 600.),
        );
    }

    #[test]
    fn zero_sizes_fall_back_to_one() {
        close(best_fit_zoom((0., 0.), WIDE_VIEW, 0.), 1.);
        close(fit_axis_zoom(FitAxis::Width, LANDSCAPE, (0., 0.), 0.), 1.);
    }

    #[test]
    fn fit_width_and_height_use_the_rotated_size() {
        // A 25×32 image turned 90° is 32 wide and 25 high.
        close(
            zoom_for_mode(FitMode::FitWidth, (25., 32.), WIDE_VIEW, 90.),
            1000. / 32.,
        );
        close(
            zoom_for_mode(FitMode::FitHeight, (25., 32.), WIDE_VIEW, 90.),
            800. / 25.,
        );
    }

    #[test]
    fn max_zoom_grows_for_a_tiny_image() {
        // A 25×32 image in a 1000×800 view: its 25 px side is matched to the
        // width, so the cap is 8 × 1000 / 25 = 320.
        close(max_zoom((25., 32.), WIDE_VIEW), 320.);

        // A 300×200 image: 8 × 800 / 200 = 32.
        close(max_zoom((300., 200.), WIDE_VIEW), 32.);

        // Upstream's 20× still wins when the derived level is smaller.
        close(max_zoom(LANDSCAPE, WIDE_VIEW), 20.);
    }

    #[test]
    fn max_zoom_stays_below_the_tiling_overflow() {
        close(max_zoom((1., 1.), (7680., 4320.)), MAX_DERIVED_ZOOM);
    }

    #[test]
    fn a_small_zoom_in_step_leaves_best_fit() {
        // Instead of snapping back through the extended threshold.
        let small_up = resolve_zoom(0.505, 0.5, FitMode::BestFit, 0.5, true, true);
        assert_eq!(
            small_up,
            ZoomPlan {
                zoom: 0.505,
                best_fit: false,
                fit_mode: None,
            }
        );
    }

    #[test]
    fn zooming_out_from_exact_does_not_snap_back() {
        // Best fit is 0.5; an exact 0.4 zooming out to 0.32 keeps going.
        let further = resolve_zoom(0.32, 0.4, FitMode::ExactVolatile, 0.5, false, true);
        assert_eq!(
            further,
            ZoomPlan {
                zoom: 0.32,
                best_fit: false,
                fit_mode: None,
            }
        );
    }

    #[test]
    fn zooming_in_from_exact_reaches_best_fit() {
        let back = resolve_zoom(0.5, 0.4, FitMode::ExactVolatile, 0.5, false, true);
        assert_eq!(
            back,
            ZoomPlan {
                zoom: 0.5,
                best_fit: false,
                fit_mode: Some(FitMode::BestFit),
            }
        );
    }

    #[test]
    fn best_fit_is_still_a_floor_from_above() {
        // Coming down through best fit from above snaps to it, as upstream.
        let snap = resolve_zoom(0.4, 0.9, FitMode::BestFit, 0.5, false, true);
        assert_eq!(
            snap,
            ZoomPlan {
                zoom: 0.5,
                best_fit: true,
                fit_mode: None,
            }
        );
    }

    #[test]
    fn best_fit_is_a_floor_when_zooming_out_at_it() {
        let snap = resolve_zoom(0.4, 0.5, FitMode::BestFit, 0.5, true, true);
        assert_eq!(
            snap,
            ZoomPlan {
                zoom: 0.5,
                best_fit: true,
                fit_mode: None,
            }
        );
    }
}
