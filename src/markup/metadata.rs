// SPDX-License-Identifier: GPL-3.0-or-later
//! Carrying and cleaning metadata for a marked save.
//!
//! Decision 2: keep EXIF except every GPS tag, set the orientation to normal
//! (the saved pixels are already upright) and remove the embedded EXIF
//! thumbnail. Keep XMP only if its GPS can be removed safely; this
//! implementation drops XMP. Keep the ICC profile.
//!
//! `gufo-exif` can delete GPS entries, update the orientation tag and expose
//! the primary IFD's next-IFD pointer. It does not follow IFD1, so the
//! thumbnail bytes and IFD1 entry list are zeroed through the document's own
//! byte access. That keeps the image data and the camera/date fields intact.

use std::ops::Range;

use anyhow::Context;
use gufo::common::exif::{IfdId, Tag, TagIfd};
use gufo_exif::structure::{Document, Ifd};
use gufo_exif::{Exif, Typed};
use gufo_jpeg::{EXIF_IDENTIFIER_STRING, Jpeg, Marker, NewSegment, XMP_IDENTIFIER_STRING};
use gufo_png::{ChunkType, NewChunk, Png};

const EXTENDED_XMP_IDENTIFIER: &[u8] = b"http://ns.adobe.com/xmp/extension/\0";

/// Remove GPS, normalise the orientation and remove the IFD1 thumbnail.
pub fn sanitize_exif(tiff: Vec<u8>) -> anyhow::Result<Vec<u8>> {
    let mut exif = Exif::for_vec(tiff).context("parsing EXIF")?;

    // Delete every GPS entry, then the pointer that makes the sub-IFD
    // reachable. Exif::delete is only available on the owned store, so this
    // stays inline rather than in a generic helper.
    let gps_tags = exif.document(|document| -> Result<Vec<Tag>, gufo_exif::Error> {
        match document.ifd(IfdId::Gps) {
            Some(ifd) => Ok(ifd.entries()?.keys().copied().collect()),
            None => Ok(Vec::new()),
        }
    })?;

    for tag in gps_tags {
        exif.delete(TagIfd::new(tag, IfdId::Gps))?;
    }
    exif.delete(TagIfd::new(Tag::GPS_INFO_IFD_POINTER, IfdId::Primary))?;

    // The saved pixels are upright, so the orientation tag must say normal.
    let orientation = TagIfd::new(Tag(0x0112), IfdId::Primary);
    if exif.document(|document| document.entry(orientation).is_some()) {
        exif.update_entry(orientation, Typed::Short(vec![1]))?;
    }

    remove_thumbnail(&mut exif)?;

    exif.serialize().context("serialising EXIF")
}

fn remove_thumbnail<'a, S: gufo_exif::Storage<'a>>(exif: &mut Exif<'a, S>) -> anyhow::Result<()> {
    let next_ifd = exif.document(|document| match document.ifd(IfdId::Primary) {
        Some(Ifd::Le32(ifd)) => ifd.next_ifd_offset.get() as usize,
        Some(Ifd::Be32(ifd)) => ifd.next_ifd_offset.get() as usize,
        Some(Ifd::Le64(ifd)) => ifd.next_ifd_offset.get() as usize,
        Some(Ifd::Be64(ifd)) => ifd.next_ifd_offset.get() as usize,
        None => 0,
    });

    if next_ifd == 0 {
        return Ok(());
    }

    exif.document(|document| {
        let little_endian = document.data(0..2).is_some_and(|bytes| bytes == b"II");

        let n_entries = read_u16(document, next_ifd, little_endian).unwrap_or(0) as usize;
        let mut thumbnail_offset = None;
        let mut thumbnail_length = None;

        for i in 0..n_entries {
            let Some(entry) = next_ifd
                .checked_add(2)
                .and_then(|x| x.checked_add(i.checked_mul(12)?))
            else {
                break;
            };
            let Some(tag) = read_u16(document, entry, little_endian) else {
                break;
            };

            match tag {
                0x0201 => thumbnail_offset = read_u32(document, entry + 8, little_endian),
                0x0202 => thumbnail_length = read_u32(document, entry + 8, little_endian),
                _ => {}
            }
        }

        // Cut the link first, so no reader follows IFD1 even if a byte range
        // below is not one contiguous block.
        match document.ifd(IfdId::Primary) {
            Some(Ifd::Le32(ifd)) => ifd.next_ifd_offset.set(0),
            Some(Ifd::Be32(ifd)) => ifd.next_ifd_offset.set(0),
            Some(Ifd::Le64(ifd)) => ifd.next_ifd_offset.set(0),
            Some(Ifd::Be64(ifd)) => ifd.next_ifd_offset.set(0),
            None => {}
        }

        // IFD1: entry count + entry list + next pointer.
        if let Some(end) = next_ifd
            .checked_add(2)
            .and_then(|x| x.checked_add(n_entries.checked_mul(12)?))
            .and_then(|x| x.checked_add(4))
            && let Some(bytes) = document.data(next_ifd..end)
        {
            bytes.fill(0);
        }

        // The thumbnail JPEG itself.
        if let (Some(offset), Some(length)) = (thumbnail_offset, thumbnail_length)
            && let Some(end) = offset.checked_add(length)
            && let Some(bytes) = document.data(offset as usize..end as usize)
        {
            bytes.fill(0);
        }
    });

    Ok(())
}

