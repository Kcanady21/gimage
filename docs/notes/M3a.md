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

## r1: Kyle's click checks

Implemented 2026-12-01 from `M3a-r1-fixes.md`. All temporary hooks used for
these runs were removed before returning; `scripts/check.sh` passes with 83
unit tests, the full save-pipeline test and the two doctests.

### Z1: Fit Width and Fit Height always fit

**Cause.** `src/widgets/image/zoom.rs:42-70` (before r1) passed the
`enlarge-small-images` setting to all three fit modes. With it off, `fit.rs`'s
`clamp_zoom` capped Fit Width and Fit Height at 100 %, so on a 25×32 image they
did nothing. r1 moves the mode dispatch into `fit::zoom_for_mode`
(`src/widgets/image/fit.rs:88`): Fit Width and Fit Height always pass
`allow_enlarge = true`; only `BestFit` reads the setting; `LargeFit` stays
always-enlarged and `ExactVolatile` stays upstream.

The other fit paths needed no code change, and each was checked with the app:

- **before decode:** `DecoderUpdate::Dimensions` calls `configure_best_fit` and
  then `apply_pending_fit_alignment` (`src/widgets/image/loading.rs:97-104`).
  Fit Width requested 50 ms after the window appeared, on the 4000×3000 photo,
  settled at 0.3505 (1402 / 4000).
- **reused preloaded page / keep zoom on:** `ZoomCarry::from_parts` carries
  `FitWidth`, and `apply_zoom_carry` sets it on the reused page
  (`src/widgets/zoom_settings.rs:44`). With keep-zoom on, moving from
  `img-10.png` to `img-11.png` settled on the next page at Fit Width 1.3000.
- **window resize:** `LpImage::size_allocate` calls `configure_best_fit` while
  `is_best_fit` is true (`src/widgets/image/rendering.rs:35-39`). Maximising
  the window changed the view from 390×409 to 2530×1250 and Fit Width from
  15.6000 to 101.2000.
- **rotation:** the live runs rotate the image by 90° and re-apply both fits.

Settled lines (trace, one second after the action; image, view, zoom, mode):

```
enlarge off, 25x32:  Fit Width  image=25x32  view=390x409  zoom=15.6000  fit-mode=FitWidth
enlarge off, 25x32:  Fit Height image=25x32  view=390x409  zoom=12.7812  fit-mode=FitHeight
enlarge on,  25x32:  Fit Width  image=25x32  view=390x409  zoom=15.6000  fit-mode=FitWidth
enlarge on,  25x32:  Fit Height image=25x32  view=390x409  zoom=12.7812  fit-mode=FitHeight
25x32 rotated 90:    Fit Width  image=25x32  view=390x409  zoom=12.1875  fit-mode=FitWidth
25x32 rotated 90:    Fit Height image=25x32  view=390x409  zoom=16.3600  fit-mode=FitHeight
800x600:             Fit Width  image=800x600 view=800x600 zoom=1.0000  fit-mode=FitWidth
800x600:             Fit Height image=800x600 view=800x600 zoom=1.0000  fit-mode=FitHeight
800x600 rotated 90:  Fit Width  image=800x600 view=800x600 zoom=1.3333  fit-mode=FitWidth
800x600 rotated 90:  Fit Height image=800x600 view=800x600 zoom=0.7500  fit-mode=FitHeight
4000x3000:           Fit Width  image=4000x3000 view=1402x1052 zoom=0.3505 fit-mode=FitWidth
4000x3000:           Fit Height image=4000x3000 view=1402x1052 zoom=0.3507 fit-mode=FitHeight
4000x3000 rotated:   Fit Width  image=4000x3000 view=1402x1052 zoom=0.4673 fit-mode=FitWidth
4000x3000 rotated:   Fit Height image=4000x3000 view=1402x1052 zoom=0.2630 fit-mode=FitHeight
resize:              Fit Width  image=25x32  view=2530x1250 zoom=101.2000 fit-mode=FitWidth
early fit:           Fit Width  image=4000x3000 view=1402x1052 zoom=0.3505 fit-mode=FitWidth
keep zoom next page: Fit Width  image=300x200 view=390x409  zoom=1.3000  fit-mode=FitWidth
```

