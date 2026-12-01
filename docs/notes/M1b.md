# M1b: the filmstrip

Implemented 2026-11-30. Part of `M1-fork-and-filmstrip.md`; M1a is in
`docs/notes/M1a.md` and in commit `b34331c`.

## What was built

- `src/widgets/filmstrip.rs` — `LpFilmstrip`: a horizontal, virtualised
  `GtkListView` in a `GtkScrolledWindow`, inside a `GtkRevealer`. It owns the
  selection highlight, centring animation, wheel mapping, GSettings binding,
  and the `open-file` signal.
- `src/widgets/filmstrip_model.rs` — `FilmstripModel`, a `gio::ListModel`
  adapter over `LpFileModel`, plus `FilmstripItem` (file, thumbnail, state).
  Insert, remove and rename events become `items-changed`.
- `src/widgets/filmstrip_thumbnails.rs` — the freedesktop cache reader/writer
  and the glycin decode path.
- `data/resources/icons/scalable/actions/gimage-filmstrip-symbolic.svg` — the
  header-bar icon.
- `scripts/make-test-images.sh` — the 2,000-image test folder.
- Wiring in `image_view`, `image_window`, its actions and controls; all
  upstream changes are listed in `GIMBAL-CHANGES.md`.

## Upstream files changed

- `src/widgets/image_view.rs` / `image_view.ui` — filmstrip template child,
  `open-file` wiring, current-page sync, model hand-off, sliding-view inset,
  overlay placement, and the adapter rebuild after `load_directory`.
- `src/widgets/image_window.rs` / `image_window.ui` — header-bar toggle
  button, primary-menu entry, fullscreen overlay offset from
  `AdwToolbarView:top-bar-height`.
- `src/widgets/image_window/actions.rs` — `win.toggle-filmstrip` on F9;
  `win.toggle-properties` keeps only Alt+Return.
- `src/widgets/image_window/controls.rs` — strip fades with the controls and
  counts as hovered while the pointer is over it.
- `src/widgets.rs` — module registration and `LpFilmstrip` export.
- `src/lib.rs` — widget-structure documentation.
- `data/io.github.kcanady21.Gimage.gschema.xml.in` — `show-filmstrip`.

## Placement

The strip is an overlay child of the `GtkOverlay` (`bin_child`) in
`LpImageView`, at the top. That is the right widget: the properties split view
and the toolbar are above it in `image_window.ui`, so the strip spans the image
area only, and fullscreen mode is driven by the same overlay that already
contains Loupe's controls.

- Windowed: while `shown`, the sliding view gets `margin-top: 96` (the strip's
  height), so the image's best fit is computed for the area below the strip.
  The strip itself is an overlay child with `halign=fill`, `valign=start`; it
  never covers the image.
- Fullscreen with the content extended to the top edge (i.e. properties
  closed): the strip overlays the image with `margin-top` equal to
  `AdwToolbarView:top-bar-height`, so it sits below the revealed header bar.
  Its opacity is driven by `set_control_opacity`, the same function that fades
  the header bar and the other controls, and `can_hide_controls` treats a
  hovered strip as a reason to keep them visible.
- Fullscreen with properties open: the content is not extended, so the strip
  takes its own row below the raised header bar.

`GtkRevealer` controls show/hide instead of the widget's `visible` property.
In this GTK (4.22.4), `set_visible(true)` on this composite widget emitted
`notify::visible` but `is_visible()` stayed false, and the `show` vfunc's
parent call did not set the flag; the revealer avoids that path and collapses
to zero height without a transition.

A thumbnail click calls `LpImageView::navigate_to_file`, the path Loupe uses
for jumps and drag-and-drop, not `scroll_sliding_view` (arrow keys). It creates
or reuses the sliding-view page, animates to it, and keeps the preloading and
`preserve_content` state the same; the arrow-key path assumes the page is
already within `BUFFER` pages, which an arbitrary thumbnail is not.

`GtkScrolledWindow` uses `hscrollbar-policy=EXTERNAL`, not `NEVER`: with
`NEVER` the scrolled window gives the list its full natural width (about
78 px per item), so the list realises every row and the strip stops being
virtualised. `EXTERNAL` keeps scrolling and hides the scrollbar.

## Thumbnails

- Cache: `$XDG_CACHE_HOME/thumbnails/large/<md5 of URI>.png`, 256 px edge.
  Reading prefers `large`, then `normal`. Files are written to a temporary
  name and renamed, directories are mode 0700, and both `Thumb::URI` and
  `Thumb::MTime` are written.
- `Thumb::MTime` is checked against the source file's mtime and
  `Thumb::URI` against the file's URI; a mismatch is a cache miss and the
  thumbnail is regenerated. Unit tests cover both.