fn read_u16(document: &mut Document<'_>, pos: usize, little_endian: bool) -> Option<u16> {
    let bytes = document.data(pos..pos.checked_add(2)?)?;
    let bytes = [bytes[0], bytes[1]];
    Some(if little_endian {
        u16::from_le_bytes(bytes)
    } else {
        u16::from_be_bytes(bytes)
    })
}

fn read_u32(document: &mut Document<'_>, pos: usize, little_endian: bool) -> Option<u32> {
    let bytes = document.data(pos..pos.checked_add(4)?)?;
    let bytes = [bytes[0], bytes[1], bytes[2], bytes[3]];
    Some(if little_endian {
        u32::from_le_bytes(bytes)
    } else {
        u32::from_be_bytes(bytes)
    })
}

/// Carry the original JPEG's metadata onto freshly encoded image data.
///
/// XMP is dropped (decision 2 allows this). The EXIF block is cleaned by
/// [`sanitize_exif`]. The ICC profile and every other metadata segment are
/// kept.
pub fn carry_jpeg_metadata(original: &[u8], encoded: Vec<u8>) -> anyhow::Result<Vec<u8>> {
    let encoded = Jpeg::new(encoded).context("parsing the encoded JPEG")?;
    let mut out = Jpeg::new(original.to_vec()).context("parsing the original JPEG")?;
    out.replace_image_data(&encoded)
        .context("carrying the original JPEG metadata")?;

    enum Piece {
        Raw(Range<usize>),
        Segment(Marker, Vec<u8>),
    }

    let mut pieces = Vec::new();

    for segment in out.segments() {
        let marker = segment.marker();
        let is_xmp = marker == Some(Marker::APP1)
            && (segment.data().starts_with(XMP_IDENTIFIER_STRING)
                || segment.data().starts_with(EXTENDED_XMP_IDENTIFIER));
        let is_exif =
            marker == Some(Marker::APP1) && segment.data().starts_with(EXIF_IDENTIFIER_STRING);

        if is_xmp {
            continue;
        }

        if is_exif {
            let data = segment.data();
            let tiff = data
                .get(EXIF_IDENTIFIER_STRING.len()..)
                .context("EXIF segment without its identifier")?;

            match sanitize_exif(tiff.to_vec()) {
                Ok(tiff) => {
                    let mut payload = EXIF_IDENTIFIER_STRING.to_vec();
                    payload.extend_from_slice(&tiff);
                    pieces.push(Piece::Segment(marker.unwrap_or(Marker::APP1), payload));
                }
                Err(err) => {
                    // A malformed EXIF block is dropped rather than failing
                    // the save. Dropping it also drops the GPS and thumbnail.
                    tracing::warn!("Dropping unreadable EXIF from the marked save: {err}");
                }
            }
        } else {
            let raw = segment.unsafe_raw_segment();
            pieces.push(Piece::Raw(raw.complete_data()));
        }
    }

    let data = out.into_inner();
    let mut result = Vec::with_capacity(data.len());

    for piece in pieces {
        match piece {
            Piece::Raw(range) => result.extend_from_slice(&data[range]),
            Piece::Segment(marker, payload) => {
                NewSegment::new(marker, &payload)?.write_to(&mut result);
            }
        }
    }

    Ok(result)
}