The popover switch is now "Enlarge Small Images in Best Fit" with the tooltip
"Fit Width and Fit Height always fill the view"
(`src/widgets/image_view.ui:341`), and the schema summary says the same.

### Z2: Maximum zoom for a small image

**Cause.** `max_zoom` returned `MAX_ZOOM_LEVEL` (20×) for every raster image
(`src/widgets/image/zoom.rs:184`, old) so a 25×32 image at 20× was 500×640,
still smaller than the view. r1's `fit::max_zoom`
(`src/widgets/image/fit.rs:140`) uses the larger of 20× and
`8 × matching view side / image shorter side`, where "matching" is the view
axis of the image's shorter side.

Live results:

```
25x32, view 390x409: max_zoom 124.8 (8 × 390 / 25)
300x200, view 390x409: max_zoom 20 (8 × 409 / 200 = 16.36, so upstream's 20)
custom entry 1000 on 25x32 -> zoom 124.8000
20 zoom-ins at the cap on 25x32 -> zoom 124.8000
custom entry 1000 on 300x200 -> zoom 20.0000
20 zoom-ins at the cap on 300x200 -> zoom 20.0000
```

`+`, the buttons and the custom entry all go through `zoom_to_full`, which
clamps to this `max_zoom`. SVG keeps upstream's exact formula
`min(20, RSVG_MAX_SIZE / long_side)`.

**Tiling limit.** `decoder::tiling::zoom_to_level` stores `zoom × 1_000_000`
in a `u32` (`src/decoder/tiling.rs:523`), so a zoom above 4 294.967 overflows;
`Tiling::scaled_dimensions` and `zoom_normalize` also use the same level.
`fit::max_zoom` therefore stops at `MAX_DERIVED_ZOOM = 4000`
(`src/widgets/image/fit.rs:133`). On a 4K screen the 8× rule stays below that
for images of 8 px or more (8 × 3840 / 8 = 3840); smaller images are capped at
4000 instead of overflowing. Raster rendering itself is unaffected: glycin
gives one frame texture and the snapshot scales it; only SVG creates tiles.

### Z3: Zoom out of an enlarged best fit

**Cause.** `zoom_to_full`'s snap block (`src/widgets/image/zoom.rs:321-348`,
old) always locked to best fit when the requested zoom was within a quarter of
a step of it. With enlarging on, best fit is above 100 %, so the first
zoom-out snapped back and the user could never reach 100 %. r1 makes the rule
a pure decision in `fit::resolve_zoom` (`src/widgets/image/fit.rs:170`):
zooming out while already resting at an enlarged best fit sets
`ExactVolatile` and keeps the requested zoom; coming down through best fit
from above still snaps to it.

Live (25×32 and 300×200, enlarging on), through `win.zoom-*` methods called by
a temporary hook:

```
25x32 best fit:        zoom=12.7812 fit-mode=BestFit  best-fit=true
after 5 zoom-outs:     zoom=1.6831  fit-mode=ExactVolatile best-fit=false
after 10 zoom-ins:     zoom=97.0576 fit-mode=BestFit  best-fit=false

300x200 best fit:      zoom=1.3000  fit-mode=BestFit  best-fit=true
after 5 zoom-outs:     zoom=0.1712  fit-mode=ExactVolatile best-fit=false
after 10 zoom-ins:     zoom=9.8719  fit-mode=BestFit  best-fit=false
```

The 300×200 case proves leaving best fit and going below 100 %. The 25×32 case
proves five normal steps down without a snap-back and ten up. The floor is
still upstream's `min_zoom`: 25×32 stopped at 0.5000, 300×200 at 0.0800.

A one-percent zoom-in step from best fit also leaves it now. Otherwise the
extended threshold would pull a touchpad `Ctrl`+scroll step straight back and
the image would look stuck when zooming in from best fit.

### Z4: Crop and Markup always fill

Both edit images set `FitMode::LargeFit` immediately after `duplicate_from`:
`src/widgets/edit/crop.rs:182` and `src/widgets/edit/markup.rs:81`. LargeFit
already means "always enlarge", independent of the setting.