- Failures are written to
  `$XDG_CACHE_HOME/thumbnails/fail/gimage-<version>/<md5>.png` as a 1×1 PNG
  with the same keys; a matching failure marker suppresses retries until the
  file's mtime changes.
- Decoding uses glycin with `apply_transformations`, the `R8g8b8a8`/`R8g8b8`
  memory formats, and `FrameRequest::scale(256, 256)`. The request is a hint:
  `glycin-image-rs` 2.2.0 (`specific_frame`) ignores `scale`, so raster
  formats are decoded at full size and downscaled here; SVG and future loaders
  can honour it. Decoding happens in glycin's sandboxed loader process.
- Scheduling follows the horizontal adjustment, not the cell bind callback:
  the visible index range plus `PREFETCH_RADIUS = 3` on each side is requested
  (four decodes at once); requests outside that range are cancelled, as are
  ones whose cells scroll away. A 64-entry LRU drops textures (not the disk
  cache) of unbound cells.
- Starting with no cache, a 2,000-image folder requests only 9 thumbnails
  (the visible strip), not 2,000. GTK's list realises a tile of ~205 cells,
  not all 2,000.
- Wheel and touchpad gestures are mapped onto the horizontal adjustment;
  `EXTERNAL` scrolling (above) is what keeps the realised tile bounded.

### GIO and the cache

GIO does expose the thumbnail attributes when a thumbnail exists:
`gio info -a 'thumbnail::*' <file>` shows `thumbnail::path-large` and
`thumbnail::is-valid-large: TRUE`. The code nevertheless reads and validates
the freedesktop cache directly, because it gives the same answers here: the
URI's MD5 names the file and `Thumb::URI`/`Thumb::MTime` are checked.
Gimbal Files only reads the cache through those GIO attributes; the
thumbnails already in the cache were made by GNOME's thumbnailer and COSMIC
Files. Gimage's own thumbnails are accepted by GIO
(`thumbnail::is-valid-large: TRUE`), so Gimbal Files will show them.

## The model adapter

`LpFileModel::load_directory` replaces the whole `IndexMap` and sorts it
without emitting `changed` events. `LpImageView::load_file` therefore rebuilds
the filmstrip adapter after the directory load. Monitor events after that
(`New`, `Removed`, `Moved`) are applied incrementally; a rename is a removal
plus an insertion at the new sorted position.

## Tests and checks

- `scripts/check.sh` passes: fmt, clippy, 16 unit tests, meson compile and
  `cargo deny check`.
- New unit tests: model insert/remove/rename/current index; URI MD5 vectors;
  cache and failure paths; mtime matching; PNG write/read with both text keys,
  stale mtime and wrong URI; fit-within maths; the visible-range calculation
  (viewport plus prefetch, clamped to the catalog).
- Manual runs on Ubuntu with `XDG_*` under `/tmp/gimage-*`,
  `GSETTINGS_BACKEND=memory` and a private compiled schema:
  - 2,000-image catalog load: ~295–355 ms (three runs; 64×64 PPM files).
  - 20-image folder: 9 thumbnails cached; second run rewrote none (cache hit);
    after `touch` on one source, only that thumbnail was rewritten (MTime
    invalidation).
  - No panic, no GLib critical.
- End-to-end scroll timing and frame drops were **not** measured by the coding
  agent: that needs mouse/touchpad input, which the brief forbids. Run
  `scripts/make-test-images.sh`, open `image-00000.ppm`, and scroll the strip
  end to end; the model/thumbnail side of the path is what was measured above.

## Icon candidates

Looked at in `/usr/share/icons/Adwaita/symbolic`: `view-paged-symbolic`
(stacked pages), `view-grid-symbolic` (2×2 grid), `view-continuous-symbolic`
(list lines), `insert-image-symbolic` (image with a plus),
`image-x-generic-symbolic` (one picture). None reads as a row of images, so
`gimage-filmstrip-symbolic.svg` is a custom 16 px symbolic: three rounded
tiles in a row, the middle one dimmed.

## Findings for Kyle

- **F9 conflict:** upstream Loupe binds F9 to the properties sidebar. The
  brief assigns F9 to the filmstrip, so `win.toggle-properties` now keeps only
  Alt+Return and F9 toggles the filmstrip. This is user-visible; if F9 should
  stay on properties, pick another key here and in the tooltip/menu.
- The filmstrip toggle is a `GtkToggleButton` with `action-name`, and its
  `active` state follows the strip's `show-filmstrip` property one-way. The
  action is stateless, so the menu item has no checkmark.
- Single image (opened alone, one file in the folder, or multi-file selection
  with one entry): `available` is false, the strip is detached and the
  header-bar button is hidden.

