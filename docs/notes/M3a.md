# M3a: the Markup page, the pen, undo and saving

Implemented 2026-12-01 from `M3-markup.md`. `main` was at `b278df5` (M1 + M2)
before this round.

## What was built

- The edit window has a Crop/Markup page switch in its header bar
  (`AdwToggleGroup`, libadwaita 1.7+, through the existing `v1_8` feature).
  `E` still opens the Crop page; new `M` and the primary menu's `_Markup…`
  entry open the Markup page. There is no new image-window header button.
- The Markup page draws freehand red strokes with one width, through
  `GtkSnapshot`/`GskPath`. Left button, touch and stylus go through one
  `GtkGestureDrag`; pressure is not used. One pass of a 1–2–1 average smooths
  the points.
- Strokes are stored in oriented original image pixels, before the session's
  crop, rotate and flip. The geometry is shared with the full-resolution save.
- The Crop page shows the same strokes through a transparent
  `LpMarkupOverlay` under the crop selection, so a crop previews what it cuts.
- `Ctrl+Z` / `Ctrl+Shift+Z` and the Markup page's buttons undo and redo the one
  session history. The history holds marks only; see the rule below.
- Marks are unsaved changes, through Loupe's existing dialog.
- Saving:
  - no marks: exactly upstream's `glycin::Editor` + `Operations` path;
  - marks: full-size decode with EXIF orientation applied, Cairo drawing,
    the session's crop/rotation/flip, one encode, metadata carried and cleaned.
- Overwrite is disabled when a marked save would have to fall back to PNG,
  with a one-line explanation in the save menu.
- SVG shows an explanation on the Markup page instead of a canvas.

## Page switch and keys

- `AdwToggleGroup` has two `AdwToggle`s, names `crop` and `markup`, as the
  header bar's title widget (`src/widgets/edit_window.ui`).
- `E` is upstream `win.edit`; the new `win.markup` is on plain `M`
  (`src/widgets/image_window/actions.rs:419`). `M` was unused in the image
  window; the full list of keys there has no other `m`. `H`, `W`, `R`, `P`,
  `A`, `X` are not bound on this page yet (M3b).
- Switching to Markup first commits a crop rectangle that is still on screen,
  so both pages show the same session state. Switching away from Markup leaves
  the strokes and the operations untouched.

## Coordinate model

Three spaces:

1. **Oriented original pixels** — the picture's own pixels after its EXIF
   orientation is applied. Strokes are stored here, and a stroke's width is
   converted to this unit when it starts (`STROKE_WIDTH_SCREEN / zoom`).
2. **Previewed pixels** — after this session's `glycin::Operations` (crop,
   rotate, flip). The page's `LpImage` displays this space.
3. **Widget pixels** — the `LpImage` allocation, including zoom, scroll and
   the black bars.

`LpImage::widget_to_img_coord` (`src/widgets/image/rendering.rs:390`) maps 3 to
2 and `img_to_draw_coord` (`:400`) maps 2 to 3. The new
`src/markup/geometry.rs` maps 2 to 1 and back, operation by operation, using
the same rules as `src/editing/preview.rs:99-172`:

| operation | forward point | size |
|---|---|---|
| `Clip((x,y,w,h))` | `(px-x, py-y)` | `(w,h)` |
| `MirrorHorizontally` | `(width-px, py)` | unchanged |
| `MirrorVertically` | `(px, height-py)` | unchanged |
| `Rotate(_90)` (90° CCW) | `(py, width-py)` | `(height,width)` |
| `Rotate(_180)` | `(width-px, height-py)` | unchanged |
| `Rotate(_270)` | `(height-py, px)` | `(height,width)` |

The inverse walks the list backwards with the size before each operation.
Unit tests cover each rotation, mirrors, clips, every combination of the four
rotations/two mirrors/optional clip, and round trips of all four corners and
the centre. The save's pixel tests use the same mapping.

The overlay draws in space 2: it derives the image-pixel-to-widget scale from
`widget_to_img_coord((0,0))` and `widget_to_img_coord((1,0))`, translates by the
origin, scales, clips to the final image, and appends one `GskPath` stroke per
mark (`src/widgets/edit/markup_overlay.rs`). The width stays in oriented image
pixels, so it scales with the zoom exactly like the picture. On the Markup page
the image is the scrollable child of a `GtkScrolledWindow` (so plain scroll
pans, and `Ctrl`+scroll zooms, as in the viewer); the overlay is its sibling
and adds the image's position with `GtkWidget::compute_point`, which also
covers an RTL scrollbar.

## History rule for crop, rotate and flip

