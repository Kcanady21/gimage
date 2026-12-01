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

/// The MIME type a marked save writes for a source whose format changes.
///
/// `None` keeps JPEG and PNG sources in their own format. Every other format
/// is re-encoded: JPEG, or PNG when the decoded pixels have transparency. An
/// unknown type keeps M3b's PNG fallback.
pub fn marked_output_mime(mime_type: Option<&str>, has_transparency: bool) -> Option<&'static str> {
    match mime_type {
        Some("image/jpeg" | "image/png") => None,
        Some(_) => Some(if has_transparency {
            "image/png"
        } else {
            "image/jpeg"
        }),
        None => Some("image/png"),
    }
}

/// Offset of the alpha byte in one Cairo ARGB32 pixel.
const ALPHA_BYTE: usize = if cfg!(target_endian = "little") { 3 } else { 0 };

/// Whether any pixel is not fully opaque.
///
/// Cairo ARGB32 always carries an alpha byte, so a source without an alpha
/// channel decodes to 255 everywhere and is treated as opaque.
fn any_pixel_transparent(pixels: &[u8]) -> bool {
    pixels.chunks_exact(4).any(|pixel| pixel[ALPHA_BYTE] != 255)
}

/// A decoded original, kept between the format decision and the save so a
/// large photo is decoded once rather than twice.
#[derive(Debug)]
pub struct DecodedSource {
    surface: ImageSurface,
    mime_type: String,
    exif: Option<Vec<u8>>,
    icc_profile: Option<Vec<u8>>,
    transparent: bool,
    output_mime: Option<&'static str>,
}

impl DecodedSource {
    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }

    /// `None` keeps the source's own format; otherwise the MIME to encode.
    pub fn output_mime(&self) -> Option<&'static str> {
        self.output_mime
    }

    pub fn has_transparency(&self) -> bool {
        self.transparent
    }
}

/// Decode the original at full size with its EXIF orientation applied.
pub async fn decode_marked_source(
    source: &gio::File,
    cancellable: &gio::Cancellable,
) -> anyhow::Result<DecodedSource> {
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
    let mime_type = image.mime_type().to_string();
    let details = image.details();
    // Orientation can swap these dimensions, but the limit is the same for
    // both axes. Check before asking the loader for the full pixel buffer.
    check_dimensions(details.width(), details.height())?;
    let exif = details.metadata_exif().map(|bytes| bytes.to_vec());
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
    let mut transparent = false;
    for y in 0..height as usize {
        let start = y * stride;
        let end = start + row_bytes;
        let row = bytes
            .get(start..end)
            .context("glycin frame shorter than its stride")?;
        // Detect transparency from these pixels while they are in hand. The
        // alpha test must see every pixel, so it is done at full resolution.
        transparent |= any_pixel_transparent(row);
        pixels.extend_from_slice(row);
    }

    let icc_profile = frame
        .details()
        .color_icc_profile()
        .map(|profile| profile.to_vec());

    let surface = ImageSurface::create_for_data(
        pixels,
        Format::ARgb32,
        width as i32,
        height as i32,
        row_bytes as i32,
    )
    .context("creating a Cairo surface for the decoded image")?;

    let output_mime = marked_output_mime(Some(&mime_type), transparent);
    tracing::debug!(
        "Decoded the marked source: {width}x{height} {mime_type}, transparency={transparent}"
    );

    Ok(DecodedSource {
        surface,
        mime_type,
        exif,
        icc_profile,
        transparent,
        output_mime,
    })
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
    let decoded = decode_marked_source(source, cancellable).await?;
    render_decoded(
        source,
        decoded,
        operations,
        strokes,
        target_mime,
        cancellable,
    )
    .await
}

/// Like [`render_marked`], but the output format follows
/// [`marked_output_mime`]: JPEG and PNG stay as they are, everything else
/// becomes JPEG or, with transparency, PNG.
pub async fn render_marked_auto(
    source: &gio::File,
    operations: Option<&Operations>,
    strokes: &[Stroke],
    cancellable: &gio::Cancellable,
) -> anyhow::Result<MarkedImage> {
    let decoded = decode_marked_source(source, cancellable).await?;
    let target_mime = decoded.output_mime();
    render_decoded(
        source,
        decoded,
        operations,
        strokes,
        target_mime,
        cancellable,
    )
    .await
}

/// Draw `strokes` on an already decoded source and encode it once.
pub async fn render_decoded(
    source: &gio::File,
    decoded: DecodedSource,
    operations: Option<&Operations>,
    strokes: &[Stroke],
    target_mime: Option<&str>,
    cancellable: &gio::Cancellable,
) -> anyhow::Result<MarkedImage> {
    let DecodedSource {
        mut surface,
        mime_type: original_mime,
        exif: source_exif,
        icc_profile,
        ..
    } = decoded;
    let source_width = surface.width() as u32;
    let source_height = surface.height() as u32;

    {
        let context = CairoContext::new(&surface)?;
        for stroke in strokes {
            draw_cairo(&context, stroke);
        }
    }
    surface.flush();

    let mut size = Size::new(source_width as f64, source_height as f64);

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

    // glycin's JPEG encoder (image-rs) takes RGB without alpha. A marked
    // source that reaches the JPEG path is fully opaque — a transparent one
    // is written as PNG — so dropping the alpha byte is exact.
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
        source_width,
        source_height,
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
        // A JPEG that did not start as one has no segments to carry: gufo
        // inserts the cleaned source EXIF as one APP1 segment instead.
        ("image/jpeg", None) => metadata::write_jpeg_exif(source_exif.as_deref(), data)?,
        ("image/png", original) => {
            metadata::write_png_metadata(original, data, source_exif.as_deref())?
        }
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
    fn the_marked_output_format_is_a_three_way_decision() {
        // JPEG and PNG sources keep their own format.
        assert_eq!(marked_output_mime(Some("image/jpeg"), false), None);
        assert_eq!(marked_output_mime(Some("image/png"), true), None);

        // Everything else is re-encoded: JPEG, or PNG with transparency.
        assert_eq!(
            marked_output_mime(Some("image/heif"), false),
            Some("image/jpeg")
        );
        assert_eq!(
            marked_output_mime(Some("image/webp"), true),
            Some("image/png")
        );

        // An unknown type keeps M3b's PNG fallback.
        assert_eq!(marked_output_mime(None, false), Some("image/png"));
    }

    #[test]
    fn transparency_comes_from_any_non_opaque_alpha_pixel() {
        fn argb(pixels: [[u8; 4]; 2]) -> Vec<u8> {
            pixels.into_iter().flatten().collect()
        }

        // "No alpha channel" and "an alpha channel that is fully opaque" are
        // the same frame at this point: glycin's ARGB32 always has an alpha
        // byte and it is 255 for every pixel. Both stay JPEG.
        let opaque = argb([[10, 20, 30, 255], [40, 50, 60, 255]]);
        assert!(!any_pixel_transparent(&opaque));

        // One pixel below fully opaque is enough for PNG.
        let mut one_clear = opaque.clone();
        one_clear[4 + ALPHA_BYTE] = 254;
        assert!(any_pixel_transparent(&one_clear));

        let mut clear = opaque;
        clear[ALPHA_BYTE] = 0;
        assert!(any_pixel_transparent(&clear));
    }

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
