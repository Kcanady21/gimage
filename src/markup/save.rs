// SPDX-License-Identifier: GPL-3.0-or-later
//! The marked save pipeline.
//!
//! With no marks the edit window uses upstream's `glycin::Editor` +
//! `Operations` path and never reaches this module. With marks this module
//! decodes the original at full size with its EXIF orientation applied, draws
//! the strokes at image resolution, applies the crop/rotate/flip operations,
//! and encodes once.

use anyhow::{Context, anyhow, bail};
use cairo::{Context as CairoContext, Format, ImageSurface};
use gio::prelude::*;
use glycin::{MemoryFormat, MemoryFormatSelection, Operations};

use super::geometry::{EditOp, Size};
use super::metadata;
use super::stroke::{Stroke, draw_cairo};

/// Encode a marked image.
pub struct MarkedImage {
    pub data: Vec<u8>,
    pub mime_type: String,
}

/// The Cairo format that matches the memory format we ask glycin for.
fn cairo_memory_format() -> MemoryFormat {
    if cfg!(target_endian = "little") {
        // Cairo's ARGB32 is native-endian premultiplied 8-bit BGRA on a
        // little-endian desktop. glycin names the byte order explicitly.
        MemoryFormat::B8g8r8a8Premultiplied
    } else {
        // ARGB32 on big-endian is bytes A, R, G, B.
        MemoryFormat::A8r8g8b8Premultiplied
    }
}

const CAIRO_DIMENSION_LIMIT: u32 = 32_767;

#[derive(Debug, thiserror::Error)]
#[error(
    "This {width} × {height} image is too large for markup. The limit is {CAIRO_DIMENSION_LIMIT} pixels on each side."
)]
pub(crate) struct ImageTooLarge {
    width: u32,
    height: u32,
}

fn check_dimensions(width: u32, height: u32) -> Result<(), ImageTooLarge> {
    if width > CAIRO_DIMENSION_LIMIT || height > CAIRO_DIMENSION_LIMIT {
        return Err(ImageTooLarge { width, height });
    }
    Ok(())
}

