# Gimage: changes to upstream Loupe

Gimage is a fork of [GNOME Loupe](https://gitlab.gnome.org/GNOME/loupe) at tag
`51.2`. This file lists every upstream file we change, so a rebase onto a new
Loupe release can be done line by line. New files of our own are not listed
here (except the ones that replace a renamed upstream file).

Format: `file` — what changed, and why.

## Identity (M1a)

- `meson.build` — project name `loupe` → `gimage`, and the default app id
  `org.gnome.Loupe` → `io.github.kcanady21.Gimage`. The project name drives the
  binary name, the gettext domain, the help name and the data directory; the
  app id drives the desktop, D-Bus, GSettings and icon names. Needed so Gimage
  installs next to Ubuntu's `loupe` without touching it.
- `data/org.gnome.Loupe.desktop.in.in` → `data/io.github.kcanady21.Gimage.desktop.in.in`
  — renamed; `Name=Gimage`, and the keyword list names Gimage. The filename is
  only the input to meson; the installed name comes from the app id.
- `data/org.gnome.Loupe.metainfo.xml.in.in` → `data/io.github.kcanady21.Gimage.metainfo.xml.in.in`
  — renamed; name, summary, description, developer and URLs now describe Gimage
  and the GitHub repo; the description credits Loupe. Release history kept, as
  the code is Loupe 51.2.
- `data/org.gnome.Loupe.gschema.xml.in` → `data/io.github.kcanady21.Gimage.gschema.xml.in`
  — renamed; the schema path is `/io/github/kcanady21/Gimage/` so it cannot
  collide with Loupe's. The schema id still comes from `@app-id@`.
- `data/org.gnome.Loupe.service.in` → `data/io.github.kcanady21.Gimage.service.in`
  — renamed only; `@APP_ID@` and `@BIN_NAME@` already fill in the new names.
- `data/icons/hicolor/scalable/apps/org.gnome.Loupe.svg` →
  `data/icons/hicolor/scalable/apps/io.github.kcanady21.Gimage.svg` — renamed;
  the installed icon must match `Icon=`/`application_icon`, which is the app id.
  The artwork is still Loupe's, as a placeholder.
- `data/icons/hicolor/scalable/apps/org.gnome.Loupe.Devel.svg` →
  `data/icons/hicolor/scalable/apps/io.github.kcanady21.Gimage.Devel.svg` —
  renamed for the `-Dapp_id_suffix=.Devel` build.
- `data/icons/hicolor/symbolic/apps/org.gnome.Loupe-symbolic.svg` →
  `data/icons/hicolor/symbolic/apps/io.github.kcanady21.Gimage-symbolic.svg` —
  renamed; the same placeholder rule.
- `data/icons/org.gnome.Loupe.Source.svg` →
  `data/icons/io.github.kcanady21.Gimage.Source.svg` — renamed; its
  `sodipodi:docname` says `gimbal-gimage.Source.svg`, which marks it as the
  fork's placeholder while the artwork stays Loupe's.
- `data/icons/meson.build` — the symbolic icon's installed source filename
  follows the rename.
- `data/meson.build` — the input and intermediate filenames follow the renames.
- `po/POTFILES.in` — the three renamed data files.
- `help/C/figures/org.gnome.Loupe.svg` →
  `help/C/figures/io.github.kcanady21.Gimage.svg` — renamed; `index.page`
  refers to it by name.
- `help/meson.build` — the media list follows the figure rename.
- `help/C/index.page`, `help/C/opening-images.page` and their
  `help/C/duck/*.duck` sources — "Loupe" → "Gimage" in the help text and the
  page title, so Help does not talk about another application.
- `src/config.rs` — the built-in fallback app id (used only by a bare
  `cargo run`, outside meson) is the new id's `.Devel` variant, as upstream's
  fallback is `org.gnome.Loupe.Devel`, so a test run never joins an installed
  Gimage.
- `src/lib.rs` — GResource prefix `/io/github/kcanady21/Gimage`, gettext domain
  `gimage`, and the log filter name, so resources, translations and `RUST_LOG`
  follow the new identity.
- `src/application.rs` — GResource base path and the `help:gimage` URI.
- `src/main.rs` — the entry point calls the renamed crate (`gimage::main()`).
- `src/util/gettext.rs` — the two doctest examples call `gimage::util::gettext`
  instead of `loupe::…`; the crate was renamed, so the examples are the same
  tests under the new name.
- `src/about.rs` — the About dialog shows Gimage, credits Loupe ("Based on
  Loupe by Sophie Herold and contributors"), and links to the Gimage repo.
- `Cargo.toml` — package name `loupe` → `gimage`; this names the binary and the
  Rust crate.
- `Cargo.lock` — the root package's name follows `Cargo.toml` (no dependency
  versions changed).
- `deny.toml` — the GPL exception names the new root crate, `gimage`; and two
  advisories published after 51.2 (chrono's unmaintained advisory and the
  yanked `async-executor` 1.14.0) are ignored with the reason that both are
  pinned transitive dependencies, to be revisited at the next rebase.
- `README.md` — the title, the short description and the links describe the
  fork; the technical notes and the Loupe credit stay.

## Filmstrip (M1b)

- `src/widgets/image_view.rs` and `src/widgets/image_view.ui` — the
  `LpFilmstrip` overlay child and its wiring: clicking a thumbnail navigates
  through `navigate_to_file`, the current page updates the strip's selection,
  the model is handed to the strip, and the sliding view gets a top margin
  equal to the strip's height while the strip takes its own row. The strip is
  rebuilt after `LpFileModel::load_directory`, because that method replaces the
  whole catalog without emitting per-file `changed` events. r1 computes the
  inset once at construction and follows `shown`, so no band remains when the
  strip is hidden.
- `src/widgets/image_window.rs` and `src/widgets/image_window.ui` — the
  header-bar `GtkToggleButton` (icon `gimage-filmstrip-symbolic`, tooltip
  "Filmstrip (F9)") bound to the strip's `available` and `show-filmstrip`
  properties, a "Filmstrip" item in the primary menu, and the fullscreen
  placement: the strip overlays the image below the revealed header bar only
  while the content is extended to the top edge; otherwise it takes its own
  row. The overlay offset follows `AdwToolbarView:top-bar-height`.
- `src/widgets/image_window/actions.rs` — new `win.toggle-filmstrip` action on
  F9. Upstream `win.toggle-properties` used F9 and now keeps only Alt+Return,
  so F9 is not ambiguous.
- `src/widgets/image_window/controls.rs` — the strip fades with the other
  overlay controls in fullscreen, and hovering it keeps the controls visible.
- `src/widgets.rs` — the new `filmstrip`, `filmstrip_model` and
  `filmstrip_thumbnails` modules, and the `LpFilmstrip` export.
- `src/lib.rs` — the widget-structure documentation lists `LpFilmstrip`.
- `data/io.github.kcanady21.Gimage.gschema.xml.in` — the persisted
  `show-filmstrip` key (default true).

New files (not listed above): `src/widgets/filmstrip.rs`,
`src/widgets/filmstrip_model.rs`, `src/widgets/filmstrip_thumbnails.rs`,
`data/resources/icons/scalable/actions/gimage-filmstrip-symbolic.svg`,
`scripts/make-test-images.sh`, `docs/notes/M1b.md`.

## Filmstrip fixes (M1b-r1)

- `src/widgets/image_window.rs` — the header toggle's `visible` is now set
  from `available && !compact` instead of a direct binding to `available`, so
  the narrow-window breakpoint can hide the extra button. The strip itself is
  unchanged.
- `src/widgets/window.ui` — a third `AdwBreakpoint` (`max-width: 400sp`) sets
  the new `LpImageWindow:compact` property. The filmstrip button added about
  38 px to the header bar's minimum width (390 px against Loupe's 360 px
  `width-request`); hiding it at narrow widths brings the content minimum back
  to 350 px while the menu entry and F9 remain. This is an upstream file not
  touched by M1b, hence this entry.
