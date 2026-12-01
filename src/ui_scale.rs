// SPDX-License-Identifier: GPL-3.0-or-later
//! The application's interface scale: `Alt` + scroll, `Alt+0` and the
//! `ui-scale` GSettings key.
//!
//! # How a libadwaita app is scaled here
//!
//! GTK has no switch that scales an application's UI. The mix that gets closest
//! without changing the system or other applications is:
//!
//! 1. `GtkSettings:gtk-xft-dpi` for this process only. GTK resolves the default
//!    font from it (`gtk-4.22.4:gtk/gtkcssenumvalue.c:214-235`) and `rem`
//!    against that font (`gtk-4.22.4:gtk/gtkcssnumbervalue.c:405-408`), so all
//!    text and everything sized from text follows.
//! 2. A CSS provider at application priority for the fixed pixel sizes
//!    libadwaita does not derive from text: the header bar's 47 px minimum
//!    (`libadwaita-1.9.1:src/stylesheet/widgets/_header-bar.scss:2`), image
//!    buttons (`_buttons.scss:23-25`), their 16 px icons
//!    (`gtk-4.22.4:gtk/gtkcssstylepropertyimpl.c:1280-1285`) and Loupe's
//!    overlay box (`data/resources/style.css`).
//! 3. Explicit sizes in Gimage's own widgets: the filmstrip's cell, spacing,
//!    padding and strip height, the properties sidebar's minimum width, and the
//!    fit re-application after the strip changes height.
//!
//! The notch and rate-limit rules are adapted from Gimbal Files'
//! `crates/fm-ui/src/zoom_scroll.rs` (GPL-3.0-or-later): 10 surface units per
//! notch, one step per 30 ms, the rest of a fast spin dropped, and a 300 ms
//! quiet gap ends a wheel gesture.

use std::cell::{Cell, RefCell};

use adw::prelude::*;
use gtk::gdk;

use crate::application::LpApplication;
use crate::deps::*;

/// GSettings key holding the scale.
pub const KEY: &str = "ui-scale";
/// Smallest scale: 50 %.
pub const MIN_HUNDREDTHS: i32 = 50;
/// Largest scale: 200 %.
pub const MAX_HUNDREDTHS: i32 = 200;
/// One step: 5 %.
pub const STEP_HUNDREDTHS: i32 = 5;
/// GTK reports a touchpad's smooth scroll in surface units.
pub const SURFACE_UNITS_PER_NOTCH: f64 = 10.0;
/// At most one step per this many milliseconds.
pub const STEP_INTERVAL_MS: u64 = 30;
/// A quiet gap this long starts a new wheel gesture.
pub const GESTURE_GAP_MS: u64 = 300;

/// Scale in hundredths, snapped to a 5 % step and clamped to 50–200.
pub fn normalize_hundredths(hundredths: i32) -> i32 {
    let clamped = hundredths.clamp(MIN_HUNDREDTHS, MAX_HUNDREDTHS);
    let steps = (f64::from(clamped) / f64::from(STEP_HUNDREDTHS)).round() as i32;
    (steps * STEP_HUNDREDTHS).clamp(MIN_HUNDREDTHS, MAX_HUNDREDTHS)
}

/// One step up or down, clamped at the ends.
pub fn step_hundredths(current: i32, up: bool) -> i32 {
    let delta = if up {
        STEP_HUNDREDTHS
    } else {
        -STEP_HUNDREDTHS
    };
    normalize_hundredths(current.saturating_add(delta))
}

/// The direction a scroll step moves the scale.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    /// Scroll up: bigger.
    Up,
    /// Scroll down: smaller.
    Down,
}

impl Direction {
    fn is_up(self) -> bool {
        self == Self::Up
    }
}

/// Normalise a scroll delta to wheel notches.
///
/// A wheel reports notches; a touchpad reports surface units, ten to a notch
/// (`gtk-4.22.4:gtk/gtkeventcontrollerscroll.c:68`).
pub fn notches(dy: f64, surface: bool) -> f64 {
    if surface {
        dy / SURFACE_UNITS_PER_NOTCH
    } else {
        dy
    }
}

/// Scroll up is GTK's negative `dy`.
pub fn direction(dy: f64) -> Option<Direction> {
    if dy < 0.0 {
        Some(Direction::Up)
    } else if dy > 0.0 {
        Some(Direction::Down)
    } else {
        None
    }
}

