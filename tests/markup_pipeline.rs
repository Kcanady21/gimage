// SPDX-License-Identifier: GPL-3.0-or-later
//! The marked save pipeline on real files, without the GUI.
//!
//! Creates a JPEG with GPS, orientation 6 and an embedded IFD1 thumbnail,
//! draws a stroke, rotates the picture, saves, and reads the result back. A
//! PNG with an ICC profile and a PNG export from WebP are also checked.

use std::path::Path;

use gimage::markup::Stroke;
use gimage::markup::save::render_marked;

fn python(script: &str, args: &[&str]) -> std::process::Output {
    let mut command = std::process::Command::new("python3");
    command.args(["-I", "-c", script]);
    command.args(args);
    command.output().expect("python3 with Pillow")
}

fn make_jpeg(path: &Path) {
    let output = python(
        r#"
import struct, sys
from PIL import Image, ImageCms
from pathlib import Path

path = sys.argv[1]

def entry(tag, typ, count, val):
    return struct.pack("<HHI", tag, typ, count) + (
        val if isinstance(val, bytes) else struct.pack("<I", val)
    )

marker = b"THUMBNAIL_GIMAGEMARKER"
thumb = b"\xff\xd8" + marker + b"X" * (32 - len(marker) - 4) + b"\xff\xd9"
make = b"GimageCamera\0"
date = b"2026:12:01 09:00:00\0"

ifd0_end = 8 + 2 + 6 * 12 + 4
make_off = ifd0_end
date_off = make_off + len(make)
exif_off = date_off + len(date)
gps_off = exif_off + 2 + 12 + 4
ifd1_off = gps_off + 2 + 4 * 12 + 4
thumb_off = ifd1_off + 2 + 2 * 12 + 4
lat_off = thumb_off + len(thumb)
lon_off = lat_off + 24

ifd0 = struct.pack("<H", 6)
ifd0 += entry(0x010F, 2, len(make), make_off)
ifd0 += entry(0x0110, 2, 4, b"M3a\0")
ifd0 += entry(0x0112, 3, 1, 6)
ifd0 += entry(0x0132, 2, len(date), date_off)
ifd0 += entry(0x8769, 4, 1, exif_off)
ifd0 += entry(0x8825, 4, 1, gps_off)
ifd0 += struct.pack("<I", ifd1_off)

exif_ifd = struct.pack("<H", 1) + entry(0x9003, 2, len(date), date_off) + struct.pack("<I", 0)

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
tiff = b"II*\0" + struct.pack("<I", 8) + ifd0 + make + date + exif_ifd + gps + ifd1 + thumb
tiff += rat(52, 1) + rat(30, 1) + rat(0, 1) + rat(13, 1) + rat(20, 1) + rat(0, 1)
icc = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()

Image.new("RGB", (200, 100), (30, 60, 90)).save(
    path, "JPEG", quality=95, exif=b"Exif\0\0" + tiff, icc_profile=icc,
    xmp=b"<xmp>GPSLatitude=52</xmp>"
)
# Add an extended XMP APP1 segment to the fixture.
file = Path(path)
jpeg = file.read_bytes()
extended = b"http://ns.adobe.com/xmp/extension/\0GPS_LONGITUDE_FIXTURE"
file.write_bytes(jpeg[:2] + b"\xff\xe1" + struct.pack(">H", len(extended) + 2)
                 + extended + jpeg[2:])
"#,
        &[path.to_str().unwrap()],
    );
    assert!(output.status.success(), "{output:?}");
}