The one history holds pen strokes only. Crop, rotate and flip keep their
upstream handling: they are `glycin::Operations` on the crop page, are not
undo entries, and `Ctrl+Z` does not undo them. This is the simplest honest
rule: marks are a new document of their own, while upstream's operations are
already a complete and separate preview model. The crop page's Reset clears
operations but not marks; the marks then show in the reset orientation. A new
stroke after an undo drops the redo stack; crop/rotate/flip do not touch either
stack.

## The save pipeline

`LpEditWindow::save` (`src/widgets/edit_window.rs:611`) calls
`apply_crop()` first, then:

- **No marks.** `tracing::debug!("No marks: using upstream's glycin Editor
  path (lossless)")`, `glycin::Editor::new`, `edit()`, `apply_complete`, then
  `replace_contents_future`. This is upstream's code, moved only enough to
  wrap it in the branch.
- **Marked.** `src/markup/save.rs::render_marked`:
  1. `glycin::Loader` with `apply_transformations(true)` (default;
     `glycin-core-4.0.5:api/loader.rs:112`), `color_convert_icc_srgb(false)`
     (`:132`) so the carried profile still describes the pixels, and
     `accepted_memory_formats(B8g8r8a8Premultiplied)` (`:121`; the big-endian
     equivalent is `A8r8g8b8Premultiplied`). `next_frame()` at `:424`.
  2. The frame is copied into a Cairo `ImageSurface` (`Format::ARgb32`, stride
     the row length), and each stroke is drawn with round caps and joins. Cairo
     is used because it gives direct access to full-resolution pixels and lets
     the crop/mirror/rotate transforms be the same Cairo matrix operations as
     the preview. The screen overlay uses GSK because GTK wants a render node;
     both use the same polyline, width, round cap and round join, so they render
     the same shape.
  3. Crop/mirror/rotate are applied to the surface in list order
     (`apply_operation`, same transforms as `preview.rs`).
  4. `glycin::Creator::new(mime)` (`api/creator.rs:54`),
     `set_encoding_quality(92)` for JPEG (`:248`), `add_frame` (`:70`), the
     frame ICC profile (`:363`), `create()` (`:148`). JPEG gets RGB without
     alpha because glycin's image-rs JPEG encoder rejects `Rgba8` [observed];
     everything else gets the Cairo BGRA/ARGB memory.
  5. Metadata (`src/markup/metadata.rs`):
     - JPEG: `gufo_jpeg::Jpeg::replace_image_data` carries the original's
       metadata segments (`gufo-jpeg-0.5.1:lib.rs:327`). The result is rebuilt
       with `NewSegment::write_to` (`:373`), dropping XMP. Every EXIF APP1 is
       cleaned by `gufo_exif`: delete every GPS entry and the GPS IFD pointer
       (`gufo-exif-0.5.5:exif.rs:89`), set orientation to 1
       (`exif.rs:168`), then clear IFD1. `gufo-exif` does not follow IFD1, so
       the IFD1 entry list and the thumbnail bytes named by tags 0x0201/0x0202
       are zeroed through `Document`'s own byte access; the primary IFD's
       `next_ifd_offset` (`structure/ifd.rs:79`) is set to 0.
     - PNG: `gufo_png::Png::replace_image_data` (`gufo-png-0.5.0:src/png.rs:244`)
       keeps the original chunks, eXIf is cleaned the same way, XMP and legacy
       `Raw profile type xmp/exif` chunks are removed
       (`remove_chunk`/`insert_chunk` at `:148`/`:155`).
     - XMP is dropped in both cases. Decision 2 allows this when GPS cannot be
       removed safely; a plain XML string rewrite would not be safe.
     - A malformed EXIF block is dropped (warning in the log) rather than
       failing the save; dropping it also removes GPS and the thumbnail.
- **Save Copy / Overwrite.** The existing chooser, replace and error code is
  reused. If a marked save has to fall back, the suggested name gets `.png`
  and the chosen path is forced to `.png`. Overwrite is disabled for that
  image and the menu shows "This format can't be saved over. Save As writes a
  PNG." If the Cancel/closing dialog's Save is chosen for such an image, Save
  Copy opens instead.

## Format table

`src/markup/save::can_encode` does a 1×1 encode, not just `Creator::new`, so a
format whose encoder rejects our colour type also counts as unsupported. On
this Ubuntu desktop (glycin loaders 2.1.5) [observed]:

| MIME | encode |
|---|---|
| `image/jpeg` | yes |
| `image/png` | yes |
| `image/webp` | yes |
| `image/avif` | yes |
| `image/heif` | yes |
| `image/heic` | no |
| `image/tiff` | yes |
| `image/gif` | yes |
| `image/bmp` | yes |
| `image/x-icon` | no |
| `image/svg+xml` | no |
| `image/jxl` | no |