/// Turns scroll deltas into at most one step each.
#[derive(Debug, Default)]
pub struct Accumulator {
    remainder: f64,
    last_event_ms: Option<u64>,
    last_step_ms: Option<u64>,
    limit_logged: bool,
}

impl Accumulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed one delta in wheel notches. `now_ms` is a monotonic clock in
    /// milliseconds.
    pub fn push(&mut self, dy: f64, now_ms: u64) -> Option<Direction> {
        if self
            .last_event_ms
            .is_some_and(|last| now_ms.saturating_sub(last) >= GESTURE_GAP_MS)
        {
            self.remainder = 0.0;
            self.limit_logged = false;
        }
        self.last_event_ms = Some(now_ms);
        if dy == 0.0 {
            return None;
        }
        if self.remainder != 0.0 && self.remainder.signum() != dy.signum() {
            self.remainder = 0.0;
        }
        self.remainder += dy;
        if self.remainder.abs() < 1.0 {
            return None;
        }

        let direction = direction(self.remainder)?;
        self.remainder -= self.remainder.signum();
        if self.remainder.abs() >= 1.0 {
            // A fast wheel or a kinetic fling: drop the excess instead of
            // replaying a queue of steps afterwards.
            self.remainder = 0.0;
        }
        match self.last_step_ms {
            Some(last) if now_ms.saturating_sub(last) < STEP_INTERVAL_MS => None,
            _ => {
                self.last_step_ms = Some(now_ms);
                Some(direction)
            }
        }
    }

    /// `scroll-end`: the next gesture starts clean.
    pub fn finish(&mut self) {
        self.remainder = 0.0;
        self.last_event_ms = None;
        self.last_step_ms = None;
        self.limit_logged = false;
    }

    /// True once per gesture, for the single at-the-limit log line.
    fn note_limit(&mut self) -> bool {
        if self.limit_logged {
            false
        } else {
            self.limit_logged = true;
            true
        }
    }
}

thread_local! {
    static BASE_DPI: Cell<Option<i32>> = const { Cell::new(None) };
    static CHROME_PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    static ACCUMULATOR: RefCell<Accumulator> = RefCell::new(Accumulator::new());
}

fn settings() -> gio::Settings {
    LpApplication::default().settings()
}

/// The current scale as hundredths, clamped and snapped.
pub fn current_hundredths() -> i32 {
    let value = settings().double(KEY);
    if value.is_finite() {
        normalize_hundredths((value * 100.0).round() as i32)
    } else {
        100
    }
}

/// The current scale, 0.5–2.0.
pub fn current() -> f64 {
    f64::from(current_hundredths()) / 100.0
}

/// Save a scale and let the `changed` handlers apply it.
///
/// The value is clamped and snapped first. A no-op change does nothing.
pub fn set_hundredths(hundredths: i32) {
    let hundredths = normalize_hundredths(hundredths);
    if hundredths == current_hundredths() {
        return;
    }

    let value = f64::from(hundredths) / 100.0;
    if let Err(error) = settings().set_double(KEY, value) {
        tracing::warn!("Failed to save {KEY}: {error}");
        // The backend refused the write; still apply it for this session.
        apply(value);
    }
}

/// `Alt+0`: back to 100 %.
pub fn reset() {
    set_hundredths(100);
}

/// Install the CSS provider and apply the saved scale. Called once from the
/// application's `startup`.
pub fn startup() {
    let Some(display) = gdk::Display::default() else {
        tracing::error!("No display to install the interface-scale CSS on");
        return;
    };

    let provider = gtk::CssProvider::new();
    provider.load_from_string(&provider_css(current()));
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
    );
    CHROME_PROVIDER.with(|slot| slot.replace(Some(provider)));

    // Capture the process's font DPI before the first application of our own.
    base_dpi();
    apply(current());

    settings().connect_changed(Some(KEY), |_, _| apply(current()));
}

/// Run `f` whenever the saved scale changes.
pub fn connect_changed<F: Fn() + 'static>(f: F) {
    settings().connect_changed(Some(KEY), move |_, _| f());
}

/// Apply a scale to the process: font DPI and the fixed-size chrome.
fn apply(scale: f64) {
    let scale = f64::from(normalize_hundredths((scale * 100.0).round() as i32)) / 100.0;

    let dpi = (f64::from(base_dpi()) * scale).round() as i32;
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_xft_dpi(dpi.clamp(1024, 1024 * 1024));
    }

    CHROME_PROVIDER.with(|slot| {
        if let Some(provider) = slot.borrow().as_ref() {
            provider.load_from_string(&provider_css(scale));
        }
    });

    tracing::debug!("Interface scale applied: {scale:.2}, gtk-xft-dpi={dpi}");
}