## r1 fixes (2026-11-30)

Live runs below used the scratch folder `/tmp/opencode/gimage-m1br1`, with
`XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME`
inside it and a private compiled schema. No user cache or config was touched.

### F1: renaming no longer crashes

`FilmstripModel::apply_file_event` used to change the whole `Vec` for a rename
and only then send both `items-changed` signals, so GTK saw a removal while
`n_items()` still had the old count. It now plans the changes first, then for
each change borrows the list, applies exactly that change, drops the borrow and
emits its signal. `n_items()` therefore matches every signal at the moment GTK
receives it.

The model tests now apply events one change at a time and assert the item count
against each signal: `New`, `Removed`, `Moved`, a rename to a name that sorts
before the old position, and a rename to a non-image (`Moved` with no insert).

Live on `imgsf` (41 images) with the app running, using `mv`, `cp` and `rm` in
the test folder:

```
alive after rename-before
alive after rename-after
alive after copy
alive after remove
File moved from '.../imgsf/img-20.ppm' to '.../imgsf/img-00a.ppm'
File moved from '.../imgsf/img-25.ppm' to '.../imgsf/img-99.ppm'
File added: .../imgsf/img-30a.ppm
File removed: .../imgsf/img-05.ppm
```

The log has no `Gtk-ERROR`, `CRITICAL`, panic or `Trying to measure` line.

### F2: the strip opens centred and highlighted

`LpFilmstrip` now keeps a `pending_center` position when `center()` is called
before `page-size > 1` or before `upper` reaches the item's right edge. It is
retried from the adjustment's `page-size`/`upper` notify handlers, from
`size_allocate`, from map and after `attach_model`. Applying a pending centre
does not animate; changing image afterwards still calls `center(position, true)`
and animates. Each application logs one line with the position, selected
position, adjustment value, page-size and upper.

Opening the 11th of 41 (`img-10`):

```
Filmstrip centre applied: position=10, selected=10, value=645.0, page-size=366.0, upper=3356.0, target=645.0
```

Opening `image-01000` of the 2,000-image folder (the window is 360 px here):

```
Filmstrip centre applied: position=1000, selected=1000, value=77880.0, page-size=336.0, upper=163994.0, target=77880.0
```

Opening the last image, `image-01999`:

```
Filmstrip centre applied: position=1999, selected=1999, value=155802.0, page-size=336.0, upper=163994.0, target=155802.0
```

In all three the selected position equals the current image's position.

### F3: no band when there is no strip

Two things kept the band: `LpImageView` never set the inset until `shown`
changed, and `LpFilmstrip`'s `GtkRevealer` uses `transition-type=none`, whose
size scale is 1 even while unrevealed (`gtk/gtkrevealer.c:181-184,606-630`).
The revealer had therefore always measured its 96 px child, including at
construction when `shown` was already false and `update_visibility()` returned
early.

Now `update_visibility()` always hides the revealer and the scrolled window and
removes the strip's background class when `shown` is false, and
`LpImageView::constructed()` computes the inset once. The inset is logged on
every change.

Single image (`single/only.ppm`):

```
Filmstrip visibility: shown=false, measured height min=0, natural=0
Filmstrip inset: 0, shown=false, overlay=false, available=false, show-filmstrip=true
```

The same folder with `show-filmstrip=false` in a keyfile backend:

```
Filmstrip visibility: shown=false, measured height min=0, natural=0
Filmstrip inset: 0, shown=false, overlay=false, available=true, show-filmstrip=false
```

When shown, the same lines are `measured height min=97` and
`Filmstrip inset: 96`.

### F4: cancelled thumbnails

`LpFilmstrip` now keeps active decodes in a small `RequestStore` keyed by URI
and tagged with a request id. Cancelling removes the entry immediately (and
cancels its `gio::Cancellable`); `finish(uri, id)` only accepts a result whose
id is still active. A late result from a cancelled request, or from a request
superseded by a newer one for the same file, is dropped without touching the
item. Unit tests cover the immediate removal, a late result after a new request
and two requests for the same URI. Scrolling itself still needs pointer input,
so no live scroll-back test was run.

### F5: small fixes

1. `gtk::Orientable` is gone from `LpFilmstrip`'s wrapper.
2. Thumbnail and failure-marker temp files are created with mode 0600
   (`OpenOptions::mode`), then the mode is set again before the rename. The
   round-trip test asserts `permissions & 0o777 == 0o600`.
