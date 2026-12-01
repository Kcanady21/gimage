# M3b — Markup tools

## Tools and history

- [read] Markup offers Pen (P), Highlighter (H), Arrow (A), Rectangle (R),
  and Eraser (X). The tool shortcuts check that Markup is the active page.
  Crop's H still flips horizontally (loupe-51.2:src/widgets/edit/crop.rs:112)
  and the viewer's H still fits height (src/widgets/image_window/actions.rs).
  Crop's Ctrl+R stays in its own page. M still opens Markup and E opens Crop.
- [read] Pen and Highlighter apply the same smoothing to the drag preview
  and finished stroke. A single Cairo stroke composites the highlighter at
  40% opacity, including where its path crosses itself. Separate highlighter
  strokes can overlap. Arrow and Rectangle use the drag endpoints. Shift
  snaps the arrow to the nearest 45° and makes the rectangle a square in the
  viewed axes before the endpoint is mapped back into original image pixels.
- [read] The eraser checks the swept drag segments against the painted
  outlines and the arrow's filled triangle. Its radius is 8 logical pixels
  at the start of the drag. Touched marks disappear from the preview and
  commit together on release. Undo restores the original stacking order.
  Crop, rotate, and flip use Crop's reset and apply to every mark.
- [read] The palette has eight swatches and a GTK custom colour picker.
  Thickness presets are 3, 5, and 9 logical pixels, or 9, 15, and 27 for the
  corresponding highlighter presets. GSettings remembers the tool, RGB hex
  colour and preset across sessions. Each mark records its colour and width
  at the start. The preview and save apply the same one-image-pixel minimum.
- [read] Page setup and history live in src/widgets/edit_window/markup.rs.
  Encoder detection, fallback, and marked saving live in
  src/widgets/edit_window/marked_save.rs. The upstream edit_window.rs is
  631 lines against Loupe 51.2's 563. The no-marks path still calls
  glycin::Editor::apply_complete (loupe-51.2:src/widgets/edit_window.rs:357–375).

## Save and metadata

- [read] The marked path checks the glycin header dimensions before
  requesting the full pixel buffer. Either axis above Cairo's 32,767-pixel
  limit raises “Image Is Too Large for Markup”, with dimensions in its details.
- [read] Marked exports draw at the oriented source size, apply crop,
  rotation and flip, and encode once. PNG output writes a single cleaned
  eXIf chunk from glycin's decoded EXIF. Native PNG retains its ICC and
  compatible metadata chunks. Fallback PNG asks the encoder to write the
  decoded source ICC. GPS and thumbnail bytes are removed, and an existing
  orientation tag is set to 1. Missing orientation remains implicitly normal.
  JPEG and PNG drop XMP, including extended JPEG XMP. Unreadable EXIF is dropped.
- [read] If the source encoder is unavailable, Save Copy suggests a .png
  name and hides Replace Original. The destination confirmed by the
  chooser must end in .png. The app validates that exact path.
- [observed] On Ubuntu's glycin loaders 2.1.5, the real .heic fixture opened
  as image/heif and exported to HEIC. M3a's image/heic table row was a probe
  of the literal MIME identifier. Removing just the image/heif editor
  stanza in a scratch copy of the loader configuration exercised the real
  fallback with the same HEIC source and working decoder.

| Native output | Ubuntu support and metadata |
|---|---|
| JPEG | [observed] Integration readback. gufo carries JPEG segments, cleans EXIF and keeps ICC. |
| PNG | [observed] Integration and live readback. gufo carries cleaned EXIF for native and fallback output. |
| WebP | [read] Installed config declares Creator with neither ICC nor EXIF support. gufo-webp 0.5.0 reads EXIF. [inferred] Metadata writing would need a writer for the RIFF chunks, flags and sizes. |
| AVIF and HEIF | [read] Installed config declares Creator with ICC and no EXIF parameter. [observed] Native HEIC export. [inferred] EXIF would need a metadata-capable container writer or a loader change. |
| TIFF | [read] Installed config declares Creator. gufo-tiff 0.5.0 reads EXIF; TIFF image and metadata tags share an IFD structure. [inferred] Carrying metadata would need TIFF-aware writing. |

### API references

- [read] GTK 4.22.4 gtk/gtkgesturedrag.c:84–130 and gtk/gtkgesture.c:649–711
  define drag positions and the release event ordering.
  gtk4-0.11.4:src/auto/color_dialog.rs:95 exposes the asynchronous colour
  picker. libadwaita-0.9.2:src/auto/toggle_group.rs:51,143,195 exposes
  toggles, selection and change notification.
- [read] glycin-core-4.0.5:src/api/loader.rs:504,629–648 supplies header size
  and EXIF. src/api/creator.rs:248,270,363 covers quality, key/value metadata,
  and ICC. src/config.rs:74 defines the canonical HEIC loader MIME.
- [read] gufo-exif-0.5.5:src/exif.rs:89,168–181 supports deleting and updating
  tags. gufo-png-0.5.0:src/png.rs:148–169,244–300 supports removing and
  inserting chunks and carrying native PNG metadata.
  gufo-jpeg-0.5.1:src/lib.rs:327–377 carries JPEG segments.
  gufo-webp-0.5.0:src/lib.rs:19–56 and gufo-tiff-0.5.0:src/lib.rs:8–29
  expose the reading APIs.