For a marked save in WebP/AVIF/HEIF/TIFF/GIF/BMP, the original format is
encoded and the ICC profile is set, but EXIF/XMP are not carried: the brief
defines the gufo metadata path for JPEG and PNG only, and gufo has no
metadata-carrying writer for those other formats. This is a known gap for the
review, not a hidden success.

The Gimbal VM's Nix build was not available here, so its encoder list is
[inferred] from the same glycin loaders and is not proven.

## What metadata survives, proven

`tests/markup_pipeline.rs` makes a 200×100 JPEG with EXIF Make/Model/DateTime,
GPS, orientation 6 and a real IFD1 thumbnail containing the ASCII marker
`THUMBNAIL_GIMAGEMARKER`, draws a vertical stroke, applies a 90° rotation,
saves as JPEG, and reads it with Pillow. Result [observed]:

- `size [200, 100]` — the 90° rotation and the applied orientation are both
  in the pixels;
- `gps: null` — the GPS pointer and its entries are gone;
- `orientation: 1`;
- `make "GimageCamera"`, `model "M3a"`, `date "2026:12:01 09:00:00"` kept;
- ICC profile 588 bytes kept;
- the marker is absent from the saved bytes;
- the stroke is at (100,50), `(254, 2, 0)` after JPEG compression, with the
  background still `(30, 59, 89)`.

The same test saves a 120×80 PNG with an ICC profile, and reads
`(255,0,0)` at the stroke and 588 ICC bytes. `src/markup/metadata.rs` also has a
metadata-only test on the same synthetic JPEG, including the thumbnail-marker
check.

### What Loupe/glycin keeps for PNG today

A no-marks rotate of a PNG with ICC + EXIF through upstream's glycin Editor
kept both the `iCCP` and `eXIf` chunks (and wrote no XMP). The marked PNG path
therefore keeps ICC and eXIf, cleans eXIf (GPS/orientation/thumbnail) and drops
XMP. [observed + read]

## Live proof

The live runs used a temporary env-var hook (removed before returning) that
added a fixed stroke in image coordinates, applied fixed operations, and called
the same `save` function. No pointer or keyboard injection was used. All four
XDG folders were under `/tmp/gimage-m3a-live`.

### JPEG with GPS, marks, no operations

```
Marks: drawing 1 stroke(s) onto the full-size image, then applying operations and encoding once
Marked save: 1 stroke(s), 60x80 -> 60x80, encoding as image/jpeg
M3A LIVE: save result true
```

Read back (`out1.jpg`, source was 80×60 raw with orientation 6):
`size=(60,80)`, EXIF Make `GimageCamera`, Model `M3a`, DateTime
`2026:12:01 09:00:00`, orientation 1, no GPS pointer, ICC 588 bytes, no
thumbnail marker. Pixels: `(10,10)=(255,36,41)`, `(30,40)=(246,44,42)`,
`(50,70)=(254,48,34)`, background `(5,5)=(19,40,59)`.

### PNG, marks

```
Marked save: 1 stroke(s), 120x80 -> 120x80, encoding as image/png
M3A LIVE: save result true
```

Read back (`shot-out.png`): `120×80 RGBA`, `(60,40)=(255,40,40)` on the stroke,
`(0,0)=(10,20,30)` background.

### Rotate + crop, marks

Operations were `Clip(0,0,40,60)` then `Rotate(_90)` on the oriented 60×80
source; the stroke was `(10,10)-(30,50)`, width 4.

```
Marked save: 1 stroke(s), 60x80 -> 60x40, encoding as image/jpeg
M3A LIVE: save result true
```

Read back (`case3b.jpg`): `60×40`. Red pixels per column:
`x=10 → y=28..31`, `x=30 → y=18..21`, `x=50 → y=8..11`; that is the expected
`(10,30)-(50,10)` line. Outside the crop and the line the pixels are
background.

### No marks

```
No marks: using upstream's glycin Editor path (lossless)
Computing edited image.
M3A LIVE: save result true
```

Read back (`case4b.jpg`): `80×60` after a 90° rotation of the 60×80 oriented
source. This run deliberately kept the original GPS pointer (107) and still
has ICC 588 bytes: it is upstream's path, exactly as required.

### Filmstrip centring on open

Fresh app on `image-00010.ppm` of 60 test images:

```
Filmstrip settled: scale=1.00, headerbar=46, strip-height=96, cell=72,
current=Some(10), selected=10, value=645.0, page-size=366.0,
bound=Some(0)..=Some(59) (60 cells), window=390x551,
monitor=Some((2560, 1440))
```