3. The extra header button added about 38 px to the header bar's minimum. On a
   360 px window (the app fitted the small test image to 360), an
   `AdwBreakpoint` at `max-width: 400sp` sets `LpImageWindow:compact`, and the
   filmstrip button is hidden while compact; the menu entry and F9 remain. The
   measured content minimum is 350 px:
   ```
   Filmstrip button visible=false, compact=true, width=360, root width=360,
   measured minimum widths: image window=350, headerbar=350
   ```
   No `AdwToastOverlay … exceeds LpWindow width` line appears.
4. The `Trying to measure GtkListView … for width of N` warning came from
   GTK's `gtk_widget_adjust_size_allocation()` (`gtk/gtkwidget.c:3961-3987`):
   the list had `halign=fill`, `valign=center`, so that function measured it
   vertically for the allocated width; this horizontal list's minimum width is
   its whole content width. The list now fills vertically and each cell
   centres itself, so the measuring branch is skipped. `grep -c "Trying to
   measure"` over the final runs is 0.
5. `scripts/make-test-images.sh` now writes 32×32 PPMs whose base colour and
   diagonal mark depend on the index; 2,000 images take about 0.9 s.
6. The GIO text is corrected in `filmstrip_thumbnails.rs` and above. A
   thumbnail written by Gimage is accepted by GIO:
   ```
   thumbnail::path-large: /tmp/.../thumbnails/large/74538e….png
   thumbnail::is-valid-large: TRUE
   ```

### F6: the shortcuts dialog

`data/resources/shortcuts-dialog.ui` now gives Toggle Image Properties only
`<Alt>Return`, and a translatable Filmstrip entry lists `F9`. The file is
listed in `GIMBAL-CHANGES.md`.

### Not verified

- All click and key checks (thumbnail click, wheel/touchpad scrolling, the
  header button, F9, full screen fade): input injection is forbidden.
- The 2,000-image scroll smoothness and frame drops; only the open-and-centre
  logs above were measured.
- F3 was verified by the inset/measured-height logs, not a screenshot.
- A live window-width change and the full-screen overlay were not driven (both
  need a window-manager/key action); `size_allocate` re-centres on a width
  change, and the inset is 0 whenever `is_overlay()` is true.
- The window could not be set to 360 px directly; the 360 px run above is the
  size the app chose for the 32×32 test image, and its logged minimum is what
  the fix changes.

## r2 fixes (2026-12-01)

The live runs used `/tmp/gimage-r2` with `XDG_CONFIG_HOME`, `XDG_STATE_HOME`,
`XDG_DATA_HOME` and `XDG_CACHE_HOME` inside it, a private compiled schema and
`GSETTINGS_BACKEND=memory`; logs are in `/tmp/gimage-r2-logs`. The 41-image
folder is `/tmp/gimage-r2/imgs41` (800×600 JPEGs); a 42nd text file named
`broken.jpg` lives only in `/tmp/gimage-r2/imgs` for the G2 check. The 2,000
folder was made by `scripts/make-test-images.sh`.

### G1: the strip stays centred

**Cause [read]:** `GtkListView` keeps an anchor item and restores the
adjustment from it on every allocation: `gtk_list_base_update_adjustments()`
reads the anchor position and its align/side (`gtk/gtklistbase.c:2121-2173`).
Setting the adjustment directly changes its value, but if that happens before
the list has allocated the item, the value-change handler cannot find an item
at the new viewport (`gtk/gtklistbase.c:213-225`), so the anchor stays on the
old item and the next layout puts the value back. r1's log fired at the moment
the value was set, before that layout.

**Fix:** `center()` first calls `gtk::ListView::scroll_to(position,
ListScrollFlags::NONE, None)` so the list moves its own anchor. Only then does
it set (or animate to) the exact centred value. During the first allocation
`scroll_to` has no item allocation, so the centre is kept pending and retried
on an idle after layout; the retry skips `scroll_to` and sets the value now
that the item exists. Changing image keeps the animated centre when the target
is already on screen: each value change updates the anchor to the item at the
new viewport centre (`gtk/gtklistbase.c:183-261`), so it survives the next
layout. A jump to a far-off item first needs `scroll_to` to bring it into view,
so that centre is applied without animation (the image view itself still
animates through the sliding view).

Settled state, one second after map, for `img-10.jpg` of the 41:

```
Filmstrip centre applied: position=10, selected=10, value=440.0, page-size=776.0, upper=3356.0, target=440.0
Filmstrip settled: current=Some(10), selected=10, value=440.0, page-size=776.0, bound=Some(0)..=Some(40) (41 cells), window=800x742, monitor=Some((2560, 1440))
```

`value=440.0` is `12 + 10×78 + 36 − 776/2`; current and selected are 10, and
the bound range contains it.

`image-01000` of the 2,000 (window 360 wide):

