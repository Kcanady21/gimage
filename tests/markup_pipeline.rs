// SPDX-License-Identifier: GPL-3.0-or-later
//! M3a: the marked save pipeline on real files, without the GUI.
//!
//! Creates a JPEG with GPS, orientation 6 and an embedded IFD1 thumbnail,
//! draws a stroke, rotates the picture, saves, and reads the result back. A
//! PNG with an ICC profile is checked in the same run.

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

path = sys.argv[1]

def entry(tag, typ, count, val):
    return struct.pack("<HHI", tag, typ, count) + (
        val if isinstance(val, bytes) else struct.pack("<I", val)
    )

marker = b"THUMBNAIL_GIMAGEMARKER"
thumb = b"\xff\xd8" + marker + b"X" * (32 - len(marker) - 4) + b"\xff\xd9"
make = b"GimageCamera\0"
date = b"2026:12:01 09:00:00\0"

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
icc = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()

Image.new("RGB", (200, 100), (30, 60, 90)).save(
    path, "JPEG", quality=95, exif=b"Exif\0\0" + tiff, icc_profile=icc
)
"#,
        &[path.to_str().unwrap()],
    );
    assert!(output.status.success(), "{output:?}");
}

fn make_png(path: &Path) {
    let output = python(
        r#"
import sys
from PIL import Image, ImageCms
icc = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
Image.new("RGB", (120, 80), (10, 20, 30)).save(sys.argv[1], "PNG", icc_profile=icc)
"#,
        &[path.to_str().unwrap()],
    );
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn marked_save_keeps_marks_and_drops_gps() {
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
    make_png(&png_source);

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

    let output = python(
        r#"
import json, sys
from PIL import Image
image = Image.open(sys.argv[1])
print(json.dumps({
    "size": list(image.size),
    "pixel": list(image.convert("RGB").getpixel((60, 40))),
    "icc_bytes": len(image.info.get("icc_profile", b"")),
}))
"#,
        &[png_output.to_str().unwrap()],
    );
    assert!(output.status.success(), "{output:?}");
    let json = String::from_utf8(output.stdout).unwrap();

    assert!(json.contains("\"size\": [120, 80]"), "{json}");
    assert!(json.contains("\"pixel\": [255, 0, 0]"), "{json}");
    assert!(!json.contains("\"icc_bytes\": 0"), "{json}");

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