Live, 25×32 with "Enlarge Small Images" **off**, Markup page:

```
Zoom settled: R1 Markup page, image=25x32, view=354x423, zoom=13.2188,
zoom-target=13.2188, fit-mode=LargeFit, best-fit=true
```

13.2188 is 423 / 32: the image fills the view even though the setting is off.
The Crop page is the hidden stack page in that run (`view=0x0`), so I did not
get a live line for it; it sets the same `LargeFit` and configures when it is
allocated. Crop handles and the mark layer share the same image coordinates
because the overlay now uses the image's own rounded display rectangle.

Controls on the Markup page are unchanged: plain scroll is a
`GtkScrolledWindow` pan, `Ctrl`+scroll is `zoom_to_full`, so it uses Z2's cap.

### Z5: Crop and Markup in the image right-click menu

`src/widgets/image_page.ui:14-22` adds a section directly after Open With and
Print:

```
Crop…    win.edit
Markup…  win.markup
```

The labels and action names match the primary menu, so they keep the `E` and
`M` accelerators. This was checked by reading the `.ui`; it was not clicked
(no input injection).

### Z6: The Markup page shows what will be saved

**Cause.** The pen width was `STROKE_WIDTH_SCREEN / zoom`
(`src/widgets/edit/markup.rs:153` old): on a 25×32 image at 30×, 0.17 image
pixels. The save painted that fraction into the image, while the GSK overlay
drew a crisp 5-screen-pixel vector line. The two were different pictures.

**Fix.**

1. `Stroke::render_width` is `max(width, 1)`
   (`src/markup/stroke.rs:36`); `draw_cairo` uses it
   (`src/markup/stroke.rs:81`). The stroke is created with the same minimum
   (`src/widgets/edit/markup.rs:153`), so the saved file and the screen agree.
2. `render_transformed_strokes` (`src/markup/stroke.rs:133`) draws the same
   Cairo strokes, with the same caps and joins, into a transparent surface at
   the previewed image size. The crop/mirror/rotate operations are rigid, so
   mapping the points through `Transform::forward` and drawing at the final
   size gives the same pixels as drawing first and transforming the surface.
   A unit test compares both paths: `the_preview_layer_matches_the_saved_pixels`
   (`src/markup/save.rs`) finds a largest per-channel difference of 1, from
   Cairo's premultiplied compositing rounding.
3. The overlay caches that layer and draws it at the image's own rounded
   display rectangle, with the same Nearest/Trilinear filter choice as
   `LpImage` (`src/widgets/edit/markup_overlay.rs:110-205`). It deliberately
   appends the texture at the *scaled* destination rather than scaling a
   texture node; the latter filtered the layer a second time and blurred the
   one-pixel mark.
4. The live stroke is rendered only inside its own bounding box
   (`build_live_layer`, `src/widgets/edit/markup_overlay.rs:221`) and is
   rebuilt only when the stroke changes. The committed layer is rebuilt on a
   completed stroke, undo/redo or an operation change, never on pointer motion.

**Live pixel comparison.** A temporary hook added two strokes, set the zoom,
captured the Markup page with `gtk::WidgetPaintable` + `render_texture`, and
saved the file through the real `render_marked` pipeline. The capture and the
saved file were decoded and nearest-scaled to the same display rectangle, then
cropped to the visible picture (the overlay scrollbars at the right/bottom
edge were excluded).

| image | zoom | picture area | largest channel diff | pixels differing |
|---|---|---|---|---|
| 25×32 | 30× (750×960) | 354×423 visible | **1** | 1 800 / 139 060 (1.29 %) |
| 800×600 | 1× | 764×600 visible | **1** | 83 / 439 500 (0.019 %) |

Including the scrollbar strips the largest difference was 131 and 60, entirely
on the scrollbar rows/columns. The image area's difference is a single unit of
Cairo/GSK rounding; no mark pixel is misplaced.

**Performance** (release build; Cairo layer build, the part that runs during
interaction):