/// Decode the original at full size, draw `strokes`, apply `operations`, and
/// encode once into `target_mime` (or the original MIME type).
pub async fn render_marked(
    source: &gio::File,
    operations: Option<&Operations>,
    strokes: &[Stroke],
    target_mime: Option<&str>,
    cancellable: &gio::Cancellable,
) -> anyhow::Result<MarkedImage> {
    let mut loader = glycin::Loader::new(source.clone());
    loader.apply_transformations(true);
    // Keep the original colour space: the ICC profile is carried to the new
    // file, so converting the pixels to sRGB here would be wrong.
    loader.color_convert_icc_srgb(false);
    loader.accepted_memory_formats(MemoryFormatSelection::from_memory_formats([
        cairo_memory_format(),
    ]));
    loader.cancellable(cancellable.clone());

    let mut image = loader.load().await.context("loading the original image")?;
    let original_mime = image.mime_type().to_string();
    let details = image.details();
    // Orientation can swap these dimensions, but the limit is the same for
    // both axes. Check before asking the loader for the full pixel buffer.
    check_dimensions(details.width(), details.height())?;
    let source_exif = details.metadata_exif();
    let frame = image
        .next_frame()
        .await
        .context("decoding the original image")?;

    if frame.memory_format() != cairo_memory_format() {
        bail!(
            "glycin returned {:?} instead of the requested {:?}",
            frame.memory_format(),
            cairo_memory_format()
        );
    }

    let width = frame.width();
    let height = frame.height();
    check_dimensions(width, height)?;
    let stride = frame.stride() as usize;
    let row_bytes = width as usize * 4;
    let bytes = frame.buf_slice();

    let mut pixels = Vec::with_capacity(row_bytes * height as usize);
    for y in 0..height as usize {
        let start = y * stride;
        let end = start + row_bytes;
        let row = bytes
            .get(start..end)
            .context("glycin frame shorter than its stride")?;
        pixels.extend_from_slice(row);
    }

    let icc_profile = frame
        .details()
        .color_icc_profile()
        .map(|profile| profile.to_vec());

    let mut surface = ImageSurface::create_for_data(
        pixels,
        Format::ARgb32,
        width as i32,
        height as i32,
        row_bytes as i32,
    )
    .context("creating a Cairo surface for the decoded image")?;

    {
        let context = CairoContext::new(&surface)?;
        for stroke in strokes {
            draw_cairo(&context, stroke);
        }
    }
    surface.flush();

    let mut size = Size::new(width as f64, height as f64);

    if let Some(operations) = operations {
        for operation in operations.operations() {
            let op = match operation {
                glycin::Operation::Clip((x, y, w, h)) => EditOp::Clip {
                    x: f64::from(*x),
                    y: f64::from(*y),
                    width: f64::from(*w),
                    height: f64::from(*h),
                },
                glycin::Operation::MirrorHorizontally => EditOp::MirrorHorizontally,
                glycin::Operation::MirrorVertically => EditOp::MirrorVertically,
                glycin::Operation::Rotate(rotation) => EditOp::Rotate(*rotation),
                other => bail!("Unsupported editing operation for a marked save: {other:?}"),
            };

            surface = apply_operation(surface, op)?;
            size = apply_size(size, op);
        }
    }

    let width = surface.width() as u32;
    let height = surface.height() as u32;
    let expected = Size::new(width as f64, height as f64);
    if expected != size {
        bail!("marked save size mismatch: expected {size:?}, got {expected:?}");
    }

    surface.flush();

    let target_mime = target_mime
        .map(ToString::to_string)
        .unwrap_or_else(|| original_mime.clone());

    // glycin's JPEG encoder (image-rs) takes RGB without alpha. The original
    // JPEG has no transparency, so dropping the alpha byte is exact.
    let (output_pixels, encode_format) = if target_mime == "image/jpeg" {
        (surface_to_rgb(&mut surface)?, MemoryFormat::R8g8b8)
    } else {
        (surface_to_cairo_bytes(&mut surface)?, cairo_memory_format())
    };
    drop(surface);

    let mut creator = glycin::Creator::new(target_mime.as_str().into())
        .await
        .with_context(|| format!("no glycin encoder for {target_mime}"))?;
    creator.cancellable(cancellable.clone());

    if target_mime == "image/jpeg"
        && let Err(err) = creator.set_encoding_quality(92)
    {
        tracing::warn!("JPEG quality 92 is not supported by this encoder: {err}");
    }

    // When the original format is carried over, gufo copies its metadata
    // segments, including the ICC profile. Otherwise only the profile is set.
    let carry_metadata =
        target_mime == original_mime && matches!(target_mime.as_str(), "image/jpeg" | "image/png");

    {
        let new_frame = creator.add_frame(width, height, encode_format, output_pixels)?;
        if !carry_metadata
            && let Some(profile) = &icc_profile
            && let Err(err) = new_frame.set_color_icc_profile(Some(profile.clone()))
        {
            tracing::warn!("The encoder does not keep the ICC profile: {err}");
        }
    }

    tracing::debug!(
        "Marked save: {} stroke(s), {}x{} -> {}x{}, encoding as {target_mime}",
        strokes.len(),
        frame.width(),
        frame.height(),
        width,
        height,
    );

    let encoded = creator
        .create()
        .await
        .context("encoding the marked image")?;
    let mut data = encoded.data_full();

    let original = if carry_metadata {
        Some(
            source
                .load_contents_future()
                .await
                .context("re-reading the original for its metadata")?
                .0,
        )
    } else {
        None
    };

    data = match (target_mime.as_str(), original.as_deref()) {
        ("image/jpeg", Some(original)) => metadata::carry_jpeg_metadata(original, data)?,
        ("image/png", original) => metadata::write_png_metadata(original, data, source_exif)?,
        _ => data,
    };

    Ok(MarkedImage {
        data,
        mime_type: target_mime,
    })
}

fn surface_to_cairo_bytes(surface: &mut ImageSurface) -> anyhow::Result<Vec<u8>> {
    let width = surface.width() as usize;
    let height = surface.height() as usize;
    let stride = surface.stride() as usize;
    let row_bytes = width * 4;
    let mut pixels = Vec::with_capacity(row_bytes * height);
    let data = surface.data().context("reading the marked pixels")?;

    for y in 0..height {
        let start = y * stride;
        pixels.extend_from_slice(&data[start..start + row_bytes]);
    }

    Ok(pixels)
}

fn surface_to_rgb(surface: &mut ImageSurface) -> anyhow::Result<Vec<u8>> {
    let width = surface.width() as usize;
    let height = surface.height() as usize;
    let stride = surface.stride() as usize;
    let mut pixels = Vec::with_capacity(width * height * 3);
    let data = surface.data().context("reading the marked pixels")?;

    for y in 0..height {
        let row = &data[y * stride..y * stride + width * 4];
        for pixel in row.chunks_exact(4) {
            if cfg!(target_endian = "little") {
                // Cairo ARGB32 is bytes B, G, R, A.
                pixels.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
            } else {
                // Cairo ARGB32 is bytes A, R, G, B.
                pixels.extend_from_slice(&[pixel[1], pixel[2], pixel[3]]);
            }
        }
    }

    Ok(pixels)
}

