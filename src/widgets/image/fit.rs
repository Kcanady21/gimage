// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure arithmetic for the fit modes and the zoom limits.
//!
//! Kept free of GTK types so the landscape/portrait, wide/tall view, rotation
//! and upscaling cases can be unit-tested in a plain `cargo test`.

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
/// During a rotation it interpolates the two whole-image fits, which is what
/// Loupe 51.2 does, so the best-fit path through a rotation is unchanged.
pub(crate) fn best_fit_zoom(
    image: (f64, f64),
    view: (f64, f64),
    rotation_degrees: f64,
    allow_enlarge: bool,
) -> f64 {
    let (width, height) = image;
    let normal = f64::min(component_fit(view.0, width), component_fit(view.1, height));
    let turned = f64::min(component_fit(view.0, height), component_fit(view.1, width));

    let normal = clamp_zoom(normal, allow_enlarge);
    let turned = clamp_zoom(turned, allow_enlarge);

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
    allow_enlarge: bool,
) -> f64 {
    let (width, height) = rotated_size(image, rotation_degrees);
    let zoom = match axis {
        FitAxis::Width => view.0 / width,
        FitAxis::Height => view.1 / height,
    };
    clamp_zoom(zoom, allow_enlarge)
}

fn clamp_zoom(zoom: f64, allow_enlarge: bool) -> f64 {
    if !zoom.is_finite() || zoom <= 0. {
        return 1.;
    }

    if allow_enlarge { zoom } else { zoom.min(1.) }
}

/// Zoom level for a fit mode.
///
/// `enlarge_setting` is the "Enlarge Small Images" switch. It only affects
/// **Best Fit**: Fit Width and Fit Height always make their side fill the view,
/// big or small, and `LargeFit` (print preview and the edit pages) always
/// enlarges.
pub(crate) fn zoom_for_mode(
    fit_mode: FitMode,
    image: (f64, f64),
    view: (f64, f64),
    rotation_degrees: f64,
    enlarge_setting: bool,
) -> f64 {
    match fit_mode {
        FitMode::FitWidth => fit_axis_zoom(FitAxis::Width, image, view, rotation_degrees, true),
        FitMode::FitHeight => fit_axis_zoom(FitAxis::Height, image, view, rotation_degrees, true),
        FitMode::LargeFit => best_fit_zoom(image, view, rotation_degrees, true),
        FitMode::BestFit => best_fit_zoom(image, view, rotation_degrees, enlarge_setting),
        // Upstream's exact zooms never enlarge by themselves.
        FitMode::ExactVolatile => best_fit_zoom(image, view, rotation_degrees, false),
    }
}