| case | best | worst |
|---|---|---|
| 4000×3000 full layer, 1 stroke | 2.91 ms | 3.61 ms |
| 4000×3000 full layer, 2 strokes | 2.86 ms | 2.97 ms |
| 510×60 live-stroke box | 0.01 ms | 0.03 ms |
| 25×32 full layer, 2 strokes | 0.00 ms | 0.01 ms |

The overlay's own trace during the live run measured 0.05 ms for the 25×32
committed layer and 0.60 ms for the 800×600 one. The 4000×3000 layers are built
only when a stroke is committed or undone; pointer moves only rebuild the
live stroke inside its bounding box.

### Rename matrix and open centring

One fresh app per row on a copy of 40 images, opened on `img-10.png`, rename
at 3 s and the last settled filmstrip line at 5.7 s. `current`/`selected` are
the strip's zero-based index; `value=567.0` is
`12 + 9×78 + 36 − 366/2`, the same centring arithmetic as M1b/M2.

| change | alive | current/selected | value | cells |
|---|---|---|---|---|
| none (open centring) | yes | 9/9 | 567.0 | 40 |
| img-02 → img-02-renamed | yes | 9/9 | 567.0 | 40 |
| img-09 → img-09-renamed | yes | 9/9 | 567.0 | 40 |
| img-10 → img-10-renamed (open) | yes | 9/9 | 567.0 | 40 |
| img-11 → img-11-renamed | yes | 9/9 | 567.0 | 40 |
| img-30 → img-30-renamed | yes | 9/9 | 567.0 | 40 |
| img-20 → img-20.txt (non-image) | yes | 9/9 | 567.0 | **39** |
| img-05 → zz-99.png (sorts last) | yes | 8/8 | 489.0 | 40 |
| img-10 → img-10.txt (open, non-image) | yes | 9/9 | 567.0 | **39** |

`crashes=1` in every run is the environment's
`Gtk-CRITICAL … Unable to connect to the accessibility bus`; no Gtk-ERROR,
panic or assertion appeared.

### What I could not verify

- Pointer drawing, clicking the new right-click entries, the page switch and
  the undo/redo buttons: input injection is forbidden. The strokes and zoom in
  the Z6 run were added by a temporary hook, then removed.
- The Crop page's live fit: it is the hidden stack page when Markup is open, so
  its view was 0×0 in the run. It sets the same `LargeFit` in `crop.rs:182`.
- The GDK texture upload for a 4000×3000 committed layer was not measured
  separately; the Cairo build above is the measured part.
- The exact `8×` interpretation: I used the view axis matching the image's
  shorter side (width for a portrait image, height for a landscape one). For
  the test images this is also the view's shorter side.

## r2: fit modes draw, and "Enlarge Small Images" is gone

Implemented 2026-12-01 from `M3a-r2-fixes.md`. All temporary hooks were removed
before returning. `scripts/check.sh` passes: `cargo fmt --check`, clippy with
`-D warnings`, 82 unit tests, the save-pipeline integration test, 2 doctests,
the meson build and `cargo deny check`.

### F1: W, H and `0` animate the picture

**Cause, confirmed in the code.** `set_fit_mode` called `configure_best_fit`
(`src/widgets/image/zoom.rs`), which wrote `self.zoom` and `zoom_target`
directly, without `notify_zoom()`, `queue_draw()` or an animation. `0` was
worse: `zoom_best_fit` set `BestFit` first, that silent write put the zoom at
the best-fit level, and the following `zoom_to(best)` returned at "Already at
correct zoom level". The picture stayed where it was.

**Fix.**

- `LpImage::set_fit_mode` now only replaces the fit mode. It never writes
  `zoom` (`src/widgets/image/zoom.rs`). Its callers either animate, or are
  layout/decode, or use `configure_fit_silently`.
- `zoom_fit` (new) sets the mode, reads the new mode's level with the pure
  `zoom_level_for_mode` → `fit::zoom_for_mode`, and calls
  `imp.zoom_to_full(level, true, true, false)`. That is the same instruction as
  `zoom_to` uses: animated, best-fit snapping, normal cursor aiming.
  `zoom_best_fit`, `zoom_fit_width` and `zoom_fit_height` all go through it, so
  `0`, `W` and `H` share one path.