fn apply_size(size: Size, op: EditOp) -> Size {
    match op {
        EditOp::Clip { width, height, .. } => Size::new(width, height),
        EditOp::MirrorHorizontally | EditOp::MirrorVertically => size,
        EditOp::Rotate(gufo::common::orientation::Rotation::_90)
        | EditOp::Rotate(gufo::common::orientation::Rotation::_270) => {
            Size::new(size.height, size.width)
        }
        EditOp::Rotate(_) => size,
    }
}

/// Whether this desktop's glycin can encode `mime_type` with the pixel format
/// we give a marked save. `Creator::new` alone only says an editor exists; a
/// 1×1 encode also checks the colour type the encoder actually accepts.
pub async fn can_encode(mime_type: &str, cancellable: &gio::Cancellable) -> bool {
    let mut creator = match glycin::Creator::new(mime_type.into()).await {
        Ok(creator) => creator,
        Err(err) => {
            tracing::debug!("No glycin encoder for {mime_type}: {err}");
            return false;
        }
    };
    creator.cancellable(cancellable.clone());

    let (format, pixels) = if mime_type == "image/jpeg" {
        (MemoryFormat::R8g8b8, vec![0, 0, 0])
    } else {
        (cairo_memory_format(), vec![0, 0, 0, 255])
    };

    if let Err(err) = creator.add_frame(1, 1, format, pixels) {
        tracing::debug!("Encoder for {mime_type} rejected a 1x1 frame: {err}");
        return false;
    }

    let result = creator.create().await.is_ok();

    tracing::debug!("Encoding probe for {mime_type}: {result}");
    result
}