- [read] GTK 4.22.4 gtk/gtklistitem.c:309–313,408–425 describes position
  notification and the current list item position.

## Live preview and reopened files

[observed] The scratch probe opened Markup with win.markup, seeded fixed
image-coordinate marks, and invoked the edit window's Save Copy action.
The hook supplied a scratch destination at the chooser boundary and
activated the actions programmatically. The preview came from GtkWidgetPaintable
and the output was reopened with Pillow. Selected settled log lines follow.

    M3b probe: erase hits={9}, undo=10, redo=9
    M3b probe settled: source=320x240, preview=360x391, zoom=1.0125, marks=9
    Marked save: 9 stroke(s), 320x240 -> 320x240, encoding as image/png
    Image saved
    M3b probe saved: true

[observed] Each interior sample matched exactly between the preview and
the reopened PNG. Both the fixture and the export had empty EXIF.

| Sample in original image pixels | RGB in preview and PNG |
|---|---|
| Red pen at 65,22 | 255, 41, 41 |
| Orange highlighter at 40,62 and its crossing at 68,80 | 119, 76, 29 at both |
| Yellow arrow shaft at 165,65 and head at 234,60 | 249, 224, 64 at both |
| Green rectangle outline at 200,89 | 38, 162, 105 |
| Rectangle interior at 200,110 | 28, 36, 48 |
| Blue at 65,160 | 53, 132, 228 |
| Purple at 65,178 | 145, 65, 172 |
| White at 65,196 | 255, 255, 255 |
| Black at 65,214 | 0, 0, 0 |
| Custom teal at 190,178 | 40, 210, 190 |
| Erased mark at 190,212 | 28, 36, 48, the original background |

[observed] A later probe chose Rectangle, Purple and the 9 px preset through
the controls. The active tool, swatch and width returned in a fresh edit
session and after restarting the app against the same scratch settings.
The keyfile contained rectangle, #9141ac and 9.0. At the 360 px editor width,
the settled toolbar render showed all five English tool labels in full.

[observed] The same HEIC decoded under both configurations. The stock
configuration logged “Can encode original format image/heif: true” and
the output was identified as image/heic. With the isolated decode-only
configuration, the settled log showed

    Can encode original format image/heif: false
    M3b probe settled: source=120x80, preview=360x391, zoom=2.7, marks=1
    M3b probe Save Copy suggestion: phone (Edited).png; fallback=true
    Marked save: 1 stroke(s), 120x80 -> 120x80, encoding as image/png
    Image saved
    M3b probe saved: true

[observed] Pillow reopened that PNG as 120×80 with make GimageCamera,
model M3a, DateTimeOriginal 2026:12:01 09:00:00, orientation 1, and the
same 588-byte ICC as the fixture. The GPS pointer and thumbnail fixture
bytes were absent. The stroke at 60,40 was (255, 0, 0).

## Filmstrip

[observed] An initial run showed a stale logged row position after a
reorder. GTK can move a bound row without rebinding it. The settled
diagnostic now waits for two quiet seconds and reads each live position
alongside its actual highlight CSS class. The original intermittent
current/selection mismatch did not recur. Its exact cause is unconfirmed.

[observed] Each case started a fresh app, opening img-10.png from 40
images unless noted. Rename at 2.5 s and sample after two quiet seconds.
All processes were alive, with zero GTK criticals, assertions or panics.
The 366 px page centres index 9 at 12 + 9 × 78 + 36 − 366/2 = 567.

| Case | Current / selected / highlighted | Scroll | Catalog |
|---|---|---|---|
| Open and centre | 9 / 9 / 9 | 567 | 40 |
| Rename img-02, img-09, img-10 (open), img-11 or img-30 in place | 9 / 9 / 9 each | 567 | 40 |
| Rename img-20 to .txt | 9 / 9 / 9 | 567 | 39 |
| Rename img-05 to zz-99.png | 8 / 8 / 8 | 489 | 40 |
| Rename open img-10 to .txt | 9 / 9 / 9 | 567 | 39 |
| Open img-11 and rename img-10 in place, five fresh runs | 10 / 10 / 10 each | 645 | 40 |

## Checks and handoff

- [observed] scripts/check.sh passed with 88 unit tests, one real-file
  integration test and two doctests. The integration test read back native
  JPEG and PNG, WebP exported as PNG, crop and rotation pixels, exact ICC,
  camera and date, orientation, and GPS, thumbnail and XMP removal.
  With Python absent, the integration binary printed its skip message.
- [observed] The live hooks were confined to scratch for the final runs.
  The repository contains the regular Save Copy path.
- [unverified] The Nix VM encoder matrix, physical input, custom colour
  dialog, and file chooser interaction. Native HEIC/AVIF/WebP/TIFF EXIF
  writing was outside M3b's scope.

### Kyle's click checks

1. Select the tools by button and shortcut. Drag an arrow and rectangle
   with Shift held.
2. Cross a single highlighter stroke. Compare the crossing's opacity with
   the rest of the stroke.
3. Drag the eraser across multiple marks, then undo once and redo once.
4. Choose a palette colour, a custom colour, and a new thickness. Draw
   before and after changing them.
5. Close and reopen Gimage and check the selected tool, colour, and width.
6. Save and reopen a copy with every tool, then compare it with the preview.