- `zoom_to_full` clears an old pending alignment at its start. `zoom_fit` then
  sets `pending_fit_alignment` for W/H; the zoom animation's `done` handler
  applies the start edge (top for W; top and the leading edge for H). During
  the animation the picture aims at the cursor like any other zoom. If the
  target is already on screen (no animation), the edge is applied at once.
  This is the "apply at the end of the animation" choice from the brief.
- If animations are disabled (`gtk-enable-animations=false`) or the widget is
  unmapped, `adw_animation_play` skips synchronously and `done` runs before the
  alignment is armed (`libadwaita-1.9.1:src/adw-animation.c:593`, `play()` at
  `:226-234`). `zoom_fit` checks the animation state after the instruction and
  applies the edge itself in that case, so the start position is still right.
- `apply_fit_silently` → `imp.configure_fit_silently` is the only silent level
  path left. It writes `zoom`/`zoom_target`, applies the alignment, configures
  the adjustments, requests tiles, calls `notify_zoom()` **and
  `queue_draw()`**. It is used for the preloaded neighbours
  (`apply_zoom_carry`), the page that has just been slid in (`page_changed`),
  `reset_other_pages_zoom` and the `keep-zoom` switch-off path.
- `apply_zoom_carry(Exact)` also ends with `queue_draw()` and `request_tiles()`;
  before r2 it set the exact zoom silently.
- `refresh_fit` is removed. `apply_interface_scale` no longer loops over pages:
  the filmstrip height changes the sliding view's inset, so `size_allocate`
  re-fits every best-fit page; exact zooms are unaffected.
- Upstream's re-fits are untouched: `size_allocate`, `DecoderUpdate::Dimensions`
  and `set_operations` (the rotation/edit re-fit) still call
  `configure_best_fit` exactly as before.

### Caller audit

`configure_best_fit`:

| caller | why it is safe |
|---|---|
| `src/widgets/image/rendering.rs` `size_allocate` | Layout. Upstream's path, kept. A size change is being laid out, so the new level is drawn by that allocation. |
| `src/widgets/image/loading.rs` `DecoderUpdate::Dimensions` | Decode. Upstream's path, kept; the image is revealed and drawn after its first decode. |
| `src/widgets/image/editing.rs` `set_operations` | The crop/rotate/flip re-fit. Upstream's path, kept; the same function ends with `queue_draw()`. |

`set_fit_mode`:

| caller | why it is safe |
|---|---|
| `zoom_fit` | Followed by the animated `zoom_to_full`; the picture redraws every frame. |
| `zoom_to_full` (plan) | Part of a zoom action; it animates or calls `set_zoom` (notify + draw). |
| `apply_fit_silently` | Followed by `configure_fit_silently`, which queues a draw. |
| `apply_zoom_carry(Exact)` | Followed by `queue_draw()` and `request_tiles()`. |
| `zoom_to_no_best_fit`, `zoom_to_center_no_best_fit` | Followed by the animated `zoom_to_full`. |
| `print_preview.rs`, `edit/crop.rs`, `edit/markup.rs` | Set `LargeFit` at construction, before the page has a size; `size_allocate` configures it when it is first laid out. No picture is on screen at that point. |
| `image_view.rs` `page_changed`, `reset_other_pages_zoom` | These now call `apply_fit_silently`. |

`refresh_fit`: removed. Its callers were the Enlarge switch (removed) and
`apply_interface_scale` (loop removed; `size_allocate` re-fits after the inset
change).

Direct `zoom.set` / `zoom_target.set`:

| place | why it is safe |
|---|---|
| `configure_best_fit` | Layout/decode/edit re-fit, each with a draw following it (see above). |
| `configure_fit_silently` | Offscreen or just-shown page; ends with `notify_zoom()` + `queue_draw()`. |
| `set_zoom_aiming` (every zoom, including each animation frame) | Ends with `notify_zoom()` + `queue_draw()`. |
| `apply_zoom_carry(Exact)` | Ends with `queue_draw()` + `request_tiles()`. |
| `image.rs` `constructed` | Initial 1× before any image exists. |
| `rendering.rs` scale-change branch | Upstream's scale handling; a scale change forces a redraw. |