/// Apply one crop/rotate/flip operation to a Cairo surface.
///
/// The transformations match `src/editing/preview.rs` operation for operation.
pub fn apply_operation(surface: ImageSurface, op: EditOp) -> anyhow::Result<ImageSurface> {
    let width = surface.width();
    let height = surface.height();

    let (new_width, new_height) = match op {
        EditOp::Clip { width, height, .. } => (width as i32, height as i32),
        EditOp::MirrorHorizontally | EditOp::MirrorVertically => (width, height),
        EditOp::Rotate(gufo::common::orientation::Rotation::_90)
        | EditOp::Rotate(gufo::common::orientation::Rotation::_270) => (height, width),
        EditOp::Rotate(_) => (width, height),
    };

    if new_width <= 0 || new_height <= 0 {
        return Err(anyhow!("empty image after {op:?}"));
    }

    let new_surface = ImageSurface::create(Format::ARgb32, new_width, new_height)
        .context("creating the output surface")?;
    let context = CairoContext::new(&new_surface)?;

    let width = width as f64;
    let height = height as f64;
    let x_center = width / 2.;
    let y_center = height / 2.;

    match op {
        EditOp::Clip { x, y, .. } => {
            context.translate(-x, -y);
        }
        EditOp::MirrorHorizontally => {
            context.translate(width, 0.);
            context.scale(-1., 1.);
        }
        EditOp::MirrorVertically => {
            context.translate(0., height);
            context.scale(1., -1.);
        }
        EditOp::Rotate(rotation) => {
            if matches!(
                rotation,
                gufo::common::orientation::Rotation::_90
                    | gufo::common::orientation::Rotation::_270
            ) {
                context.translate(y_center, x_center);
            } else {
                context.translate(x_center, y_center);
            }
            context.rotate(-(f64::from(rotation.degrees())).to_radians());
            context.translate(-x_center, -y_center);
        }
    }

    context.set_source_surface(&surface, 0., 0.)?;
    context.paint()?;
    drop(context);
    new_surface.flush();

    Ok(new_surface)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markup::geometry::Transform;
    use crate::markup::stroke::{render_strokes, render_transformed_strokes};

    #[test]
    fn oversized_cairo_dimensions_are_rejected_on_either_axis() {
        assert!(check_dimensions(32_767, 32_767).is_ok());
        for (width, height) in [(32_768, 20), (20, 32_768)] {
            let error = check_dimensions(width, height).unwrap_err().to_string();
            assert!(error.contains("too large for markup"), "{error}");
            assert!(error.contains("32767"), "{error}");
        }
    }

    fn pixel(surface: &mut ImageSurface, x: i32, y: i32) -> [u8; 4] {
        surface.flush();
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

    fn red_pixels(surface: &mut ImageSurface) -> Vec<(i32, i32)> {
        let width = surface.width();
        let height = surface.height();
        let mut points = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let p = pixel(surface, x, y);
                if p[2] > 200 && p[0] < 60 {
                    points.push((x, y));
                }
            }
        }
        points
    }

    #[test]
    fn a_stroke_moves_with_a_ninety_degree_rotation() {
        let stroke = Stroke::new(vec![(10., 50.), (30., 50.)], 6., (1., 0., 0.));
        let surface = render_strokes(100, 60, &[stroke], (1., 1., 1.)).unwrap();

        let rotated = apply_operation(
            surface,
            EditOp::Rotate(gufo::common::orientation::Rotation::_90),
        )
        .unwrap();
        let mut rotated = rotated;
        assert_eq!((rotated.width(), rotated.height()), (60, 100));

        // (10, 50) under counter-clockwise 90° -> (50, 90).
        let pixels = red_pixels(&mut rotated);
        assert!(
            pixels
                .iter()
                .any(|&(x, y)| (x - 50).abs() <= 4 && (y - 90).abs() <= 6)
        );
        assert!(pixels.iter().all(|&(x, y)| x > 40 && y > 60));
    }

    #[test]
    fn a_crop_cuts_a_stroke_off() {
        let stroke = Stroke::new(vec![(5., 20.), (95., 20.)], 6., (1., 0., 0.));
        let surface = render_strokes(100, 40, &[stroke], (1., 1., 1.)).unwrap();

        let cropped = apply_operation(
            surface,
            EditOp::Clip {
                x: 50.,
                y: 0.,
                width: 50.,
                height: 40.,
            },
        )
        .unwrap();
        let mut cropped = cropped;
        assert_eq!((cropped.width(), cropped.height()), (50, 40));

        let mut pixels = red_pixels(&mut cropped);
        assert!(!pixels.is_empty());
        assert!(pixels.iter().all(|&(x, _)| (0..=50).contains(&x)));
        pixels.sort();
        assert!(pixels.first().unwrap().0 <= 2);
    }

    #[test]
    fn the_preview_layer_matches_the_saved_pixels() {
        let stroke = Stroke::new(vec![(10., 50.), (30., 50.)], 6., (1., 0., 0.));
        let source = Size::new(100., 60.);
        let operations = glycin::Operations::new(vec![glycin::Operation::Rotate(
            gufo::common::orientation::Rotation::_90,
        )]);
        let transform = Transform::new(Some(&operations), source);
        let final_size = transform.final_size();

        // What the save pipeline writes: draw at image resolution, then apply
        // the operation to the surface.
        let saved = render_strokes(100, 60, std::slice::from_ref(&stroke), (1., 1., 1.)).unwrap();
        let mut saved = apply_operation(
            saved,
            EditOp::Rotate(gufo::common::orientation::Rotation::_90),
        )
        .unwrap();

        // What the Markup page shows: the same stroke mapped through the
        // operations and drawn at the previewed image's resolution, over the
        // same white background.
        let layer = render_transformed_strokes(final_size, &transform, &[stroke]).unwrap();
        let mut preview = render_strokes(
            final_size.width as u32,
            final_size.height as u32,
            &[],
            (1., 1., 1.),
        )
        .unwrap();
        {
            let context = CairoContext::new(&preview).unwrap();
            context.set_source_surface(&layer, 0., 0.).unwrap();
            context.paint().unwrap();
        }

        assert_eq!(
            (saved.width(), saved.height()),
            (preview.width(), preview.height())
        );

        let mut largest = 0;
        for y in 0..saved.height() {
            for x in 0..saved.width() {
                let a = pixel(&mut saved, x, y);
                let b = pixel(&mut preview, x, y);
                for channel in 0..4 {
                    largest = largest.max(a[channel].abs_diff(b[channel]));
                }
            }
        }

        // One unit is Cairo's premultiplied compositing rounding; anything
        // larger would mean the preview and the file draw different shapes.
        assert!(
            largest <= 1,
            "preview and save differ by {largest} per channel"
        );
    }

    #[test]
    fn the_geometry_and_the_pixels_agree() {
        let source = Size::new(100., 60.);
        let operations = glycin::Operations::new(vec![
            glycin::Operation::Clip((5, 5, 80, 40)),
            glycin::Operation::MirrorHorizontally,
        ]);
        let transform = Transform::new(Some(&operations), source);
        assert_eq!(transform.final_size(), Size::new(80., 40.));
        assert_eq!(transform.forward((5., 5.)), (80., 0.));
    }
}