```
Filmstrip centre applied: position=1000, selected=1000, value=77880.0, page-size=336.0, upper=163994.0, target=77880.0
Filmstrip settled: current=Some(1000), selected=1000, value=77880.0, page-size=336.0, bound=Some(0)..=Some(1143) (206 cells), window=360x455, monitor=Some((2560, 1440))
```

The contiguous tile is 939–1143 and contains 1000; position 0 is one cell the
list keeps bound (its focus cell), so the literal first–last are 0 and 1143.

`image-01999` (the last):

```
Filmstrip centre applied: position=1999, selected=1999, value=155802.0, page-size=336.0, upper=163994.0, target=155802.0
Filmstrip settled: current=Some(1999), selected=1999, value=155802.0, page-size=336.0, bound=Some(0)..=Some(1915) (206 cells), window=360x455, monitor=Some((2560, 1440))
```

Changing image with the animation (temporary navigation hook, removed
afterwards; 41-image folder, position 10 → 11):

```
Filmstrip centre animating: position=11, selected=11, value=440.0, page-size=776.0, upper=3356.0, target=518.0
Filmstrip settled: current=Some(11), selected=11, value=518.0, page-size=776.0, bound=Some(0)..=Some(40) (41 cells), window=800x742, monitor=Some((2560, 1440))
```

The animated value reached the new target and stayed there.

### G2: cancelled decodes write no marker

`load_thumbnail()` now classifies the result with one rule
(`classify_outcome`): if the job's `gio::Cancellable` is cancelled, the result
is `Cancelled`, whatever glycin returned; otherwise a `glycin::Error` is
cancelled when `Error::is_cancelled()` is true or when its
`failed_image_source()` is a GIO `Cancelled` error. Only `Failed` writes a
failure marker. `ThumbnailError::Cancelled` still makes `thumbnail_ready()`
leave `failed` unset.

New tests (18 total):

- `cancelled_outcome_wins_over_any_error` covers a cancelled cancellable plus
  a normal-looking error, a glycin-flagged cancellation, and a real decode
  error;
- `a_cancelled_load_writes_no_failure_marker` runs `load_thumbnail_at()` with
  a temporary cache root and a cancelled cancellable, and asserts that no
  `fail/` directory is created.

Live, after the G1 runs, with one deliberately broken `broken.jpg` (text):

```
$ find /tmp/gimage-r2/cache/thumbnails/fail -type f
/tmp/gimage-r2/cache/thumbnails/fail/gimage-51.2/23c70e5fcea07bc5262f16041697f596.png
$ printf 'file:///tmp/gimage-r2/imgs/broken.jpg' | md5sum
23c70e5fcea07bc5262f16041697f596  -
```

It is the only marker, and its hash is `broken.jpg`'s URI. The cancelled
thumbnail decodes in the G1 runs log `Thumbnail cancelled for …` and leave no
marker; no `img-09`/`img-10` marker exists.

### G3: the 400sp breakpoint keeps the narrow layout

libadwaita applies only the last matching breakpoint
(`libadwaita-1.9.1/src/adw-breakpoint-bin.c:49`; it walks them in reverse at
line 420). The `max-width: 400sp` breakpoint now sets `layout-name=narrow`,
`narrow-layout=true` and `compact=true`; upstream's two breakpoints are
unchanged. At 360 px (the 32×32 image in the 2,000 folder):

```
Layout state: layout-name=narrow, narrow-layout=false, compact=false
Layout state: layout-name=narrow, narrow-layout=false, compact=true
Layout state: layout-name=narrow, narrow-layout=true, compact=true
```

So the window ends with Loupe's narrow layout and the new compact state.

### G4: the window opens at Loupe's size plus the strip

**Cause [read]:** Loupe sizes the window on map from the window's natural
size (`src/widgets/window.rs:150-151`, `210-211`, `230`). `GtkStack` skips
hidden children when measuring (`gtk/gtkstack.c:2875`). While the image is
decoding, its page shows the spinner, so the image page is hidden and its
800×600 natural size does not count; the window falls back to the header bar's
minimum width (390). The strip's four thumbnail decodes made the image reveal
lose that race, which is why only folder windows were narrow.

**Fix:** while the filmstrip is shown, `LpImageView::measure()` also measures
the current image directly and takes the larger minimum/natural size. This
does not add the 96 px itself: the strip's top inset on the sliding view
already contributes it to the natural height. With no strip the measurement is
exactly upstream's.

Settled window sizes, one second after map (`img-12.jpg` in the 41-image
folder, then alone; monitor the app saw):

```
folder: window=800x742, monitor=Some((2560, 1440))
single: window=800x646, monitor=Some((2560, 1440))
```