- `data/resources/shortcuts-dialog.ui` — Toggle Image Properties now lists
  only `<Alt>Return` (F9 belongs to the filmstrip) and a translatable Filmstrip
  entry lists `F9`. This is an upstream file not touched by M1b, hence this
  entry.

## Filmstrip fixes (M1b-r2)

- `src/widgets/filmstrip.rs` — centring now moves the list's own anchor with
  `GtkListView::scroll_to()` before setting the adjustment; setting only the
  adjustment let `gtk_list_base_update_adjustments()` put it back from the old
  anchor. A deferred centre retries once on an idle after the item is laid out.
  The animation path is unchanged in behaviour: the value change keeps the
  anchor on the centred item. Also adds a `trace` line with the settled
  position, adjustment value and bound cell range one second after map.
- `src/widgets/filmstrip_thumbnails.rs` — a decode is now cancelled whenever
  its `gio::Cancellable` is cancelled, or when glycin reports a cancellation
  (`glycin::Error::is_cancelled()` or a GIO `Cancelled` source error). Only a
  real decode failure in a live job writes a failure marker. The cache root is
  a parameter internally so tests use a temporary directory.
- `src/widgets/image_view.rs` — while the filmstrip is shown, the view's
  measurement includes the current image's natural size. `GtkStack` skips
  hidden children (`gtk/gtkstack.c:2875`), so a window measured before the
  image page replaces the spinner used to open at the header bar's minimum
  width; the strip's thumbnail decodes made that race common.