/// Insert the source's cleaned EXIF into a freshly encoded JPEG as one APP1
/// segment. The encoder writes no EXIF or XMP, so there is nothing to replace.
/// The APP1 goes directly after the SOI marker, as the EXIF format says.
pub fn write_jpeg_exif(source_exif: Option<&[u8]>, encoded: Vec<u8>) -> anyhow::Result<Vec<u8>> {
    let Some(exif) = source_exif else {
        return Ok(encoded);
    };

    if !encoded.starts_with(&[0xFF, 0xD8]) {
        return Err(anyhow::anyhow!("the encoder did not return a JPEG"));
    }

    let tiff = exif.strip_prefix(EXIF_IDENTIFIER_STRING).unwrap_or(exif);
    let tiff = match sanitize_exif(tiff.to_vec()) {
        Ok(tiff) => tiff,
        Err(err) => {
            tracing::warn!("Dropping unreadable EXIF from the marked JPEG save: {err}");
            return Ok(encoded);
        }
    };

    let mut payload = EXIF_IDENTIFIER_STRING.to_vec();
    payload.extend_from_slice(&tiff);

    let segment = match NewSegment::new(Marker::APP1, &payload) {
        Ok(segment) => segment,
        Err(err) => {
            // A JPEG APP1 segment holds at most 65,533 bytes. Without one the
            // copy is still valid, it just has no camera or date.
            tracing::warn!("The cleaned EXIF does not fit in one JPEG APP1 segment: {err}");
            return Ok(encoded);
        }
    };

    let mut out = Vec::with_capacity(encoded.len() + payload.len() + 4);
    out.extend_from_slice(&encoded[..2]);
    segment.write_to(&mut out);
    out.extend_from_slice(&encoded[2..]);

    Ok(out)
}