800×646 is Loupe's size for the 800×600 image alone; 742 = 646 + 96 and fits
the 1,440 px monitor.

### G5: no measuring left in `image_window.rs`

The `measure()` calls and their log lines are gone from `root()` and
`update_filmstrip_button_visibility()`. The filmstrip's own settled `trace`
line carries the window size for G4. A `trace` line for
`layout-name`/`narrow-layout`/`compact` changes stays in `image_window.rs` for
G3; it only reads properties.

### Not verified

- A real window resize: input injection is forbidden and GTK 4 has no safe
  programmatic resize for a mapped toplevel. `size_allocate` calls
  `center_current(false)` when the strip's width changes; that code ran for the
  800, 360 px and single-image windows above, but no single window was resized
  while open.
- Click, key, wheel and full-screen checks; those stay with Claude and Kyle.
- The 2,000-image tile is 939–1143 for `image-01000`; the isolated bound cell
  at 0 is reported rather than hidden.

## r3 fixes (2026-12-01)

Live runs used `/tmp/gimage-r3` with `XDG_CONFIG_HOME`, `XDG_STATE_HOME`,
`XDG_DATA_HOME` and `XDG_CACHE_HOME` inside it, a private compiled schema and
`GSETTINGS_BACKEND=memory`, `RUST_LOG=gimage=trace`, and the `_build/src/gimage`
binary. The 41-image folder is `/tmp/gimage-r3/pristine41` (800×600 JPEGs,
`img-00.jpg` … `img-40.jpg`), copied fresh for every case; the 2,000-image
folder is `/tmp/gimage-r3/imgs2000` from `scripts/make-test-images.sh`. Logs are
in `/tmp/gimage-r3/logs`. Kyle's real
`~/.config/io.github.kcanady21.Gimage`,
`~/.local/share/io.github.kcanady21.Gimage` and `~/.cache/thumbnails` were not
read or written.

### H1: a rename no longer aborts GTK

**Cause [read, observed]:**
- `set_file_model` connected `FilmstripModel`'s `items-changed`
  (`src/widgets/filmstrip.rs:773`) before `attach_model` gave that model to the
  `GtkSingleSelection` (line 801). `GtkSingleSelection` connects its own
  `items-changed` handler only inside `gtk_single_selection_set_model`
  (`gtk/gtksingleselection.c:590`), so the strip's handler ran first.
- The old handler ran `sync_current_file()` → `set_current_file()` →
  `selection.set_selected()` and `center()` → `GtkListView::scroll_to()` →
  `gtk_list_item_tracker_set_position()` →
  `gtk_list_item_manager_ensure_items()` (`gtk/gtklistitemmanager.c:1951-1975`).
- At that point `gtk_list_item_manager_model_items_changed_cb`
  (`gtk/gtklistitemmanager.c:1447-1461`) had not run its remove/add steps: it is
  connected to the selection (`gtk/gtklistitemmanager.c:1814-1817`), so the tile
  tree still held `GTK_LIST_TILE_REMOVED` tiles. `ensure_items` walked one of
  them and hit the `default: g_assert_not_reached()` at
  `gtk/gtklistitemmanager.c:1436` — the exact `Gtk:ERROR` in the brief.
- r1 survived because `center()` only set the adjustment value then; r2's
  `scroll_to()` is what made the stale tile tree matter.

**Fix:**
- The model's `items-changed` now only updates `available` and schedules one
  coalesced idle (`content_change_scheduled`). The idle calls
  `update_visibility()`, then, once shown, available and attached,
  `sync_current_file()` and `refresh_visible_range()`. By then every handler of
  the change has run and GTK has applied it. A rename's removal plus insertion
  also collapse into a single update, so the strip does not centre on the
  intermediate index.
- The other paths were checked:
  - `LpImageView::model_content_changed_cb` runs from `LpFileModel::changed`
    after `FilmstripModel`'s handler has returned, so its `set_current_file` is
    outside any list or selection emission.
  - `page_changed` from `scroll_to_neighbor()` during a delete runs from that
    same later handler, not from the list.
  - `center_current()` from map and `size_allocate`, and
    `apply_pending_center()` from adjustment notifications, are not model or
    selection emissions.

**Test:** `a_source_models_change_precedes_the_selection_applying_it` in
`filmstrip.rs`. With a real `gtk::StringList` and `GtkSingleSelection`, it
connects one probe to the source model before the selection gets it and one to
the selection. After inserting at position 1: the source probe sees
`selected = 2` (not yet applied), the selection probe sees `selected = 3`, and
the selected item is still `"c"`. That is the ordering the idle waits out. It
checks GTK's ordering, not the abort: reproducing the abort needs a mapped
`GtkListView` with realised tiles, which a `cargo test` process does not show.
GTK needs a display; without one the test prints `skipping: GTK could not open
a display` and returns. It ran here (19 tests pass).