### F2: "Enlarge Small Images" removed

- `data/io.github.kcanady21.Gimage.gschema.xml.in` — the `enlarge-small-images`
  key is gone.
- `src/widgets/image_view.ui` — the check button is gone; the popover keeps
  only "Keep Zoom Between Images" below the custom entry.
- `src/widgets/image_view.rs` — the `TemplateChild`, its `set_active`, its
  toggled handler and the `refresh_fit()` call are gone.
- `src/zoom_settings.rs` — `ENLARGE_SMALL_IMAGES` and
  `enlarge_small_images()` are gone; the module doc is now singular.
- `src/widgets/image/zoom.rs` — no reads of the setting;
  `zoom_level_best_fit_expanded` is gone.
- `src/widgets/image/fit.rs` — `zoom_for_mode` lost its `enlarge_setting`
  parameter; `best_fit_zoom` is capped at 100 %; the uncapped calculation is
  `large_fit_zoom`, used only by `LargeFit`. `expanded_best_fit_zoom` is gone.
- `fit::resolve_zoom` lost the `best_fit_expanded` argument and r1's Z3 branch
  ("leaving an enlarged best fit"). Its ExactVolatile re-entry rule now uses
  `best_fit`, which is the same value now that best fit never enlarges. r1's
  Z2 maximum-zoom cap and the small zoom-in step rule are kept.
- Best Fit is upstream's again: never above 100 %. Fit Width and Fit Height
  always fill. `LargeFit` (Crop, Markup, print preview) always fills.
- No migration for a stale `enlarge-small-images` value; the key is no longer
  in the schema, so a user's old value is ignored.

No shortcut or help page mentioned the switch. `GIMBAL-CHANGES.md` records the
removal.

### Rendered-picture proof

Each case ran in a fresh app. A temporary `src/r2_probe.rs` (removed before
returning) waited for decode and a 1400×1140 window, which gave a 1400×1000
`LpImage` view. It then activated the real actions on the `LpImageWindow`:
`win.zoom-fit-width`, `win.zoom-fit-height`, `win.zoom-best-fit`,
`win.zoom-in-cursor` and `win.next` — the same action names the keybindings
use. Captures were about 1 s after the action (0.18 s for the mid-slide).

A capture is `gtk::WidgetPaintable` of the current `LpImage`, snapshotted at the
widget size and rendered with the window's GSK renderer
(`gsk4-0.11.5:src/auto/renderer.rs:104` `render_texture`) to a PNG. The test
images are solid blue with the top 10 % solid red. Pillow then measures the
bounding box of blue+red pixels and the first red row. That is the rendered
picture, not a zoom number; anti-aliased edge pixels make the measurement ±1 px.

Views were 1400×1000 except c8, which was resized to 1800×1000.

| case | action | zoom | picture bbox (x, y) | picture size | red starts at y | result |
|---|---|---|---|---|---|---|
| c1 800×600 | best fit | 1.0000 | 300,200 | 800×600 | 200 | starts 800×600 in the middle |
| c1 | W | 1.7500 | 0,0 | **1400×1000** | **0** | width 1400 = view width; top |
| c2 | W | 1.7500 | 0,0 | 1400×1000 | 0 | — |
| c2 | H | 1.6667 | 33,0 | 1333×**1000** | 0 | height 1000 = view height; top |
| c3 | W, then H | — | — | as c2 | — | — |
| c3 | then 0 | 1.0000 | 300,200 | **800×600** | 200 | back at best fit on screen |
| c4 600×2000 | best fit | 0.5000 | 550,0 | 300×1000 | 0 | fills the height, centred |
| c4 | W | 2.3333 | 0,0 | **1400×1000** | **0** | fills the width, starts at the top |
| c5 25×32 | best fit | 1.0000 | 688,484 | 25×32 | 484 | 100 %, small in the middle |
| c5 | W | 56.0000 | 0,0 | **1400×1000** | **0** | fills the width |
| c6 | best fit | 1.0000 | 300,200 | 800×600 | 200 | — |
| c6 | + + | 2.2500 | 0,0 | 1400×1000 | none (red scrolled off) | zoomed, scroll (200,175) |
| c6 | W | 1.7500 | 0,0 | 1400×1000 | 0 | fills the width |
| c6 | 0 | 1.0000 | 300,200 | 800×600 | 200 | back at best fit on screen |
| c7 off | W | 1.7500 | 0,0 | 1400×1000 | 0 | — |
| c7 off | next | 1.0000 | 500,50 | 400×900 | 50 | next image best fit, no stale W frame |
| c7 on | W | 1.7500 | 0,0 | 1400×1000 | 0 | — |
| c7 on | next | 3.5000 | 0,0 | **1400×1000** | **0** | fit width on screen, no stale frame |
| c7 mid | next + 0.18 s | 3.5000 | 0,0 | 1400×1000 | 0 | the incoming page is already fit width mid-slide |
| c8 | W | 1.7500 | 0,0 | 1400×1000 | 0 | view 1400 |
| c8 | resize to 1800 | 2.2500 | 0,0 | **1800×1000** | 0 | re-fits to the new view width |

