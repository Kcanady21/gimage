# M3c — Marked HEIC/AVIF/WebP/TIFF photos save as JPEG

Kyle's decision (Option 2): a marked save keeps the camera and date for
every photo format. JPEG and PNG originals keep their format; every other
format is written as JPEG, or PNG when the image has transparency. Formats
glycin cannot encode at all keep M3b's PNG fallback.

## The decision as built

`src/markup/save.rs:marked_output_mime` is the one place the three-way
decision lives. `None` means "keep the source's own format".

| Source MIME | Marks | Output | Re-encoded? | Replace Original | Suggested name |
|---|---|---|---|---|---|
| `image/jpeg` | no | original JPEG (upstream, lossless) | no | offered | original stem |
| `image/png` | no | original PNG (upstream, lossless) | no | offered | original stem |
| anything else | no | original format (upstream, lossless) | no | offered | original stem |
| `image/jpeg` | yes | JPEG q92, carried segments | no | offered | `… (Edited).jpg` |
| `image/png` | yes | PNG | no | offered | `… (Edited).png` |
| HEIC/HEIF, AVIF, WebP, TIFF, any other | yes, every alpha pixel 255 | **JPEG q92** | yes | hidden | `… (Edited).jpg` |
| … same formats … | yes, any alpha pixel below 255 | **PNG** | yes | hidden | `… (Edited).png` |
| unknown MIME type | yes | PNG (M3b fallback) | yes | hidden | `… (Edited).png` |

- [read] The Overwrite row is hidden exactly when the marked copy changes
  format (`marked_save.rs:changes_format`), and its hint is set at runtime to
  "This format can't be saved over. Save As writes a JPEG." (or "… a PNG.").
  The hint label is reached through the row's child, so `edit_window.ui` is
  unchanged this round.
- [read] `copy_extension` and the suggested-name fallback use the chosen
  output, and `valid_copy_destination` accepts `.jpg`/`.jpeg` for the JPEG
  output or `.png` for the PNG output.
- [read] The JPEG path builds one cleaned EXIF APP1 segment from glycin's
  decoded EXIF (`metadata::write_jpeg_exif`, `metadata.rs:217`), inserted
  directly after SOI with `gufo-jpeg`'s `NewSegment`. GPS, the IFD1 thumbnail
  and XMP are gone; orientation becomes 1; ICC is kept through the encoder's
  `set_color_icc_profile`. A JPEG that does not fit in one APP1 segment, or
  whose EXIF cannot be parsed, is still written without EXIF rather than
  failing the save.
- [read] M3b's "native HEIC/AVIF/WebP/TIFF output" for marked saves and its
  `can_encode` probe are removed. The source's own encoder is no longer
  consulted for a marked save; the target is JPEG or PNG, which glycin always
  has.

## Where transparency is detected

- [read] `decode_marked_source` (`save.rs:111`) asks glycin for Cairo's
  memory format: `B8g8r8a8Premultiplied` on little-endian,
  `A8r8g8b8Premultiplied` on big-endian (`cairo_memory_format`,
  `save.rs:26-35`). The alpha byte is therefore byte 3 of each pixel on
  little-endian and byte 0 on big-endian (`ALPHA_BYTE`, `save.rs:73`).
- [read] While the frame's rows are copied out of the stride padding,
  `any_pixel_transparent` (`save.rs:79`) checks every alpha byte against 255
  (`save.rs:162`). The decision is "any pixel below fully opaque", at full
  resolution, from the decoded pixels — not from the MIME type and not from
  `FrameDetails::info_alpha_channel()`, which only says whether the source
  declared an alpha channel.
- [read] A source with no alpha channel decodes to 255 in every alpha byte and
  is treated as opaque, so it goes to JPEG. The integration test's opaque WebP
  exercises exactly that.

### One decode, not two

- [read] `MarkedFormat::Checking` is entered only for a source that is not
  JPEG/PNG. `check_marked_format` (`marked_save.rs:53`) waits for the first
  mark, decodes the source once and keeps the surface, ICC and EXIF in
  `DecodedSource` (`marked_source` on the edit window). `save_marked`
  (`marked_save.rs:197`) takes that decode and calls `render_decoded`, so the
  save never decodes the full image again. A retry after a failed save has no
  cached decode and falls back to `render_marked`, which decodes once.