/// The best fit that the "Enlarge Small Images" setting asks for, whatever
/// the current fit mode is.
///
/// When the user leaves an enlarged best fit to zoom out, the fit mode becomes
/// `ExactVolatile`, whose own best fit is capped at 100 %. This keeps the
/// enlarged level available for the snap-back and for re-entering Best Fit.
pub(crate) fn expanded_best_fit_zoom(
    fit_mode: FitMode,
    image: (f64, f64),
    view: (f64, f64),
    rotation_degrees: f64,
    enlarge_setting: bool,
) -> f64 {
    let allow_enlarge = match fit_mode {
        // The edit pages use `LargeFit` and always fill.
        FitMode::LargeFit => true,
        _ => enlarge_setting,
    };

    best_fit_zoom(image, view, rotation_degrees, allow_enlarge)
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
/// fit from above, as in upstream. It is not wanted when you are already
/// sitting at an **enlarged** best fit and want to zoom out towards 100 %:
/// that must leave the fit and keep going down to `min_zoom`.
pub(crate) fn resolve_zoom(
    requested_zoom: f64,
    current_zoom: f64,
    fit_mode: FitMode,
    best_fit: f64,
    best_fit_expanded: f64,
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

    let leaving_enlarged_best_fit = matches!(fit_mode, FitMode::BestFit | FitMode::LargeFit)
        && resting_at_best_fit
        && best_fit > 1.
        && requested_zoom < current_zoom;

    if leaving_enlarged_best_fit {
        return ZoomPlan {
            zoom: requested_zoom,
            best_fit: false,
            fit_mode: Some(FitMode::ExactVolatile),
        };
    }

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
    // so a later zoom out snaps as upstream does. The enlarged level is used
    // rather than `min(1, best_fit)`, which would re-enter Best Fit too early
    // on a small image and take the floor back.
    if fit_mode == FitMode::ExactVolatile && requested_zoom >= best_fit_expanded {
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
    const WIDE_VIEW: (f64, f64) = (1000., 800.);
    const TALL_VIEW: (f64, f64) = (800., 1000.);

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn best_fit_landscape_in_wide_view() {
        close(best_fit_zoom(LANDSCAPE, WIDE_VIEW, 0., false), 1.);
        close(best_fit_zoom(LANDSCAPE, WIDE_VIEW, 0., true), 1.25);
    }

    #[test]
    fn best_fit_landscape_in_tall_view() {
        close(best_fit_zoom(LANDSCAPE, TALL_VIEW, 0., true), 1.);
    }

    #[test]
    fn best_fit_portrait_in_wide_view() {
        close(best_fit_zoom(PORTRAIT, WIDE_VIEW, 0., true), 1.);
    }

    #[test]
    fn best_fit_square_in_wide_view() {
        close(best_fit_zoom(SQUARE, WIDE_VIEW, 0., true), 800. / 600.);
    }

    #[test]
    fn fit_width_landscape() {
        close(
            fit_axis_zoom(FitAxis::Width, LANDSCAPE, WIDE_VIEW, 0., true),
            1.25,
        );
        close(
            fit_axis_zoom(FitAxis::Width, LANDSCAPE, TALL_VIEW, 0., true),
            1.,
        );
    }

    #[test]
    fn fit_height_landscape() {
        close(
            fit_axis_zoom(FitAxis::Height, LANDSCAPE, WIDE_VIEW, 0., true),
            800. / 600.,
        );
        close(
            fit_axis_zoom(FitAxis::Height, LANDSCAPE, TALL_VIEW, 0., true),
            1000. / 600.,
        );
    }

    #[test]
    fn fit_width_and_height_for_portrait() {
        close(
            fit_axis_zoom(FitAxis::Width, PORTRAIT, WIDE_VIEW, 0., true),
            1000. / 600.,
        );
        close(
            fit_axis_zoom(FitAxis::Height, PORTRAIT, WIDE_VIEW, 0., true),
            1.,
        );
    }

    #[test]
    fn fit_width_and_height_for_square() {
        close(
            fit_axis_zoom(FitAxis::Width, SQUARE, WIDE_VIEW, 0., true),
            1000. / 600.,
        );
        close(
            fit_axis_zoom(FitAxis::Height, SQUARE, WIDE_VIEW, 0., true),
            800. / 600.,
        );
    }

    #[test]
    fn best_fit_portrait_in_tall_view() {
        close(best_fit_zoom(PORTRAIT, TALL_VIEW, 0., true), 1.25);
    }

    #[test]
    fn best_fit_square_in_tall_view() {
        close(best_fit_zoom(SQUARE, TALL_VIEW, 0., true), 800. / 600.);
    }

    #[test]
    fn fit_width_and_height_for_portrait_in_tall_view() {
        close(
            fit_axis_zoom(FitAxis::Width, PORTRAIT, TALL_VIEW, 0., true),
            800. / 600.,
        );
        close(
            fit_axis_zoom(FitAxis::Height, PORTRAIT, TALL_VIEW, 0., true),
            1.25,
        );
    }

    #[test]
    fn fit_width_and_height_for_square_in_tall_view() {
        close(
            fit_axis_zoom(FitAxis::Width, SQUARE, TALL_VIEW, 0., true),
            800. / 600.,
        );
        close(
            fit_axis_zoom(FitAxis::Height, SQUARE, TALL_VIEW, 0., true),
            1000. / 600.,
        );
    }

    #[test]
    fn upscaling_off_never_goes_above_100_percent() {
        close(
            fit_axis_zoom(FitAxis::Width, LANDSCAPE, WIDE_VIEW, 0., false),
            1.,
        );
        close(
            fit_axis_zoom(FitAxis::Height, LANDSCAPE, TALL_VIEW, 0., false),
            1.,
        );
        close(best_fit_zoom(SQUARE, WIDE_VIEW, 0., false), 1.);
    }

    #[test]
    fn rotation_90_swaps_width_and_height() {
        // A 90° rotation turns the landscape image into 600 × 800.
        close(best_fit_zoom(LANDSCAPE, WIDE_VIEW, 90., true), 1.);
        close(
            fit_axis_zoom(FitAxis::Width, LANDSCAPE, WIDE_VIEW, 90., true),
            1000. / 600.,
        );
        close(
            fit_axis_zoom(FitAxis::Height, LANDSCAPE, WIDE_VIEW, 90., true),
            1.,
        );
    }

    #[test]
    fn rotation_180_is_the_same_as_no_rotation() {
        close(
            best_fit_zoom(LANDSCAPE, WIDE_VIEW, 180., true),
            best_fit_zoom(LANDSCAPE, WIDE_VIEW, 0., true),
        );
        close(
            fit_axis_zoom(FitAxis::Width, LANDSCAPE, WIDE_VIEW, 180., true),
            fit_axis_zoom(FitAxis::Width, LANDSCAPE, WIDE_VIEW, 0., true),
        );
        close(
            fit_axis_zoom(FitAxis::Height, LANDSCAPE, WIDE_VIEW, 180., true),
            fit_axis_zoom(FitAxis::Height, LANDSCAPE, WIDE_VIEW, 0., true),
        );
    }

    #[test]
    fn zero_sizes_fall_back_to_one() {
        close(best_fit_zoom((0., 0.), WIDE_VIEW, 0., true), 1.);
        close(
            fit_axis_zoom(FitAxis::Width, LANDSCAPE, (0., 0.), 0., true),
            1.,
        );
    }

    #[test]
    fn fit_width_and_height_ignore_the_enlarge_setting() {
        let small = (25., 32.);
        let big = (4000., 3000.);

        for enlarge in [false, true] {
            close(
                zoom_for_mode(FitMode::FitWidth, small, WIDE_VIEW, 0., enlarge),
                1000. / 25.,
            );
            close(
                zoom_for_mode(FitMode::FitHeight, small, WIDE_VIEW, 0., enlarge),
                800. / 32.,
            );
            close(
                zoom_for_mode(FitMode::FitWidth, big, WIDE_VIEW, 0., enlarge),
                1000. / 4000.,
            );
            close(
                zoom_for_mode(FitMode::FitHeight, big, WIDE_VIEW, 0., enlarge),
                800. / 3000.,
            );
        }
    }

    #[test]
    fn the_enlarge_setting_only_changes_best_fit() {
        let small = (25., 32.);

        close(
            zoom_for_mode(FitMode::BestFit, small, WIDE_VIEW, 0., false),
            1.,
        );
        close(
            zoom_for_mode(FitMode::BestFit, small, WIDE_VIEW, 0., true),
            800. / 32.,
        );
        // LargeFit is print preview and the edit pages: always enlarged.
        close(
            zoom_for_mode(FitMode::LargeFit, small, WIDE_VIEW, 0., false),
            800. / 32.,
        );
    }

    #[test]
    fn fit_width_and_height_use_the_rotated_size() {
        // A 25×32 image turned 90° is 32 wide and 25 high.
        close(
            zoom_for_mode(FitMode::FitWidth, (25., 32.), WIDE_VIEW, 90., false),
            1000. / 32.,
        );
        close(
            zoom_for_mode(FitMode::FitHeight, (25., 32.), WIDE_VIEW, 90., false),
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
    fn leaving_an_enlarged_best_fit_works_in_both_directions() {
        let best_fit = 30.;

        // Already at best fit: zooming out leaves it and becomes exact.
        let out = resolve_zoom(20., 30., FitMode::BestFit, best_fit, best_fit, true, true);
        assert_eq!(
            out,
            ZoomPlan {
                zoom: 20.,
                best_fit: false,
                fit_mode: Some(FitMode::ExactVolatile),
            }
        );

        // A small zoom-in step from best fit leaves it instead of snapping.
        let small_up = resolve_zoom(30.5, 30., FitMode::BestFit, best_fit, best_fit, true, true);
        assert_eq!(
            small_up,
            ZoomPlan {
                zoom: 30.5,
                best_fit: false,
                fit_mode: None,
            }
        );

        // Continuing out from exact does not snap back.
        let further = resolve_zoom(
            13.33,
            20.,
            FitMode::ExactVolatile,
            1.,
            best_fit,
            false,
            true,
        );
        assert_eq!(
            further,
            ZoomPlan {
                zoom: 13.33,
                best_fit: false,
                fit_mode: None,
            }
        );

        // Zooming in from exact reaches best fit and re-enters Best Fit.
        let back = resolve_zoom(30., 20., FitMode::ExactVolatile, 1., best_fit, false, true);
        assert_eq!(
            back,
            ZoomPlan {
                zoom: 30.,
                best_fit: false,
                fit_mode: Some(FitMode::BestFit),
            }
        );

        // From above, zooming out through best fit still snaps to it.
        let snap = resolve_zoom(20., 45., FitMode::BestFit, best_fit, best_fit, false, true);
        assert_eq!(
            snap,
            ZoomPlan {
                zoom: best_fit,
                best_fit: true,
                fit_mode: None,
            }
        );
    }

    #[test]
    fn a_non_enlarged_best_fit_is_still_a_floor() {
        // Upstream's rule is untouched for a best fit at or below 100 %.
        let snap = resolve_zoom(0.4, 0.5, FitMode::BestFit, 0.5, 0.5, true, true);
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