`800 × 1.6667 = 1333.4`, measured as 1333 px (the ±1 px edge rule). The 33 px
in c2's H row is not the alignment: at fit height that picture is 1333 px wide,
narrower than the 1400 px view, so `LpImage` centres it as upstream does. The
leading edge applies when the fitted picture overflows the other axis. The
mid-slide capture is the proof that preloaded pages set silently are redrawn
when shown: the incoming `LpImage` already renders at its carried fit width
while the page slide is still running.

Two early harness runs caught an animation mid-frame, likely because the test
window was not receiving compositor frame callbacks [inferred]; the table above
uses runs where every capture's logged `zoom` equaled its `zoom-target` and
`saved=true`. The probe called `present()` before each action to keep the
window visible.

### M1 rename matrix and open centring

One fresh app per row on a copy of 40 images, opened on `img-10.png`; rename at
3 s, last settled filmstrip line at 5.7 s. `current`/`selected` are the strip's
zero-based index; `value=567.0` is `12 + 9×78 + 36 − 366/2`, the centring
arithmetic used by M1b/M2/r1.

| change | alive | current/selected | value | cells |
|---|---|---|---|---|
| none (open centring) | yes | 9/9 | 567.0 | 40 |
| img-02 → img-02-renamed | yes | 9/9 | 567.0 | 40 |
| img-09 → img-09-renamed | yes | 9/9 | 567.0 | 40 |
| img-10 → img-10-renamed (open) | yes | 9/9 | 567.0 | 40 |
| img-11 → img-11-renamed | yes | 9/9 | 567.0 | 40 |
| img-30 → img-30-renamed | yes | 9/9 | 567.0 | 40 |
| img-20 → img-20.txt (non-image) | yes | 9/9 | 567.0 | **39** |
| img-05 → zz-99.png (sorts last) | yes | 8/8 | 489.0 | 40 |
| img-10 → img-10.txt (open, non-image) | yes | 9/9 | 567.0 | **39** |

The one crash line per run is the environment's
`Gtk-CRITICAL … Unable to access the accessibility bus`; no `Gtk-ERROR`, panic
or assertion appeared. Each app was stopped with SIGTERM.

### What I could not verify

- The Crop and Markup pages' `LargeFit` fill: they still set `LargeFit` before
  layout and `size_allocate` configures it, which is unchanged, but this round
  did not capture their edit windows live. r1's Markup line (25×32 → 13.2188)
  applies to the same path.
- Clicking the `keep-zoom` switch and the removed Enlarge switch: input
  injection is forbidden. `keep-zoom` was set through the isolated keyfile; the
  slide cases exercise its effect.
- A real photograph: the rendered-picture cases use synthetic solid images with
  a red top band so the edges can be measured.
- The `gtk-enable-animations=false` path was read from libadwaita, not run live;
  the captures all had animations playing.
- The `enlarge-small-images` key's disappearance from an installed schema: the
  live runs used the installed schema with `GSETTINGS_BACKEND=keyfile` and
  never read the key.

