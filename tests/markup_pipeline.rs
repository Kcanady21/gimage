// SPDX-License-Identifier: GPL-3.0-or-later
//! The marked save pipeline on real files, without the GUI.
//!
//! Creates a JPEG with GPS, orientation 6 and an embedded IFD1 thumbnail,
//! draws a stroke, rotates the picture, saves, and reads the result back. A
//! PNG with an ICC profile, an opaque WebP that must become a JPEG, a WebP
//! with transparency that must become a PNG, and a real HEIC that must become
//! a JPEG are also checked.

use std::path::Path;

use gimage::markup::Stroke;
use gimage::markup::save::{render_marked, render_marked_auto};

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
# Add an extended XMP APP1 segment to the fixture. The segment must carry the
# namespace, a 32-byte GUID, the full length and the offset before its chunk;
# image-rs rejects a short one instead of ignoring it.
file = Path(path)
jpeg = file.read_bytes()
guid = b"0123456789ABCDEF0123456789ABCDEF"
chunk = b"<x:xmpmeta>GPS_LONGITUDE_FIXTURE</x:xmpmeta>"
extended = (b"http://ns.adobe.com/xmp/extension/\0" + guid
            + struct.pack(">I", len(chunk)) + struct.pack(">I", 0) + chunk)
file.write_bytes(jpeg[:2] + b"\xff\xe1" + struct.pack(">H", len(extended) + 2)
                 + extended + jpeg[2:])
"#,
        &[path.to_str().unwrap()],
    );
    assert!(output.status.success(), "{output:?}");
}