/// The process font DPI at startup, before the interface scale touched it.
fn base_dpi() -> i32 {
    BASE_DPI.with(|slot| {
        if let Some(dpi) = slot.get() {
            return dpi;
        }

        let current = gtk::Settings::default()
            .map(|settings| settings.gtk_xft_dpi())
            .unwrap_or(-1);
        let dpi = if current > 0 { current } else { 96 * 1024 };
        slot.set(Some(dpi));
        dpi
    })
}

/// Feed an `Alt` + scroll event. Returns the new scale when it stepped.
pub fn scroll_step(dy: f64, unit: gdk::ScrollUnit) -> Option<f64> {
    let now_ms = u64::try_from(glib::monotonic_time() / 1000).unwrap_or(0);
    let delta = notches(dy, unit == gdk::ScrollUnit::Surface);

    let direction = ACCUMULATOR.with(|accumulator| accumulator.borrow_mut().push(delta, now_ms))?;

    let current = current_hundredths();
    let next = step_hundredths(current, direction.is_up());

    if next == current {
        ACCUMULATOR.with(|accumulator| {
            if accumulator.borrow_mut().note_limit() {
                tracing::debug!(
                    "Interface scale at its limit: {:.2}",
                    f64::from(current) / 100.0
                );
            }
        });
        return None;
    }

    set_hundredths(next);
    Some(f64::from(next) / 100.0)
}

/// The scroll gesture ended; clear the accumulator.
pub fn scroll_end() {
    ACCUMULATOR.with(|accumulator| accumulator.borrow_mut().finish());
}

/// The provider's contents. At exactly 100 % it is empty, so every upstream and
/// Gimage stylesheet rule is untouched; the fixed-size overrides exist only
/// while the scale is not the default.
fn provider_css(scale: f64) -> String {
    if (scale - 1.0_f64).abs() < f64::EPSILON {
        String::new()
    } else {
        chrome_css(scale)
    }
}

fn scaled_px(base: f64, scale: f64) -> i32 {
    (base * scale).round() as i32
}

