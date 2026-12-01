// SPDX-License-Identifier: GPL-3.0-or-later

//! The two zoom settings and the rule for carrying zoom between images.
//!
//! The settings live in the same GSettings schema as the rest of Gimage. The
//! carry rule is a plain value so it can be tested without GTK.

use std::time::Duration;

use adw::prelude::*;

use crate::application::LpApplication;
use crate::deps::*;
use crate::widgets::{FitMode, LpImage};

/// Keep the fit mode or exact zoom when changing images.
pub const KEEP_ZOOM: &str = "keep-zoom";
/// Allow the fit modes to enlarge images smaller than the view.
pub const ENLARGE_SMALL_IMAGES: &str = "enlarge-small-images";

pub fn settings() -> gio::Settings {
    LpApplication::default().settings()
}

pub fn keep_zoom() -> bool {
    settings().boolean(KEEP_ZOOM)
}

pub fn enlarge_small_images() -> bool {
    settings().boolean(ENLARGE_SMALL_IMAGES)
}

/// The zoom state that travels to the next image when `keep-zoom` is on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ZoomCarry {
    #[default]
    BestFit,
    FitWidth,
    FitHeight,
    /// A percentage (1.0 = 100%), centred on the new image.
    Exact(f64),
}

impl ZoomCarry {
    pub fn from_image(image: &LpImage) -> Self {
        Self::from_parts(image.is_best_fit(), image.fit_mode(), image.zoom_target())
    }

    /// Decide what a page should carry from the current image's state.
    ///
    /// A manual zoom — including one made while a fit mode was active — is an
    /// exact percentage. `LargeFit` only exists for print preview, so a page in
    /// it carries best fit instead.
    pub fn from_parts(best_fit: bool, fit_mode: FitMode, zoom_target: f64) -> Self {
        if !best_fit {
            return Self::Exact(zoom_target);
        }

        match fit_mode {
            FitMode::FitWidth => Self::FitWidth,
            FitMode::FitHeight => Self::FitHeight,
            FitMode::BestFit | FitMode::LargeFit | FitMode::ExactVolatile => Self::BestFit,
        }
    }

    /// `None` when the setting is off, which is upstream's behaviour.
    pub fn carried(self, keep_zoom: bool) -> Option<Self> {
        keep_zoom.then_some(self)
    }
}

/// Log the settled zoom state about a second after a change.
///
/// Kept at `trace` so the live checks can read image size, view size, zoom and
/// scroll position after the animation and layout have finished.
pub fn log_settled_zoom(image: &LpImage, reason: &str) {
    let image = image.clone();
    let reason = reason.to_string();

    glib::timeout_add_local_once(Duration::from_secs(1), move || {
        log_zoom_state(&image, &reason);
    });
}

/// Log the zoom state now. Used by the one-second page log, which calls it for
/// the current page and each preloaded neighbour.
pub fn log_zoom_state(image: &LpImage, reason: &str) {
    let (image_width, image_height) = image.image_size();
    let hadj = image.hadj();
    let vadj = image.vadj();

    tracing::trace!(
        "Zoom settled: {reason}, image={image_width}x{image_height}, \
         view={}x{}, zoom={:.4}, zoom-target={:.4}, fit-mode={:?}, best-fit={}, \
         scroll=({:.1}, {:.1}), scroll-max=({:.1}, {:.1})",
        image.width(),
        image.height(),
        image.zoom(),
        image.zoom_target(),
        image.fit_mode(),
        image.is_best_fit(),
        hadj.value(),
        vadj.value(),
        hadj.upper() - hadj.page_size(),
        vadj.upper() - vadj.page_size(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_zoom_off_carries_nothing() {
        for carry in [
            ZoomCarry::BestFit,
            ZoomCarry::FitWidth,
            ZoomCarry::FitHeight,
            ZoomCarry::Exact(2.),
        ] {
            assert_eq!(carry.carried(false), None);
        }
    }

    #[test]
    fn keep_zoom_on_carries_the_fit_mode() {
        assert_eq!(
            ZoomCarry::from_parts(true, FitMode::BestFit, 0.5).carried(true),
            Some(ZoomCarry::BestFit)
        );
        assert_eq!(
            ZoomCarry::from_parts(true, FitMode::FitWidth, 1.5).carried(true),
            Some(ZoomCarry::FitWidth)
        );
        assert_eq!(
            ZoomCarry::from_parts(true, FitMode::FitHeight, 1.5).carried(true),
            Some(ZoomCarry::FitHeight)
        );
    }

    #[test]
    fn keep_zoom_on_carries_an_exact_percentage() {
        assert_eq!(
            ZoomCarry::from_parts(false, FitMode::ExactVolatile, 2.).carried(true),
            Some(ZoomCarry::Exact(2.))
        );
        // A manual zoom made from a fit mode is exact too.
        assert_eq!(
            ZoomCarry::from_parts(false, FitMode::FitWidth, 1.75).carried(true),
            Some(ZoomCarry::Exact(1.75))
        );
    }

    #[test]
    fn large_fit_carries_best_fit() {
        assert_eq!(
            ZoomCarry::from_parts(true, FitMode::LargeFit, 3.),
            ZoomCarry::BestFit
        );
    }
}