**Live proof:** a fresh app for each case, opened on `img-10.jpg`, one change,
then a 2 s wait. `alive` is checked with `kill -0`; `crashes` counts
`Gtk-ERROR`/`CRITICAL`/`panic`/`assertion` lines. Every row also had
`page-size=776.0`, `bound=Some(0)..=Some(40)` (41 cells), `window=800x742`,
`monitor=Some((2560, 1440))`.

| change (fresh app, open on img-10) | alive 2 s later | `Filmstrip settled` after the change |
|---|---|---|
| img-09 → img-09b (the image before) | yes | current=Some(10), selected=10, value=440.0 |
| img-10 → img-10-renamed (the open image) | yes | current=Some(10), selected=10, value=440.0 |
| img-11 → img-11b (the image after) | yes | current=Some(10), selected=10, value=440.0 |
| img-01 → img-01b (far before) | yes | current=Some(10), selected=10, value=440.0 |
| img-30 → img-30b (far after) | yes | current=Some(10), selected=10, value=440.0 |
| img-20 → img-20.jpg.txt (non-image) | yes | no line after the change (see below) |
| img-05 → zz-99.jpg (sorts to the end) | yes | current=Some(9), selected=9, value=362.0 |

- All seven: `crashes=0`; the strip's last state is the one in the row.
- **The non-image rename emits nothing (upstream gap):**
  `src/file_model.rs:472-499` removes the old URI from the file map *before*
  checking the new name, but only spawns the insert and the `Moved` event when
  `is_image_file(file_b)` is true. For `img-20.jpg.txt` GIO's fast content type
  is `text/plain`, so `LpFileModel` goes from 41 to 40 entries without emitting
  `changed`: neither the strip nor the image view hears about it, and the strip
  keeps the phantom row until the folder is reloaded. A separate run waited 4 s
  after the rename and logged only
  `File moved from '…/img-20.jpg' to '…/img-20.jpg.txt'`; no filmstrip line
  followed and the process stayed up. This file is outside r3's allowed set, so
  it is reported, not fixed. The strip's own removal path is covered by the
  delete in the sequence below.
- **The open image renamed:** the image view logs
  `Updating sliding_view neighbors for current path …/img-10-renamed.jpg`, and
  the strip's `current=Some(10)` is that file's position. The old URI is no
  longer in the model, so a stale current file would log `current=None`.
- **Sorting to the other end:** moving img-05 to the end shifts the open image
  to position 9; the strip follows to `selected=9`, and 362.0 is the centred
  value for 9 (`12 + 9×78 + 36 − 776/2`).
- **One app, two renames, a copy and a delete, one second apart:**
  - rename img-02 (before): alive, current=10, selected=10, value=440.0;
  - rename img-25 (after): alive, current=10, selected=10, value=440.0;
  - copy img-30 → img-30copy.jpg: alive, current=10, selected=10,
    value=440.0, 42 bound cells;
  - delete img-35.jpg: alive, current=10, selected=10, value=440.0,
    41 bound cells;
  - 2 s after the last change: still running; `crashes=0`.

`r1` was not rebuilt or re-run; the comparison with r1 in the brief is taken as
given.

### H2: the extra thumbnails at 1052–1055

**Finding [observed, inferred]:** while the 2,000-image strip jumps to
`image-01000`, the horizontal adjustment passes through `value=82000.0` with
`page-size=336.0` before it reaches `77880.0` [observed]. `82000 + 336 = 82336`;
that is consistent with an upper bound produced by a realised tile ending near
cell 1055, with the value clamped to `upper − page_size` [inferred]. GTK bounds
every value to `MAX(lower, upper − page_size)` in
`gtk_adjustment_get_bounded_upper` / `gtk_adjustment_sanitize_value`
(`gtk/gtkadjustment.c:356-371`) and restores the adjustment from the list's
anchor on every allocation (`gtk_list_base_update_adjustments`,
`gtk/gtklistbase.c:2121-2173`), which is where a transient value between the old
and the new position comes from. The visible-range arithmetic is correct for
that value:

```
first = floor((82000 - 12) / 78) - 3 = 1048
last  = ceil((82000 + 336 - 12) / 78) + 3 = 1059
```

Before the second part of the fix, the trace line recorded it: `Filmstrip
visible range: value=82000.0, page-size=336.0, items=1048..=1059`. So the
request came from a transient scroll value during the `scroll_to` step.