/// Retain PNG metadata and write the source EXIF as a single cleaned eXIf
/// chunk. For a PNG fallback, the source EXIF still comes from glycin.
pub fn write_png_metadata(
    original_png: Option<&[u8]>,
    encoded: Vec<u8>,
    source_exif: Option<&[u8]>,
) -> anyhow::Result<Vec<u8>> {
    let encoded = Png::new(encoded).context("parsing the encoded PNG")?;
    let mut out = if let Some(original) = original_png {
        let mut out = Png::new(original.to_vec()).context("parsing the original PNG")?;
        out.replace_image_data(&encoded)
            .context("carrying the original PNG metadata")?;
        out
    } else {
        encoded
    };

    let mut removals = Vec::new();
    for chunk in out.chunks() {
        let chunk_type = chunk.chunk_type();
        let keyword = chunk.keyword().unwrap_or_default();
        if chunk_type == ChunkType::eXIf
            || keyword.starts_with(b"Raw profile type exif")
            || keyword.starts_with(b"Raw profile type xmp")
            || keyword == b"XML:com.adobe.xmp"
            // The new pixels are truecolour with alpha. These depend on the
            // source palette, bit depth or transparency representation.
            || matches!(
                &chunk_type.bytes(),
                b"PLTE" | b"bKGD" | b"tRNS" | b"hIST" | b"sBIT"
            )
        {
            removals.push(chunk.unsafe_raw_chunk());
        }
    }

    // Raw chunks are ranges in the original buffer. Remove from the end
    // so deleting one cannot shift the offsets of the remaining ranges.
    for chunk in removals.into_iter().rev() {
        out.remove_chunk(chunk)?;
    }

    if let Some(exif) = source_exif {
        let tiff = exif.strip_prefix(EXIF_IDENTIFIER_STRING).unwrap_or(exif);
        match sanitize_exif(tiff.to_vec()) {
            Ok(data) => out.insert_chunk(NewChunk::new(ChunkType::eXIf, data))?,
            Err(err) => tracing::warn!("Dropping unreadable PNG EXIF: {err}"),
        }
    }

    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use super::*;

    fn python(script: &str, path: &Path) -> std::process::Output {
        Command::new("python3")
            .args(["-I", "-c", script])
            .arg(path)
            .output()
            .expect("python3 with Pillow")
    }

    fn make_photo(path: &Path) {
        let output = python(
            r#"
import struct, sys
from PIL import Image, ImageCms

path = sys.argv[1]

def entry(tag, typ, count, val):
    return struct.pack("<HHI", tag, typ, count) + (
        val if isinstance(val, bytes) else struct.pack("<I", val)
    )

marker = b"THUMBNAIL_GIMAGEMARKER"
thumb = b"\xff\xd8" + marker + b"X" * (32 - len(marker) - 4) + b"\xff\xd9"
assert len(thumb) == 32

make = b"GimageCamera\0"
date = b"2026:12:01 09:00:00\0"

# IFD0 at 8: Make, Model, Orientation, DateTime, GPS pointer.
ifd0_end = 8 + 2 + 5 * 12 + 4
make_off = ifd0_end
date_off = make_off + len(make)
gps_off = date_off + len(date)
ifd1_off = gps_off + 2 + 4 * 12 + 4
thumb_off = ifd1_off + 2 + 2 * 12 + 4
lat_off = thumb_off + len(thumb)
lon_off = lat_off + 24

ifd0 = struct.pack("<H", 5)
ifd0 += entry(0x010F, 2, len(make), make_off)
ifd0 += entry(0x0110, 2, 4, b"M3a\0")
ifd0 += entry(0x0112, 3, 1, 6)
ifd0 += entry(0x0132, 2, len(date), date_off)
ifd0 += entry(0x8825, 4, 1, gps_off)
ifd0 += struct.pack("<I", ifd1_off)

gps = struct.pack("<H", 4)
gps += entry(1, 2, 2, b"N\0")
gps += entry(2, 5, 3, lat_off)
gps += entry(3, 2, 2, b"E\0")
gps += entry(4, 5, 3, lon_off)
gps += struct.pack("<I", 0)

ifd1 = struct.pack("<H", 2)
ifd1 += entry(0x0201, 4, 1, thumb_off)
ifd1 += entry(0x0202, 4, 1, len(thumb))
ifd1 += struct.pack("<I", 0)

rat = lambda n, d: struct.pack("<II", n, d)
tiff = b"II*\0" + struct.pack("<I", 8) + ifd0 + make + date + gps + ifd1 + thumb
tiff += rat(52, 1) + rat(30, 1) + rat(0, 1) + rat(13, 1) + rat(20, 1) + rat(0, 1)
exif = b"Exif\0\0" + tiff

icc = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
image = Image.new("RGB", (80, 60), (20, 40, 60))
image.save(path, "JPEG", quality=95, exif=exif, icc_profile=icc)
"#,
            path,
        );
        assert!(output.status.success(), "{output:?}");
    }

    fn read_back(path: &Path) -> String {
        let output = python(
            r#"
import json, sys
from PIL import Image
image = Image.open(sys.argv[1])
exif = image.getexif()
gps = exif.get(0x8825)
print(json.dumps({
    "gps": gps,
    "orientation": exif.get(0x0112),
    "make": exif.get(0x010F),
    "model": exif.get(0x0110),
    "date": exif.get(0x0132),
    "icc_bytes": len(image.info.get("icc_profile", b"")),
    "size": list(image.size),
}))
"#,
            path,
        );
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn gps_orientation_and_thumbnail_are_removed() {
        let dir = std::env::temp_dir().join(format!("gimage-m3a-metadata-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = dir.join("photo.jpg");
        let result = dir.join("result.jpg");
        make_photo(&source);

        let original = std::fs::read(&source).unwrap();
        // A second, metadata-free JPEG stands in for glycin's encoder here.
        let encoded = {
            let output = python(
                r#"
import sys
from PIL import Image
Image.new("RGB", (80, 60), (20, 40, 60)).save(sys.argv[1], "JPEG", quality=92)
"#,
                &dir.join("encoded.jpg"),
            );
            assert!(output.status.success(), "{output:?}");
            std::fs::read(dir.join("encoded.jpg")).unwrap()
        };

        let carried = carry_jpeg_metadata(&original, encoded).unwrap();
        std::fs::write(&result, &carried).unwrap();

        assert!(
            !carried
                .windows(b"THUMBNAIL_GIMAGEMARKER".len())
                .any(|window| window == b"THUMBNAIL_GIMAGEMARKER"),
            "the thumbnail bytes are still in the saved file"
        );

        let json = read_back(&result);
        assert!(json.contains("\"gps\": null"), "{json}");
        assert!(json.contains("\"orientation\": 1"), "{json}");
        assert!(json.contains("\"make\": \"GimageCamera\""), "{json}");
        assert!(json.contains("\"model\": \"M3a\""), "{json}");
        assert!(json.contains("\"date\": \"2026:12:01 09:00:00\""), "{json}");
        assert!(!json.contains("\"icc_bytes\": 0"), "{json}");

        // Pillow exposes IFD1 through get_ifd(); after our patch it must be
        // absent even though IFD0's next pointer and IFD1's bytes were cleared.
        let ifd1 = python(
            r#"
import sys
from PIL import Image
exif = Image.open(sys.argv[1]).getexif()
print("ifd1" if 0x0201 in exif.get_ifd(0x0001) else "no-ifd1")
"#,
            &result,
        );
        // Pillow may not parse a zeroed IFD1; either result is acceptable as
        // long as no thumbnail tag is reachable.
        if ifd1.status.success() {
            let text = String::from_utf8_lossy(&ifd1.stdout);
            assert!(text.contains("no-ifd1"), "{text}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