fn make_metadata_images(png: &Path, webp: &Path, jpeg: &Path) {
    let output = python(
        r#"
import sys
from PIL import Image, PngImagePlugin, features
source = Image.open(sys.argv[3])
exif = bytearray(source.info["exif"])
# The third entry of this known fixture is Orientation. Its TIFF value
# starts at 8 + 2 + 2*12 + 8, plus the six-byte EXIF signature.
exif[48] = 1
icc = source.info["icc_profile"]
image = Image.new("RGB", (120, 80), (10, 20, 30))
text = PngImagePlugin.PngInfo()
text.add_itxt("XML:com.adobe.xmp", "<xmp>GPSLatitude=52</xmp>")
text.add_text("Raw profile type exif", "legacy exif data")
text.add_text("Description", "keep this description")
image.save(sys.argv[1], "PNG", exif=exif, icc_profile=icc, pnginfo=text)
if features.check("webp"):
    image.save(sys.argv[2], "WEBP", lossless=True, exif=bytes(exif), icc_profile=icc)
"#,
        &[
            png.to_str().unwrap(),
            webp.to_str().unwrap(),
            jpeg.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn marked_save_keeps_marks_and_drops_gps() {
    if !std::process::Command::new("python3")
        .args(["-I", "-c", "import PIL"])
        .status()
        .is_ok_and(|status| status.success())
    {
        eprintln!("Skipping the markup pipeline test: python3 -I cannot import Pillow.");
        return;
    }

    let dir = std::env::temp_dir().join(format!("gimage-m3a-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    // Keep glycin's loader config and any cache in this scratch folder.
    for (key, folder) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_STATE_HOME", "state"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
    ] {
        let path = dir.join(folder);
        std::fs::create_dir_all(&path).unwrap();
        // SAFETY: this integration-test binary has one test and runs in its
        // own process, so no other thread reads the environment concurrently.
        unsafe { std::env::set_var(key, path) };
    }

    let jpeg_source = dir.join("photo.jpg");
    let jpeg_output = dir.join("photo-out.jpg");
    make_jpeg(&jpeg_source);

    let file = gio::File::for_path(&jpeg_source);
    let stroke = Stroke::new(vec![(50., 20.), (50., 180.)], 10., (1., 0., 0.));
    let operations = glycin::Operations::new(vec![glycin::Operation::Rotate(
        gufo::common::orientation::Rotation::_90,
    )]);

    let jpeg = gtk::glib::MainContext::default()
        .block_on(render_marked(
            &file,
            Some(&operations),
            &[stroke],
            Some("image/jpeg"),
            &gio::Cancellable::new(),
        ))
        .unwrap();
    std::fs::write(&jpeg_output, &jpeg.data).unwrap();

    assert!(
        !jpeg
            .data
            .windows(b"THUMBNAIL_GIMAGEMARKER".len())
            .any(|window| window == b"THUMBNAIL_GIMAGEMARKER"),
        "the thumbnail bytes are still in the saved file"
    );

    assert!(
        [b"GPSLatitude=52".as_slice(), b"GPS_LONGITUDE_FIXTURE"]
            .iter()
            .all(|marker| !jpeg
                .data
                .windows(marker.len())
                .any(|bytes| bytes == *marker)),
        "XMP packets are still present in the saved JPEG"
    );

    let output = python(
        r#"
import json, sys
from PIL import Image
image = Image.open(sys.argv[1])
exif = image.getexif()
print(json.dumps({
    "size": list(image.size),
    "gps": exif.get(0x8825),
    "orientation": exif.get(0x0112),
    "make": exif.get(0x010F),
    "model": exif.get(0x0110),
    "date": exif.get(0x0132),
    "icc_bytes": len(image.info.get("icc_profile", b"")),
    "stroke": list(image.convert("RGB").getpixel((100, 50))),
}))
"#,
        &[jpeg_output.to_str().unwrap()],
    );
    assert!(output.status.success(), "{output:?}");
    let json = String::from_utf8(output.stdout).unwrap();

    assert!(json.contains("\"size\": [200, 100]"), "{json}");
    assert!(json.contains("\"gps\": null"), "{json}");
    assert!(json.contains("\"orientation\": 1"), "{json}");
    assert!(json.contains("\"make\": \"GimageCamera\""), "{json}");
    assert!(json.contains("\"model\": \"M3a\""), "{json}");
    assert!(json.contains("\"date\": \"2026:12:01 09:00:00\""), "{json}");
    assert!(!json.contains("\"icc_bytes\": 0"), "{json}");
    // JPEG compression moves the pure red a little.
    assert!(json.contains("\"stroke\": [25"), "{json}");

    let png_source = dir.join("shot.png");
    let png_output = dir.join("shot-out.png");
    let webp_source = dir.join("shot.webp");
    make_metadata_images(&png_source, &webp_source, &jpeg_source);

    let file = gio::File::for_path(&png_source);
    let stroke = Stroke::new(vec![(20., 40.), (100., 40.)], 8., (1., 0., 0.));
    let png = gtk::glib::MainContext::default()
        .block_on(render_marked(
            &file,
            None,
            &[stroke],
            Some("image/png"),
            &gio::Cancellable::new(),
        ))
        .unwrap();
    std::fs::write(&png_output, &png.data).unwrap();

    check_png_metadata(&png_source, &png_output, true);

    // Exercise the cross-format writer with a readily generated non-PNG
    // source. The live HEIC case also exercises the no-encoder decision.
    if webp_source.exists() {
        let fallback_output = dir.join("webp-as-png.png");
        let stroke = Stroke::new(vec![(20., 40.), (100., 40.)], 8., (1., 0., 0.));
        let fallback = gtk::glib::MainContext::default()
            .block_on(render_marked(
                &gio::File::for_path(&webp_source),
                None,
                &[stroke],
                Some("image/png"),
                &gio::Cancellable::new(),
            ))
            .unwrap();
        assert_eq!(fallback.mime_type, "image/png");
        std::fs::write(&fallback_output, &fallback.data).unwrap();
        check_png_metadata(&webp_source, &fallback_output, false);
    } else {
        eprintln!("Skipping WebP source fixture: Pillow was built without WebP.");
    }

    // A crop that cuts the stroke: the visible part is x' = 0..20, the rest of
    // the 40-pixel-wide crop is background.
    let cropped_output = dir.join("shot-cropped.png");
    let file = gio::File::for_path(&png_source);
    let stroke = Stroke::new(vec![(5., 20.), (80., 20.)], 8., (1., 0., 0.));
    let operations = glycin::Operations::new(vec![glycin::Operation::Clip((60, 0, 40, 40))]);
    let cropped = gtk::glib::MainContext::default()
        .block_on(render_marked(
            &file,
            Some(&operations),
            &[stroke],
            Some("image/png"),
            &gio::Cancellable::new(),
        ))
        .unwrap();
    std::fs::write(&cropped_output, &cropped.data).unwrap();

    let output = python(
        r#"
import json, sys
from PIL import Image
image = Image.open(sys.argv[1]).convert("RGB")
print(json.dumps({
    "size": list(image.size),
    "on_stroke": list(image.getpixel((5, 20))),
    "after_stroke": list(image.getpixel((35, 20))),
}))
"#,
        &[cropped_output.to_str().unwrap()],
    );
    assert!(output.status.success(), "{output:?}");
    let json = String::from_utf8(output.stdout).unwrap();

    assert!(json.contains("\"size\": [40, 40]"), "{json}");
    assert!(json.contains("\"on_stroke\": [255, 0, 0]"), "{json}");
    assert!(json.contains("\"after_stroke\": [10, 20, 30]"), "{json}");

    let _ = std::fs::remove_dir_all(&dir);
}

fn check_png_metadata(source: &Path, output: &Path, has_description: bool) {
    let readback = python(
        r#"
import sys
from PIL import Image
source = Image.open(sys.argv[1])
result = Image.open(sys.argv[2])
result.load()
exif = result.getexif()
assert result.format == "PNG"
assert result.size == (120, 80), result.size
assert result.convert("RGB").getpixel((60, 40)) == (255, 0, 0)
assert exif.get(0x8825) is None, exif
assert exif.get(0x0112) == 1, exif
assert exif.get(0x010F) == "GimageCamera", exif
assert exif.get(0x0110) == "M3a", exif
assert exif.get_ifd(0x8769).get(0x9003) == "2026:12:01 09:00:00", exif
assert result.info["icc_profile"] == source.info["icc_profile"]
assert "XML:com.adobe.xmp" not in result.info
assert "Raw profile type exif" not in result.info
assert b"THUMBNAIL_GIMAGEMARKER" not in result.info["exif"]
if sys.argv[3] == "true":
    assert result.info["Description"] == "keep this description"
"#,
        &[
            source.to_str().unwrap(),
            output.to_str().unwrap(),
            if has_description { "true" } else { "false" },
        ],
    );
    assert!(readback.status.success(), "{readback:?}");
}