fn make_metadata_images(png: &Path, webp: &Path, alpha_webp: &Path, jpeg: &Path) {
    let output = python(
        r#"
import sys
from PIL import Image, PngImagePlugin, features
source = Image.open(sys.argv[4])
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
    alpha = Image.new("RGBA", (120, 80), (10, 20, 30, 255))
    alpha.putpixel((5, 5), (10, 20, 30, 0))
    alpha.save(sys.argv[3], "WEBP", lossless=True, exif=bytes(exif), icc_profile=icc)
"#,
        &[
            png.to_str().unwrap(),
            webp.to_str().unwrap(),
            alpha_webp.to_str().unwrap(),
            jpeg.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{output:?}");
}

/// Encode the JPEG fixture as a real HEIC with libheif, as M3b's fixture did.
/// Returns whether the file was written; a missing encoder prints a skip line.
fn make_heic(source_jpeg: &Path, heic: &Path) -> bool {
    let output = python(
        r#"
from ctypes import *
import sys
from PIL import Image
from pathlib import Path

class Error(Structure):
    _fields_ = [('code', c_int), ('subcode', c_int), ('message', c_char_p)]

try:
    lib = CDLL("libheif.so.1")
except OSError as error:
    print(f"skip: {error}")
    raise SystemExit(0)

def api(name, result, *args):
    function = getattr(lib, "heif_" + name)
    function.restype, function.argtypes = result, args
    return function

P, I, S, PP = c_void_p, c_int, c_char_p, POINTER(c_void_p)
alloc = api('context_alloc', P)
encoder_for = api('context_get_encoder_for_format', Error, P, I, PP)
create = api('image_create', Error, I, I, I, I, PP)
add_plane = api('image_add_plane', Error, P, I, I, I, I)
get_plane = api('image_get_plane', P, P, I, POINTER(I))
encode = api('context_encode_image', Error, P, P, P, P, PP)
add_exif = api('context_add_exif_metadata', Error, P, P, P, I)
set_icc = api('image_set_raw_color_profile', Error, P, S, P, c_size_t)
write = api('context_write_to_file', Error, P, S)
release_image = api('image_release', None, P)
release_handle = api('image_handle_release', None, P)
release_encoder = api('encoder_release', None, P)
free = api('context_free', None, P)

def check(error):
    if error.code:
        raise RuntimeError(error.message.decode())

try:
    with Image.open(sys.argv[1]) as fixture:
        raw = bytearray(fixture.info['exif'])
        assert raw[:8] == b'Exif\0\0II'
        raw[48] = 1
        exif = bytes(raw[6:])
        icc = fixture.info['icc_profile']

    # libheif's heif.h enums: HEVC = 1, RGB colorspace = 1,
    # interleaved RGB chroma and interleaved channel = 10.
    width, height = 120, 80
    ctx, encoder, img, handle = alloc(), P(), P(), P()
    check(encoder_for(ctx, 1, byref(encoder)))
    check(create(width, height, 1, 10, byref(img)))
    check(add_plane(img, 10, width, height, 8))
    stride = I()
    pixels = get_plane(img, 10, byref(stride))
    line = bytes([10, 20, 30]) * width
    for y in range(height):
        memmove(pixels + stride.value * y, line, len(line))
    check(set_icc(img, b'prof', icc, len(icc)))
    check(encode(ctx, img, encoder, None, byref(handle)))
    check(add_exif(ctx, handle, exif, len(exif)))
    check(write(ctx, bytes(Path(sys.argv[2]))))
    release_handle(handle)
    release_image(img)
    release_encoder(encoder)
    free(ctx)
except Exception as error:
    print(f"skip: {error}")
    raise SystemExit(0)
"#,
        &[source_jpeg.to_str().unwrap(), heic.to_str().unwrap()],
    );
    if !output.status.success() {
        eprintln!(
            "Skipping the HEIC fixture: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        false
    } else if !output.stdout.is_empty() {
        eprintln!("{}", String::from_utf8_lossy(&output.stdout).trim());
        false
    } else {
        heic.exists()
    }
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
    let alpha_webp_source = dir.join("alpha.webp");
    make_metadata_images(&png_source, &webp_source, &alpha_webp_source, &jpeg_source);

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

    // A WebP with camera, date and GPS but no transparency becomes a JPEG
    // through the same decision the edit window makes.
    if webp_source.exists() {
        let output_path = dir.join("webp-as-jpeg.jpg");
        let stroke = Stroke::new(vec![(20., 40.), (100., 40.)], 8., (1., 0., 0.));
        let marked = gtk::glib::MainContext::default()
            .block_on(render_marked_auto(
                &gio::File::for_path(&webp_source),
                None,
                &[stroke],
                &gio::Cancellable::new(),
            ))
            .unwrap();
        assert_eq!(marked.mime_type, "image/jpeg");
        std::fs::write(&output_path, &marked.data).unwrap();
        check_jpeg_metadata(&jpeg_source, &output_path);
    } else {
        eprintln!("Skipping WebP source fixture: Pillow was built without WebP.");
    }

    // The same WebP with one transparent pixel becomes a PNG.
    if alpha_webp_source.exists() {
        let output_path = dir.join("alpha-as-png.png");
        let stroke = Stroke::new(vec![(20., 40.), (100., 40.)], 8., (1., 0., 0.));
        let marked = gtk::glib::MainContext::default()
            .block_on(render_marked_auto(
                &gio::File::for_path(&alpha_webp_source),
                None,
                &[stroke],
                &gio::Cancellable::new(),
            ))
            .unwrap();
        assert_eq!(marked.mime_type, "image/png");
        std::fs::write(&output_path, &marked.data).unwrap();
        check_png_metadata(&alpha_webp_source, &output_path, false);
    }

    // M3b's real HEIC fixture, rebuilt from the JPEG's EXIF and ICC.
    let heic_source = dir.join("phone.heic");
    if make_heic(&jpeg_source, &heic_source) {
        let output_path = dir.join("heic-as-jpeg.jpg");
        let stroke = Stroke::new(vec![(20., 40.), (100., 40.)], 8., (1., 0., 0.));
        let marked = gtk::glib::MainContext::default()
            .block_on(render_marked_auto(
                &gio::File::for_path(&heic_source),
                None,
                &[stroke],
                &gio::Cancellable::new(),
            ))
            .unwrap();
        assert_eq!(marked.mime_type, "image/jpeg");
        std::fs::write(&output_path, &marked.data).unwrap();
        check_jpeg_metadata(&jpeg_source, &output_path);
        eprintln!("HEIC source: a marked save was checked as JPEG.");
    } else {
        eprintln!("Skipping the HEIC marked save: no fixture could be encoded.");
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

fn check_jpeg_metadata(expected_icc_from: &Path, output: &Path) {
    let readback = python(
        r#"
import sys
from PIL import Image
expected = Image.open(sys.argv[1])
result = Image.open(sys.argv[2])
result.load()
exif = result.getexif()
assert result.format == "JPEG"
assert result.size == (120, 80), result.size
assert exif.get(0x8825) is None, exif
assert exif.get(0x0112) == 1, exif
assert exif.get(0x010F) == "GimageCamera", exif
assert exif.get(0x0110) == "M3a", exif
assert exif.get_ifd(0x8769).get(0x9003) == "2026:12:01 09:00:00", exif
assert result.info["icc_profile"] == expected.info["icc_profile"]
rgb = result.convert("RGB").getpixel((60, 40))
assert rgb[0] > 200 and rgb[1] < 90 and rgb[2] < 90, rgb
data = open(sys.argv[2], "rb").read()
assert b"THUMBNAIL_GIMAGEMARKER" not in data
assert b"GPS_LONGITUDE_FIXTURE" not in data
"#,
        &[
            expected_icc_from.to_str().unwrap(),
            output.to_str().unwrap(),
        ],
    );
    assert!(readback.status.success(), "{readback:?}");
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