- `src/widgets/image_window.rs` — r1's diagnostic `measure()` calls and their
  log lines are removed. Layout property changes are logged at `trace` for
  narrow-window checks.
- `src/widgets/window.ui` — the `max-width: 400sp` breakpoint also sets
  `layout-name=narrow` and `narrow-layout=true`. libadwaita applies only the
  last matching breakpoint (`libadwaita-1.9.1/src/adw-breakpoint-bin.c:49`,
  reverse walk at line 420), so setting only `compact` there dropped Loupe's
  narrow layout below 400sp. The two upstream breakpoints are unchanged.

## Filmstrip fixes (M1b-r3)

No upstream file changed in this round. `src/widgets/filmstrip.rs` (our file):

- Reacts to its model's `items-changed` in two steps: `available` is updated
  at once, and the selection/scroll/thumbnail work runs on one coalesced idle
  after the emission. Setting the selection and calling `GtkListView::scroll_to`
  from the model's own emission ran GTK's list code before
  `GtkSingleSelection` and `GtkListView` had applied the change, which aborted
  in `gtk_list_item_manager_ensure_items` (`gtk/gtklistitemmanager.c:1436`) on
  every rename.
- `refresh_visible_range()` now prunes the queued thumbnails for the previous
  range *before* cancelling active decodes. Each cancel pumps the queue, so a
  stale entry could start a decode for a cell that was no longer visible; that
  is where the four extra cache files at 1052–1055 came from. It also skips
  requests while a centre is pending, so the pre-jump viewport is not decoded,
  and refreshes after the pending centre is applied. A `trace` line records the
  value, page size and requested range.
- Adds a coalesced `trace` "Filmstrip settled" line one second after a model
  change, beside the one after map, so a rename, copy or delete can be checked
  against the strip's final state.

## Zoom options (M2)

- `src/widgets/image.rs` — `FitMode` gains `FitWidth` and `FitHeight`, so a
  fit mode is still one property and `LargeFit` keeps working for print
  preview. Also holds the pending start alignment and pending exact-zoom
  centre, filled when a page is created before it has a size.