- [observed] Each live run logged exactly one
  `Decoded the marked source: 100x200 image/webp, transparency=false` (or
  `200x100 image/heif`) line, 1.5 s before its save; the save logged none.

## Tests and read-back

- [observed] `scripts/check.sh` passes: 90 unit tests, the save-pipeline
  integration test, and two doctests. `cargo fmt --check`, clippy with
  `-D warnings`, `meson compile` and `cargo deny check` all pass.
- [read] New unit tests in `save.rs`:
  - `the_marked_output_format_is_a_three_way_decision` — JPEG/PNG keep their
    format, HEIC/WebP become JPEG or PNG by transparency, an unknown type is
    PNG;
  - `transparency_comes_from_any_non_opaque_alpha_pixel` — fully opaque (with
    and without a declared alpha channel are the same ARGB32 frame), one
    alpha=254 pixel, and one alpha=0 pixel.
- [observed] The integration test (`tests/markup_pipeline.rs`) now feeds
  `render_marked_auto`, the same decision the edit window makes:
  - an opaque WebP with camera, model, DateTimeOriginal, GPS, an IFD1
    thumbnail and a 588-byte ICC → **JPEG**;
  - a WebP with one transparent pixel and the same EXIF → **PNG**;
  - a real HEIC encoded with libheif from the same EXIF and ICC → **JPEG**.
  The test skips the HEIC case with a line if libheif or its encoder is
  absent. Here it ran (the log line "HEIC source: a marked save was checked
  as JPEG." is printed with `--nocapture`).
- [observed] JPEG read-back for WebP-as-JPEG and HEIC-as-JPEG: format JPEG,
  make `GimageCamera`, model `M3a`, DateTimeOriginal `2026:12:01 09:00:00`,
  orientation 1, no GPS pointer, no IFD1, no `THUMBNAIL_GIMAGEMARKER` bytes,
  ICC byte-for-byte equal to the 588-byte source profile, and the stroke
  present in red.
- [observed] PNG read-back for the transparent WebP: format PNG, the same
  EXIF rules, same ICC, stroke present, no XMP or legacy exif text.

## Live check (temporary hook, removed)

The hook was a temporary `m3c_probe.rs`, two lines in `application.rs` and a
chooser-boundary branch in `edit_window.rs`; all three are gone from the tree
(`grep` for `m3c_probe`/`M3C_PROBE` finds nothing). It opened Markup on a
fixture, added one pen stroke, and ran `edit.save-copy`. Each app ran under
its own `XDG_*` folders in `/tmp/gimage-m3c`, for 6 s, and was stopped with
SIGTERM.

Fixtures: a 200×100 JPEG with EXIF orientation 6, make `GimageCamera`, model
`M3a`, DateTime 2026:12:01 09:00:00, GPS and an IFD1 thumbnail, plus a 588-byte
sRGB ICC; a WebP made from it with the same EXIF/ICC; a HEIC made from the
same EXIF/ICC with libheif.

| Case | Displayed source | Suggestion | Replace Original | Unsupported hint | Output |
|---|---|---|---|---|---|
| WebP, opaque | 100×200 `image/webp` | `phone (Edited).jpg` | hidden | shown, "…writes a JPEG." | JPEG 100×200 |
| HEIC, opaque | 200×100 `image/heif` | `phone (Edited).jpg` | hidden | shown, "…writes a JPEG." | JPEG 200×100 |

- [observed] Both saved files read back as JPEG with orientation 1, make
  `GimageCamera`, model `M3a`, DateTimeOriginal `2026:12:01 09:00:00`, no GPS,
  no IFD1/thumbnail bytes, the same 588-byte ICC, a red stroke at (60,40) and
  the untouched background at (10,10). All processes stayed alive; no GTK
  critical, assertion or panic was logged.
- [observed] The WebP was displayed and saved upright: orientation 6 turned
  the 200×100 file into 100×200 on screen and in the JPEG.
- [observed] The HEIC was displayed 200×100, not 100×200, although its EXIF
  says orientation 6. glycin's HEIF loader sets `transformation_ignore_exif`,
  so the viewer already ignores that tag; the saved copy matches what the app
  showed (200×100, orientation 1). Real iPhone HEICs normally carry the
  rotation as a HEIF `irot` property, which libheif applies; this synthetic
  fixture had no `irot`. See "What I couldn't verify".

## M1 rename matrix (re-run each round)

Fresh app per case, 40 PNGs, `img-10.png` opened unless noted; rename at
2.5 s, read the settled `Filmstrip settled` line after two quiet seconds.
The binary was the final build from this round.

| Case | Current / selected / highlighted | Scroll | Catalog |
|---|---|---|---|
| Open and centre | 9 / 9 / [9] | 567 | 40 |
| Rename img-02, img-09, img-10 (open), img-11 or img-30 in place | 9 / 9 / [9] each | 567 | 40 |
| Rename img-20 to .txt | 9 / 9 / [9] | 567 | 39 |
| Rename img-05 to zz-99.png | 8 / 8 / [8] | 489 | 40 |
| Rename open img-10 to .txt | 9 / 9 / [9] | 567 | 39 |
| Open img-11 and rename img-10 in place, five fresh runs | 10 / 10 / [10] each | 645 | 40 |

All processes alive, zero GTK criticals, assertions or panics. The values
match M3b's run.

## API references

- [read] glycin-core-4.0.5:src/api/loader.rs:112 (`apply_transformations`),
  :555-576 (orientation falls back to EXIF only when
  `transformation_ignore_exif` is false), :964 (frame ICC profile),
  :646-663 (`metadata_exif`, `transformation_ignore_exif`).
- [read] glycin-image-rs-2.2.0:src/editor/jpeg.rs:40-42 — the JPEG encoder
  writes the ICC profile as an APP2 segment; src/editor/png.rs:43-44 does the
  same for PNG. This is why the re-encoded JPEG keeps its ICC.
- [read] gufo-jpeg-0.5.1:src/lib.rs:24 (`EXIF_IDENTIFIER_STRING`), :363-379
  (`NewSegment::new` / `write_to`) — used to insert the cleaned APP1.
- [read] gufo-exif-0.5.5:src/exif.rs:89,168-181 — deleting GPS entries and
  updating orientation, as in M3b.

## What I couldn't verify

- [unverified] A real iPhone HEIC. The synthetic HEIC's rotation lives only
  in EXIF, which glycin's HEIF loader ignores, so its display is not rotated.
  A phone file whose rotation is a HEIF `irot` property should be displayed
  and saved upright, but I had no such file. This is pre-existing viewer
  behaviour, not a marked-save change.
- [unverified] An AVIF and a TIFF marked save in the live app. The pipeline
  path is identical to WebP/HEIC (decode → JPEG or PNG), and the integration
  test covers WebP and HEIC on real files.
- [unverified] The live transparent-image branch in the app: the pipeline is
  covered by the integration test, and the M3b live run already exercised the
  PNG fallback's menu, name and destination. The PNG branch here reuses that
  code with the same row text.
- [unverified] The Nix VM encoder matrix, physical input and the custom
  colour dialog (unchanged from M3b).
- [unverified] A real file-chooser session: the live hook supplied the path at
  the chooser boundary, so the portal/GTK dialog's own extension behaviour is
  not exercised.

## Files

- `src/markup/save.rs` — the decision, the decode cache, transparency, the
  split render path, `render_marked_auto`, unit tests.
- `src/markup/metadata.rs` — `write_jpeg_exif`.
- `src/widgets/edit_window/marked_save.rs` — three-way format state, the
  decode trigger, extension, rows, destination check, save target.
- `src/widgets/edit_window.rs` — the decode cache fields and the
  format check hook in `update_save_state`, plus the generalized suggested
  name. Listed in `GIMBAL-CHANGES.md`.
- `tests/markup_pipeline.rs` — JPEG, transparent-PNG and HEIC cases.