**The bug:** `refresh_visible_range()` asked for the new range into the queue
*first*, then cancelled active decodes one at a time, then pruned the queue.
Each `cancel_thumbnail()` calls `pump()`, so each freed slot was filled from the
front of the queue — still the stale 1048–1059 entries. The first four stale
entries already running (1048–1051) were cancelled, but `pump()` had started
1052–1055; those four are tiny PPMs and finished, writing their cache files,
before the final `queue.retain()` dropped 1056–1059. That is exactly the four
files r2 saw.

**Fix (two parts):**
1. Build the new visible set, prune the queue to it, cancel active decodes
   outside it, and only then request the new range. This stops a cancel from
   pumping a stale entry.
2. `refresh_visible_range()` returns while `pending_center` is set, so the
   pre-jump viewport is not requested at all, and
   `apply_pending_center_after()` refreshes once the centre has been applied.
   That also protects a slow decode, which could otherwise finish and write a
   file for the transient range before the cancellation arrives.

A `trace` line records the value, page size and requested range. The transient
82000 value itself is left as GTK produces it; it is harmless now that nothing
is requested for it.

**Proof:** fresh cache (`/tmp/gimage-r3/xdg/cache` emptied), open
`image-01000.ppm`, then list every `Thumb::URI` in `large/`:

```
$ ls /tmp/gimage-r3/xdg/cache/thumbnails/large | wc -l
12
  995  file:///tmp/gimage-r3/imgs2000/image-00995.ppm
  996  file:///tmp/gimage-r3/imgs2000/image-00996.ppm
  997  file:///tmp/gimage-r3/imgs2000/image-00997.ppm
  998  file:///tmp/gimage-r3/imgs2000/image-00998.ppm
  999  file:///tmp/gimage-r3/imgs2000/image-00999.ppm
 1000  file:///tmp/gimage-r3/imgs2000/image-01000.ppm
 1001  file:///tmp/gimage-r3/imgs2000/image-01001.ppm
 1002  file:///tmp/gimage-r3/imgs2000/image-01002.ppm
 1003  file:///tmp/gimage-r3/imgs2000/image-01003.ppm
 1004  file:///tmp/gimage-r3/imgs2000/image-01004.ppm
 1005  file:///tmp/gimage-r3/imgs2000/image-01005.ppm
 1006  file:///tmp/gimage-r3/imgs2000/image-01006.ppm
```

Every entry is explained by the settled position: `value=77880.0` with
`page-size=336.0` and a 78 px step puts the viewport on cells 998–1003
(`(77880−12)/78 = 998.3`, `(77880+336−12)/78 = 1002.6`), and
`visible_range()` adds `PREFETCH_RADIUS = 3` on each side:

```
first = floor((77880 - 12) / 78) - 3 = 995
last  = ceil((77880 + 336 - 12) / 78) + 3 = 1006
```

So the 12 files are the viewport's six cells 998–1003 plus three prefetched
cells on each side (995–997 and 1004–1006). There is no 1048–1059 file. The
final trace for this open is only:

```
Filmstrip visible range: value=0.0, page-size=336.0, items=0..=8
Filmstrip visible range: value=0.0, page-size=336.0, items=0..=8
Filmstrip visible range: value=77880.0, page-size=336.0, items=995..=1006
Filmstrip visible range: value=77880.0, page-size=336.0, items=995..=1006
```

The `0..=8` lines are the first layout, before the strip has been told the
current file; those decodes are cancelled when the centre applies and write
nothing (r2's cancellation rule). The transient `82000` range is no longer
requested.

### Not verified

- **The abort was not reproduced inside `cargo test`.** It needs a mapped
  `GtkListView` with realised tiles; the new unit test checks GTK's signal
  ordering only. The seven live runs are the proof that the abort is gone.
- **The ordering test needs a display.** No run here skipped it; on a machine
  without Wayland or X11, `cargo test` prints the skip line and the test passes
  without exercising GTK.
- Click, key, wheel, touchpad and fullscreen checks: input injection is
  forbidden. The strip was not scrolled by hand during or after a jump, so the
  fix for stale queued decodes is proven by the fresh-cache listing, not by a
  live fast scroll.
- The transient `82000` value is explained but not changed; it is GTK's
  clamping during the jump.
- The 41-image cases use 800×600 JPEGs and the 2,000-image case uses the
  script's 32×32 PPMs, as in r2.

## Live checks still needed (Claude, after Kyle installs)

- opens from Gimbal Files' "Open with" and Ubuntu's Loupe still works;
- arrow keys, swipes, prev/next, deletion and folder changes move the
  highlight and centre it;
- a click opens that image, and F9/header button/menu agree;
- fullscreen fade with the header bar, and the strip below it;
- 2,000-image scroll smoothness and frame drops.