- `src/widgets/image/zoom.rs` — `zoom_level_best_fit_for_rotation` now asks
  `fit.rs` for the best-fit, fit-width or fit-height level and passes the
  `enlarge-small-images` setting (print preview's `LargeFit` stays unlimited).
  Adds immediate fit entry (`zoom_fit_width`/`zoom_fit_height`), the
  start-of-image alignment, the centred exact carry, and `zoom_best_fit` now
  selects the best-fit mode as well as the level.
- `src/widgets/image/rendering.rs` — applies a pending start alignment or
  exact-zoom centre after `size_allocate`, when the view has a real size.
- `src/widgets/image/loading.rs` — the same two pending applications after
  decoded dimensions arrive, so a carried exact zoom is centred even when the
  page was created before the image decoded.
- `src/widgets/image_view.rs` — the popover's three fit rows, their active
  checkmarks and the two settings switches; records the current zoom, applies
  it to preloaded pages, resets preloaded pages when `keep-zoom` is switched
  off, and logs the settled zoom of the current page and its neighbours.
- `src/widgets/image_view.ui` — "Best Fit", "Fit Width" and "Fit Height" rows
  (each with its key and a checkmark image) above the percentage rows, and the
  "Keep Zoom Between Images" and "Enlarge Small Images" check buttons below
  the custom entry. The popover stays hand-made.
- `src/widgets/image_window.rs` — `zoom_fit_width`/`zoom_fit_height` wrappers
  for the actions and the settled-zoom log calls for `0`, `W` and `H`.
- `src/widgets/image_window/actions.rs` — `win.zoom-fit-width` on plain `W` and
  `win.zoom-fit-height` on plain `H`. No Ctrl versions: `Ctrl+W` closes the
  window, and `H` is only used by the crop page while cropping.
- `src/widgets.rs` — exports `FitMode` for the new settings module.
- `src/lib.rs` — the new `zoom_settings` module.
- `src/file_model.rs` — **upstream bug, worth reporting**: a rename whose new
  name is not an image removed the old name from the catalog but emitted no
  event. It now emits `FileEvent::Removed(old_uri)`, so the image view and the
  filmstrip drop a renamed-away image. The "is the new name an image?" decision
  is a pure function with tests.
- `src/widgets/filmstrip.rs` — **M1 carry-over C2**: re-centres the current
  cell without animation 150 ms after a content change. The idle M1b-r3 added
  runs before `GtkListView`'s next layout, where the list restores the value
  from its own anchor; the rename of the open image used to settle one cell
  off centre.
- `data/io.github.kcanady21.Gimage.gschema.xml.in` — `keep-zoom` (`b`, false)
  and `enlarge-small-images` (`b`, false).
- `data/resources/shortcuts-dialog.ui` — Fit Width (`W`) and Fit Height (`H`)
  in the Zoom Image section.

New files (not listed above): `src/widgets/image/fit.rs`,
`src/zoom_settings.rs`, `docs/notes/M2.md`.

## Markup (M3a)

- `src/widgets/edit_window.rs` — the edit window holds both pages and one
  `MarkupState`; the header's `AdwToggleGroup` switches pages, switching to
  Markup first commits a pending crop; `Ctrl+Z`/`Ctrl+Shift+Z` and the
  `edit.undo`/`edit.redo` actions walk the markup history; the save path uses
  upstream's `glycin::Editor` when there are no marks and the new marked
  pipeline when there are; marks count as unsaved changes; Overwrite is
  disabled when a marked save would fall back to PNG. The page stack is filled
  from Rust because the pages need the same session as the crop page.
- `src/widgets/edit_window.ui` — the page switch (`AdwToggleGroup` in the
  header), a `GtkStack` with Crop and Markup pages, and the Overwrite hint row.
- `src/widgets/edit/crop.rs` and `src/widgets/edit/crop.ui` — the Crop page
  gains a `LpMarkupOverlay` between the image and the crop selection, so marks
  are previewed where the current crop and rotation will put them. The page's
  own behaviour is unchanged.
- `src/widgets/image.rs` — a `drag_pan_disabled` flag and
  `set_drag_pan_enabled()`, so the Markup page can draw with a drag instead of
  panning. Scroll panning is untouched.
- `src/widgets/image/input_handling.rs` — the image's drag-pan gesture denies
  the drag when that flag is set.
- `src/widgets/image_window/actions.rs` — `win.markup` on plain `M`.
- `src/widgets/image_window.ui` — a `_Markup…` entry in the primary menu.
- `src/widgets/window.rs` — `show_edit_markup()`, sharing the edit-window
  creation with `show_edit()`.
- `src/widgets.rs` — exports `EditPage`.
- `src/widgets/edit.rs` — the new `markup` and `markup_overlay` modules.
- `src/lib.rs` — the new `markup` module and the widget-structure line.
- `Cargo.toml` — direct dependencies on `gufo-exif`, `gufo-jpeg` and
  `gufo-png` (already in `Cargo.lock` through `gufo`/glycin) so the metadata
  path can name them.
- `Cargo.lock` — the root package's dependency list follows `Cargo.toml`.
- `data/resources/shortcuts-dialog.ui` — Markup (`M`), Undo Markup
  (`Ctrl+Z`) and Redo Markup (`Ctrl+Shift+Z`).
- `po/POTFILES.in` — the new `src/widgets/edit/markup.ui`.

New files (not listed above): `src/markup/{mod,geometry,history,metadata,save,state,stroke}.rs`,
`src/widgets/edit/markup.rs`, `src/widgets/edit/markup.ui`,
`src/widgets/edit/markup_overlay.rs`, `tests/markup_pipeline.rs`,
`docs/notes/M3a.md`.

## Markup fixes (M3a-r1)

- `src/widgets/image/zoom.rs` — Fit Width and Fit Height now always fill the
  view, ignoring "Enlarge Small Images" (that setting controls Best Fit only).
  The maximum zoom is the larger of upstream's 20× and the level at which the
  image's shorter side is 8× the matching side of the view, capped at 4000× so
  `tiling::zoom_to_level` cannot overflow its `u32`. Zooming out from an
  enlarged best fit now leaves it for an exact zoom instead of snapping back;
  zooming down through best fit from above still snaps as upstream.
- `src/widgets/image/rendering.rs` — a public `round_app_px()` wrapper, so the
  Markup overlay can place its layer on the same application pixels as the
  image's own snapshot.
- `src/widgets/image/metadata.rs` — a public `displayed_size()` wrapper for the
  same placement.
- `src/widgets/edit/crop.rs` — the Crop page's image uses `LargeFit`, so it
  always fills the view and enlarges small images whatever the setting.
- `src/widgets/image_page.ui` — a "Crop…" (`win.edit`) and "Markup…"
  (`win.markup`) section in the image right-click menu, with the primary
  menu's labels and shortcuts.
- `src/widgets/image_view.ui` — the switch is labelled "Enlarge Small Images
  in Best Fit" and has a tooltip saying Fit Width and Fit Height always fill.
- `data/io.github.kcanady21.Gimage.gschema.xml.in` — the setting's summary says
  it affects Best Fit.

`src/widgets/edit/markup.rs`, `src/widgets/edit/markup_overlay.rs` and
`src/markup/stroke.rs` are our M3a files; r1 renders the overlay from the same
Cairo strokes at image resolution, enforces a one-image-pixel minimum width,
and caches the committed and live layers. See `docs/notes/M3a.md`.

## Zoom fixes (M3a-r2)

- `src/widgets/image/zoom.rs` — a fit-mode change now animates and redraws.
  `set_fit_mode` only stores the mode; `zoom_fit` reads the new mode's level
  without writing `zoom` and sends it through `zoom_to_full`, the same path as
  `zoom_to`, so `0`, `W` and `H` animate from the picture on screen. Fit
  width/height apply their top/leading edge when the animation ends. A silent
  `configure_fit_silently` remains for preloaded or just-shown pages and ends
  with `queue_draw`. `refresh_fit` and the enlarged best-fit level are removed.
- `src/widgets/image/fit.rs` — Best Fit is capped at 100 % again; the
  `enlarge-small-images` parameter is gone from `zoom_for_mode`,
  `best_fit_zoom` and `resolve_zoom`. `large_fit_zoom` keeps `LargeFit`
  (print preview, Crop, Markup) always filling. r1's enlarged-best-fit snap
  rule is removed; the Z2 maximum zoom remains.
- `src/widgets/image_view.rs` — the Enlarge switch's template child, binding
  and handler are removed. Preloaded pages and the just-shown page use
  `apply_fit_silently`, which redraws; `apply_interface_scale` no longer calls
  the removed `refresh_fit` (the inset change re-fits through `size_allocate`).
- `src/widgets/image_view.ui` — the "Enlarge Small Images in Best Fit" check
  button is removed; the popover keeps the Keep Zoom switch.
- `data/io.github.kcanady21.Gimage.gschema.xml.in` — the
  `enlarge-small-images` key is removed.
- `src/zoom_settings.rs`, `src/widgets/edit/crop.rs`,
  `src/widgets/edit/markup.rs` — the setting's constant, getter and comments
  are removed. The edit pages keep `LargeFit`.

This supersedes the M2/r1 bullets above that mention the switch, its key or
its tooltip; they no longer exist.

## Not changed on purpose (M1a)

- `build-aux/flatpak/org.gnome.Loupe.Devel.json` — the Flatpak manifest still
  names upstream's files. There is no Flatpak build in scope; rebasing this
  manifest is a later decision.
- `CONTRIBUTING.md` and `.gitlab-ci.yml` — upstream's contribution and CI
  files. GitLab CI cannot run on the GitHub fork; replacing it is not part of
  M1a.
- `NEWS` and `news.d/` — upstream's release notes. Our changes are recorded
  here and in `docs/notes/`.

## Scroll and interface scale (M2-r1)

- `src/widgets/image/input_handling.rs` — the wheel/touchpad controller now
  routes every scroll through `scroll_route::intent`: plain scroll (wheel or
  touchpad) goes to the image's `GtkScrolledWindow`, `Shift` stays a horizontal
  pan, only `Ctrl` zooms, and `Alt` changes the interface scale. A pan whose
  requested axes are all at the image's edge returns `Stop`, so it cannot bubble
  to the sliding view. Loupe's exponential zoom step is reached only under
  `Ctrl`; its zoom maths is unchanged.
- `src/widgets/image_window.rs` — a capture-phase scroll controller on the
  window handles `Alt` + scroll over the header bar, properties panel and
  filmstrip as well as the image, and applies the saved interface scale to the
  image view and the properties sidebar's minimum width. A settings change
  re-applies it.
- `src/widgets/image_view.rs` — `apply_interface_scale()` hands the scale to the
  filmstrip, updates the sliding view's top inset for the new strip height and
  re-applies every page's active fit. Exact zooms are left alone.
- `src/widgets/image_window/actions.rs` — `win.reset-ui-scale` on `Alt+0`
  (unused before; `0` is best fit, `Ctrl+0` its other binding).
- `src/widgets/image_window.ui` — "Reset Interface Size" in the primary menu,
  hidden when the action is disabled (the scale is 100 %).
- `data/io.github.kcanady21.Gimage.gschema.xml.in` — `ui-scale` (`d`, 1.0,
  range 0.5–2.0, 5 % steps enforced in code).
- `data/resources/shortcuts-dialog.ui` — Reset Interface Size (`<Alt>0`).
- `src/application.rs` — `ui_scale::startup()` at application startup.
- `src/lib.rs` — the new `scroll_route` and `ui_scale` modules.

New files (not listed above): `src/scroll_route.rs`, `src/ui_scale.rs`.

`src/widgets/filmstrip.rs` (our file) gains `FilmstripMetrics`: the cell,
spacing, padding, cell padding and strip height scale together, feed the CSS,
`visible_range`, the centre maths and `preferred_height()`. Thumbnails are still
decoded at the cache's 256 px edge. Its post-content-change re-centre now also
calls `apply_pending_center()`, because a re-anchored centre can sit exactly at
the viewport edge and be deferred.

`src/widgets/sliding_view.rs` was read but not changed: its scroll controller
only stops horizontal propagation at the ends, and page changes come from
`AdwSwipeTracker` gestures, so a scroll cannot change the image.

## Markup tools and marked saves (M3b)

- `src/widgets/edit_window.rs` — delegates page, history, format, and marked
  save handling to new modules. The original chooser, overwrite workflow,
  and glycin Editor path stay here. Marked PNG fallback validates the
  filename confirmed by the chooser, and a failed save keeps the edit open.
- `src/widgets/edit.rs` — registers the Markup tool controls module.
- `data/io.github.kcanady21.Gimage.gschema.xml.in` — adds settings for the last
  tool, colour and width used when a Markup session opens.
- `data/resources/style.css` — imports the Markup toolbar stylesheet to fit
  more of each tool label at the minimum window width.
- `po/POTFILES.in` — includes the new controls and marked-save messages in
  translation extraction.

Gimage's own markup modules add shared shape geometry, whole-mark erasing,
and cleaned EXIF for every marked PNG. The filmstrip logs the displayed GTK
rows after two quiet seconds. See `docs/notes/M3b.md` for verification.

## Marked photo formats (M3c)

- `src/widgets/edit_window.rs` — marks now have a three-way output format
  (keep JPEG/PNG, JPEG, or PNG). The window keeps the decoded source that
  decided a non-JPEG/PNG format, so the save reuses it instead of decoding a
  large photo twice; `update_save_state` triggers that decode when the first
  mark appears. The suggested copy name's existing-file fallback uses the
  chosen output extension instead of the PNG-only one.

Gimage's own markup modules make the rest of the change: `src/markup/save.rs`
decides JPEG or PNG from the decoded alpha channel and exposes the decode to
the window, and `src/markup/metadata.rs` inserts the cleaned EXIF as a JPEG
APP1 segment. `src/widgets/edit_window.ui` did not change: the Overwrite hint
is set through the row's child label. See `docs/notes/M3c.md`.

## Gimbal OS release and packaging (M4a)

- `meson.build` — project version `51.2` → `0.1.0`. Gimage has its own release
  line; the Loupe base is recorded in the About dialog and the metainfo
  description instead.
- `Cargo.toml` and `Cargo.lock` — package version `51.2.0` → `0.1.0`, so
  `cargo`'s own metadata matches the release.
- `data/io.github.kcanady21.Gimage.metainfo.xml.in.in` — replaces Loupe's
  51.2-and-older release history with the `0.1.0` release (2026-12-01) and the
  M1–M3 summary. AppStream requires release versions in ascending order, and
  Loupe's 51.x entries would sort after Gimage's 0.x ones. The description
  already names Loupe 51.2 as the base.
- `src/about.rs` — the comments line says "Based on Loupe 51.2 by Sophie
  Herold and contributors", so the About dialog names the base release.
- `data/meson.build` — the MIME list now comes from `data/mime-types.txt`
  (new file) instead of three arrays in this file, so the NixOS module can
  read the same list. A meson test checks the generated `MimeType=` line
  against the file.

`nix/gimage.nix` and `flake.nix` are our own packaging: the flake gains
`nixosModules.default`, and `flake.nix`'s package version follows
`meson.build`. The module installs the package and sets `mkDefault` defaults
for every type in `data/mime-types.txt`.

## See-through window (0.1.1)

- `src/widgets/window.ui` — the main window gets the `gimage-window` style
  class, so the rule below reaches only it (not dialogs).
- `data/resources/style.css` — `window.gimage-window` uses an 85% window
  background and a transparent header bar, except in fullscreen. On Gimbal OS
  Mango blurs behind it, matching Gimbal Files and Gimbal Text (Kyle, Dec 2).
- `src/widgets/image/rendering.rs` — the backdrop colour no longer fills the
  whole view outside fullscreen (or a fixed colour, the print preview), so
  the window shows around the image. The tiles keep it behind transparent
  images.
- `data/resources/style.css` — also the raised top bar's fill is
  transparent outside fullscreen (its border line stays).
- `src/widgets/filmstrip.rs` (ours) — the strip's 92% background, for when
  it floats over the image in fullscreen, is transparent outside fullscreen.
  The rule lives in the strip's own CSS because GTK lets the later of two
  providers at the same priority win, whatever the selectors' specificity.
- `meson.build`, `flake.nix`, the metainfo — version 0.1.1.