/// The CSS for sizes libadwaita keeps in fixed pixels.
///
/// At 100 % every value equals upstream's, and `provider_css` empties the
/// provider entirely so upstream and Gimage stylesheet rules are untouched.
/// Selectors are deliberately narrow: a blanket `button` rule at this priority
/// would also override libadwaita's text-button and pill paddings, which are not
/// supposed to shrink.
fn chrome_css(scale: f64) -> String {
    let headerbar = scaled_px(47.0, scale);
    let button = scaled_px(24.0, scale);
    let padding = scaled_px(5.0, scale);
    let icon = scaled_px(16.0, scale);
    let text_padding = scaled_px(17.0, scale);
    let mixed_padding = scaled_px(9.0, scale);
    let circular = scaled_px(34.0, scale);
    let pill_vertical = scaled_px(10.0, scale);
    let pill_horizontal = scaled_px(32.0, scale);
    let osd_button = scaled_px(32.0, scale);
    let arrow_padding = scaled_px(9.0, scale);
    let radius = scaled_px(12.0, scale);
    let osd_padding = scaled_px(6.0, scale);
    let osd_margin = scaled_px(18.0, scale);
    let scrollbar_margin = scaled_px(42.0, scale);

    format!(
        "\
headerbar {{ min-height: {headerbar}px; }}
button.image-button {{ min-width: {button}px; min-height: {button}px; padding: {padding}px; }}
button.image-button image {{ -gtk-icon-size: {icon}px; }}
button.circular {{ min-width: {circular}px; min-height: {circular}px; padding: 0; }}
menubutton.circular > button {{ min-width: {circular}px; min-height: {circular}px; padding: 0; }}
button.pill {{ padding: {pill_vertical}px {pill_horizontal}px; }}
button.text-button {{ padding-left: {text_padding}px; padding-right: {text_padding}px; }}
button.text-button.image-button, button.image-text-button {{ padding-left: {mixed_padding}px; padding-right: {mixed_padding}px; }}
button.arrow-button {{ padding-left: {arrow_padding}px; padding-right: {arrow_padding}px; }}
button.card {{ padding: 0; }}
button.osd {{ min-width: {osd_button}px; min-height: {osd_button}px; }}
.osd-box menubutton button {{ padding-left: 0; padding-right: 0; }}
menubutton.suggested-action button {{ padding-left: {text_padding}px; padding-right: {text_padding}px; }}
.osd-box {{ border-radius: {radius}px; padding: {osd_padding}px; margin: {osd_margin}px; }}
.always-show-scrollbars .osd-box {{ margin-bottom: {scrollbar_margin}px; }}
.always-show-scrollbars .osd-box:dir(ltr) {{ margin-right: {scrollbar_margin}px; }}
.always-show-scrollbars .osd-box:dir(rtl) {{ margin-left: {scrollbar_margin}px; }}
"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_is_clamped_and_snapped_to_five_percent() {
        assert_eq!(normalize_hundredths(20), 50);
        assert_eq!(normalize_hundredths(49), 50);
        assert_eq!(normalize_hundredths(52), 50);
        assert_eq!(normalize_hundredths(53), 55);
        assert_eq!(normalize_hundredths(100), 100);
        assert_eq!(normalize_hundredths(201), 200);
        assert_eq!(normalize_hundredths(250), 200);
    }

    #[test]
    fn a_step_is_five_percent_and_stops_at_the_ends() {
        assert_eq!(step_hundredths(100, true), 105);
        assert_eq!(step_hundredths(100, false), 95);
        assert_eq!(step_hundredths(200, true), 200);
        assert_eq!(step_hundredths(50, false), 50);
    }

    #[test]
    fn one_wheel_notch_is_one_step() {
        let mut accumulator = Accumulator::new();
        assert_eq!(accumulator.push(-1.0, 0), Some(Direction::Up));
        assert_eq!(accumulator.push(0.0, 100), None);
        assert_eq!(accumulator.push(1.0, 200), Some(Direction::Down));
    }

    #[test]
    fn touchpad_surface_units_are_ten_to_a_notch() {
        assert_eq!(notches(10.0, true), 1.0);
        assert_eq!(notches(25.0, true), 2.5);
        assert_eq!(notches(-10.0, true), -1.0);
        assert_eq!(notches(1.0, false), 1.0);
        assert_eq!(notches(-3.0, false), -3.0);
    }

    #[test]
    fn touchpad_fractions_add_up_and_keep_the_remainder() {
        let mut accumulator = Accumulator::new();
        assert_eq!(accumulator.push(0.30, 0), None);
        assert_eq!(accumulator.push(0.30, 20), None);
        assert_eq!(accumulator.push(0.30, 40), None);
        assert_eq!(accumulator.push(0.30, 60), Some(Direction::Down));
        // 1.20 crossed the threshold; 0.20 stays for the next step.
        assert_eq!(accumulator.push(0.30, 80), None);
        assert_eq!(accumulator.push(0.30, 100), None);
        assert_eq!(accumulator.push(0.30, 120), Some(Direction::Down));
    }

    #[test]
    fn a_direction_reversal_drops_the_old_remainder() {
        let mut accumulator = Accumulator::new();
        assert_eq!(accumulator.push(0.6, 0), None);
        assert_eq!(accumulator.push(-0.5, 10), None);
        assert_eq!(accumulator.push(-0.6, 20), Some(Direction::Up));
    }

    #[test]
    fn a_burst_emits_at_most_one_step_per_interval() {
        let mut accumulator = Accumulator::new();
        assert_eq!(accumulator.push(1.0, 0), Some(Direction::Down));
        assert_eq!(accumulator.push(1.0, 10), None);
        assert_eq!(accumulator.push(1.0, 20), None);
        assert_eq!(accumulator.push(1.0, 30), Some(Direction::Down));
    }

    #[test]
    fn a_large_delta_drops_its_excess_instead_of_replaying_it() {
        let mut accumulator = Accumulator::new();
        assert_eq!(accumulator.push(-8.0, 0), Some(Direction::Up));
        assert_eq!(accumulator.push(-0.5, 100), None);
    }

    #[test]
    fn a_quiet_gap_starts_a_new_gesture() {
        let mut accumulator = Accumulator::new();
        assert_eq!(accumulator.push(1.0, 0), Some(Direction::Down));
        assert!(accumulator.note_limit());
        assert!(!accumulator.note_limit());
        assert_eq!(accumulator.push(1.0, GESTURE_GAP_MS), Some(Direction::Down));
        assert!(accumulator.note_limit());
    }
}
