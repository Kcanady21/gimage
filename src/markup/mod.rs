// SPDX-License-Identifier: GPL-3.0-or-later
//! Built-in markup (M3).
//!
//! Marks are stored as vector strokes in *oriented original image pixels*:
//! the picture's own pixels after its EXIF orientation is applied, but before
//! this editing session's crop, rotation and flip. The geometry module maps
//! those coordinates forward and back through the session's
//! [`glycin::Operations`], so the same strokes can be shown on the Markup
//! page, previewed on the Crop page, and drawn at full resolution on save.

pub mod geometry;
pub mod history;
pub mod metadata;
pub mod save;
pub mod shape;
pub mod state;
pub mod stroke;

pub use state::MarkupState;
pub use stroke::Stroke;
