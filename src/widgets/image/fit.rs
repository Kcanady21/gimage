// SPDX-License-Identifier: GPL-3.0-or-later

//! Pure arithmetic for the fit modes.
//!
//! Kept free of GTK types so the landscape/portrait, wide/tall view, rotation
//! and upscaling cases can be unit-tested in a plain `cargo test`.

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
}