`645.0 = 12 + 10×78 + 36 − 366/2`, the same centring arithmetic as M1b's
`value=645.0` run. Current and selected are the opened image.

### M1 rename matrix

One app, opened on image 10; renames one second apart, then a two-second wait:

- img-02 → img-02-renamed (before): `current=Some(10), selected=10,
  value=645.0`, 60 cells;
- img-25 → img-25-renamed (after): same, 60 cells;
- img-10 → img-10-renamed (the open image): same, 60 cells;
- img-30 → notes.txt (non-image): no filmstrip line (upstream's known gap),
  59 cells in the next settle; the process stayed up.

A second run did a copy (img-30 → img-30copy), a delete (img-35),
img-05 → zz-99.ppm (sorts to the end) and img-20 → image-00020.txt
(non-image). The sort-to-the-end case settled at
`current=Some(9), selected=9, value=567.0`, which is
`12 + 9×78 + 36 − 366/2`; the final settle had 59 cells. `crashes=0`
(count of `Gtk-ERROR`/`CRITICAL`/`panic`/`assertion`) in both runs, and the
apps were stopped with SIGTERM.

## Tests

`cargo test` (74 unit tests + the integration test + 2 doctests) passes. New
pure tests:

- `src/markup/geometry.rs` — every rotation/mirror/clip combination and round
  trips;
- `src/markup/history.rs` — undo/redo and redo-stack invalidation;
- `src/markup/stroke.rs` — smoothing, a stroke's expected pixels, a dot;
- `src/markup/save.rs` — a stroke rotates with 90°, a crop cuts it, geometry and
  pixels agree;
- `src/markup/metadata.rs` — GPS/orientation/thumbnail removal on a synthetic
  camera JPEG;
- `tests/markup_pipeline.rs` — the whole `render_marked` pipeline on JPEG
  (rotation + GPS + thumbnail + ICC), PNG (stroke + ICC) and PNG (a crop that
  cuts the stroke), reading the files back with Pillow.

## What I could not verify

- Pointer drawing, the page toggle, the undo/redo buttons, the Cancel dialog,
  the Overwrite menu and the Save Copy chooser: input injection is forbidden.
  The live runs exercised the same save function through the temporary hook,
  not the UI gestures.
- The SVG explanation page and the fallback-to-PNG menu were not seen live; the
  fallback needs a decodable image whose format has no glycin encoder, and the
  only one at hand was SVG, where markup is disabled.
- The Nix build's encoder list.
- The exact screen appearance of the overlay. The pixel tests prove the same
  geometry at full resolution; the screen uses the same mapping but was not
  photographed.
- A live phone photo (click check 7) and a live PNG Overwrite (click check 8);
  synthetic files with the same EXIF shape were used for the pipeline proof.

## API citations

- `glycin-core-4.0.5:src/api/creator.rs:54` `Creator::new`;
  `:70` `add_frame`; `:148` `create`; `:248` `set_encoding_quality`;
  `:363` `NewFrame::set_color_icc_profile`.
- `glycin-core-4.0.5:src/api/loader.rs:112` `apply_transformations`;
  `:121` `accepted_memory_formats`; `:132` `color_convert_icc_srgb`;
  `:424` `next_frame`.
- `gufo-jpeg-0.5.1:src/lib.rs:193` `exif_data`;
  `:306` `replace_segment`; `:327` `replace_image_data`; `:373`
  `NewSegment::write_to`.
- `gufo-exif-0.5.5:src/exif.rs:89` `delete`; `:168` `update_entry`;
  `src/exif/high_level.rs:9` `serialize`;
  `src/structure/ifd.rs:79` `next_ifd_offset`.
- `gufo-png-0.5.0:src/png.rs:148` `remove_chunk`; `:155` `insert_chunk`;
  `:244` `replace_image_data`.
- `gtk4-0.11.5:src/auto/snapshot.rs:289` `append_stroke`;
  `gsk4-0.11.5:src/auto/stroke.rs` line cap/join; the overlay's clip and scale
  are the same GSK calls used by `src/widgets/image/rendering.rs`.
- `libadwaita-0.9.2:src/auto/toggle_group.rs:143` `set_active_name`.

## Anything outside my files

- `src/file_model.rs`'s non-image rename gap is still upstream's (M1b's finding).
  I did not touch it.
- The `data/io.github.kcanady21.Gimage.gschema.xml.in` has no markup settings
  yet; M3b's `markup-tool`, `markup-color` and `markup-width` belong there.
- `M3b` should add the tools to the Markup page's bottom toolbar; the toolbar
  already exists and holds Undo/Redo only.
