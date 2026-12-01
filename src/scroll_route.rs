// SPDX-License-Identifier: GPL-3.0-or-later
//! What a scroll in the image view does, as a pure decision.
//!
//! Kyle's rule is the same everywhere in the image view:
//!
//! - plain scroll pans, for a mouse wheel and a touchpad alike;
//! - `Ctrl` zooms;
//! - `Alt` changes the interface scale and never the image.
//!
//! Loupe used the device to choose between zooming and panning: a mouse wheel
//! zoomed (`src/widgets/image/input_handling.rs:74-128`), a touchpad panned.
//! That distinction is gone: [`intent`] reads only the modifiers. The device
//! still decides one thing, in [`plain_pan_stops`]: a touchpad scroll never
//! stops at the image's edge. It must pass through to reach `AdwSwipeTracker`
//! on the sliding view, which is how a two-finger swipe changes the image
//! (M2-r2). A mouse wheel keeps the M2-r1 edge stop.

use crate::deps::*;

/// The three things a scroll can do.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScrollIntent {
    /// Let the `GtkScrolledWindow` move the image.
    Pan,
    /// Change the image zoom.
    Zoom,
    /// Change the application's interface scale.
    InterfaceScale,
}

/// Decide what a scroll does from its modifiers.
///
/// `Alt` wins over `Ctrl`: with both held the image must not zoom. `Shift` is
/// not special here; GTK's scrolled window turns `Shift` + vertical wheel into
/// a horizontal pan, which is what the rule asks for.
pub fn intent(modifiers: gdk::ModifierType) -> ScrollIntent {
    if modifiers.contains(gdk::ModifierType::ALT_MASK) {
        ScrollIntent::InterfaceScale
    } else if modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
        ScrollIntent::Zoom
    } else {
        ScrollIntent::Pan
    }
}

/// Whether a plain pan that has reached the image's edge should stop there.
///
/// A touchpad never does. On a fitted image its scroll is the two-finger swipe
/// that `AdwSwipeTracker` turns into the next or previous image, and on a
/// zoomed-in image the scrolled window pans it first and lets it bubble once
/// it reaches the edge. Every other source keeps the M2-r1 edge stop; a mouse
/// wheel is the one that matters there.
pub fn plain_pan_stops(device: gdk::InputSource, at_edge: bool) -> bool {
    at_edge && device != gdk::InputSource::Touchpad
}

#[cfg(test)]
mod tests {
    use super::*;

    use gdk::InputSource;
    use gdk::ModifierType;

    #[test]
    fn a_plain_scroll_pans() {
        assert_eq!(intent(ModifierType::empty()), ScrollIntent::Pan);
        assert_eq!(intent(ModifierType::SHIFT_MASK), ScrollIntent::Pan);
    }

    #[test]
    fn control_zooms() {
        assert_eq!(intent(ModifierType::CONTROL_MASK), ScrollIntent::Zoom);
        assert_eq!(
            intent(ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK),
            ScrollIntent::Zoom
        );
    }

    #[test]
    fn alt_changes_the_interface_scale() {
        assert_eq!(intent(ModifierType::ALT_MASK), ScrollIntent::InterfaceScale);
    }

    #[test]
    fn alt_wins_over_control_so_the_image_never_zooms() {
        assert_eq!(
            intent(ModifierType::ALT_MASK | ModifierType::CONTROL_MASK),
            ScrollIntent::InterfaceScale
        );
    }

    #[test]
    fn a_touchpad_pan_is_passed_through_even_at_the_edge() {
        // A fitted image cannot pan in any direction, so it is always at the
        // edge. The event must still reach `AdwSwipeTracker` for the swipe.
        assert!(!plain_pan_stops(InputSource::Touchpad, true));
        assert!(!plain_pan_stops(InputSource::Touchpad, false));
    }

    #[test]
    fn other_sources_keep_the_edge_stop() {
        for device in [InputSource::Mouse, InputSource::Touchscreen] {
            assert!(plain_pan_stops(device, true), "{device:?}");
            assert!(!plain_pan_stops(device, false), "{device:?}");
        }
    }
}
