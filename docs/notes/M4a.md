# M4a: Gimage ready for Gimbal OS — notes

Written 2026-12-01 from `M4-gimbal-os.md`. `main` was at `d45649f` (M1–M3).

Gimage now has its own `0.1.0` release line, a NixOS module that installs it
and sets its MIME defaults, a Nix check for the marked-save pipeline, and a
gimbal-nix patch. The patch is `docs/notes/M4-gimbal-nix.patch`.

## What was built

- **Version `0.1.0`** in `meson.build`, `flake.nix`, `Cargo.toml`/`Cargo.lock`
  and the metainfo `<release>`. `GIMBAL-CHANGES.md` records the upstream files
  changed.
- **About:** `src/about.rs` still reads `config::VERSION`, which meson fills
  from its project version, and the comments line now says "Based on Loupe
  51.2 by Sophie Herold and contributors".
- **Metainfo:** the `0.1.0` release has the M1–M3 summary. Loupe's 51.2 and
  older releases were removed: AppStream rejects a release list where `0.1.0`
  sorts before `51.2` (`releases-not-in-order`), and those are Loupe's
  releases, not Gimage's. The description still names Loupe 51.2 as the base.
- **MIME list:** `data/mime-types.txt` is now the single source. Meson reads
  it to build the desktop entry's `MimeType=` line, and `nix/gimage.nix` reads
  the same file. `tests/check_mime_types.py` is a meson test that compares the
  generated desktop file with the list, including order and duplicates.
- **NixOS module:** `nix/gimage.nix`, exported as `nixosModules.default`. It
  installs the package and sets `xdg.mime.defaultApplications` for every type
  in `data/mime-types.txt` with `lib.mkDefault`.
- **Nix check:** `checks.x86_64-linux.markupPipeline` builds and runs
  `tests/markup_pipeline.rs` against the flake's glycin loaders. It supplies
  Python with Pillow for the fixtures and libheif for the HEIC one.
- **Tests:** the MIME test above, and a test-only fix in
  `src/widgets/filmstrip_thumbnails.rs` (see "Test fixes").
- **Patch:** `docs/notes/M4-gimbal-nix.patch`, against gimbal-nix `74ef203`.

## Version rule

Written in `CLAUDE.md` under "Version rule":

- a Gimage release bumps Gimage's own version (`0.1.0`, `0.2.0`, ...), not
  Loupe's;
- a rebase onto a new Loupe release bumps at least the minor version and
  updates the "Based on Loupe X.Y" text in `src/about.rs` and the metainfo
  description.

The thumbnail failure folder already follows `config::VERSION`, so it becomes
`fail/gimage-0.1.0/`; old `gimage-51.2` markers are ignored.

## Cargo hash and Nix builds

The old hash was `sha256-W4wfoTNbWT3ikd7JjyyXKkOXMu2Ak2QYKiTECmnbil4=`. The
first build in the VM reported the real value:

```text
specified: sha256-W4wfoTNbWT3ikd7JjyyXKkOXMu2Ak2QYKiTECmnbil4=
   got:    sha256-gGiYEml0Q+cm1eXAt7rEowgOJlp8wHdKdg0ijlJhbEE=
```

That is the new hash in `flake.nix`. `./tests` was added to the flake's source
fileset because `data/meson.build`'s new test needs
`../tests/check_mime_types.py`.

The flake's nixpkgs pin and `gimbal-nix`'s pin are the same revision
(`8ce6465c7afa9179ae4f6d785e1f06dc1a5a6862`), so both required builds produce
one store path:

```text
$ nix build .#gimage
/nix/store/sw7674kzys3y9kaa7qhxy54dvzf3cb35-gimage-0.1.0

$ nix build .#gimage --override-input nixpkgs github:NixOS/nixpkgs/8ce6465c7afa9179ae4f6d785e1f06dc1a5a6862
/nix/store/sw7674kzys3y9kaa7qhxy54dvzf3cb35-gimage-0.1.0
```

[observed] `nix path-info -Sh` reports 949.9 MiB. The store contains the
`0.1.0` schema under `share/gsettings-schemas/gimage-0.1.0/`, the desktop file
with 27 image types, and the wrapper's glycin loader path. `grep -a` finds
`0.1.0` in the wrapped binary, so `config::VERSION` is the new version.

## NixOS module and the MIME list

The list is one plain text file, `data/mime-types.txt` (27 types, `#`
comments). Meson reads it with `fs.read`, the module with
`builtins.readFile`, and the meson test checks the generated `MimeType=` line
against it. Nothing is generated from the built desktop file, so evaluating
the module does not force an IFD build.

The module is:

```nix
xdg.mime.defaultApplications =
  lib.mkIf cfg.defaultForMimeTypes
    (lib.genAttrs mimeTypes (_: lib.mkDefault "${app}.desktop"));
```

It exposes `programs.gimage.enable` (default off; the patch turns it on),
`programs.gimage.package`, and `programs.gimage.defaultForMimeTypes`
(default true).

**Loupe exclusions:** none. gimbal-nix has no GNOME desktop module and does
not reference `loupe`; `services.gnome.gnome-keyring.enable` is the only GNOME
service. Gimbal Text's patch added an exclusion only so a future GNOME module
could not bring GNOME Text Editor back. Gimage's patch says the same could be
done later, but adding `pkgs.loupe` to `environment.gnome.excludePackages`
today would be dead configuration, so it is not there.

## VM checks

The VM was sitting at the greeter with no logged-in user session, so the app
ran in a headless Mango compositor started inside the VM
(`WLR_BACKENDS=headless`, one `WLR_HEADLESS_OUTPUTS`), not in a greeter login.
That is still the VM's own graphics stack, but it is not the interactive
desktop; the pointer/keyboard checks remain Claude's. Every run used
`/tmp/gimage-m4a` for `XDG_CONFIG_HOME`, `XDG_STATE_HOME`, `XDG_DATA_HOME`,
`XDG_CACHE_HOME` and `XDG_RUNTIME_DIR`, with `GSETTINGS_BACKEND=keyfile`, and
was stopped by SIGTERM after 10 seconds.

Samples (copied under `/tmp/gimage-m4a/images`): a Pillow-made JPEG with
camera/date/GPS EXIF, PNG, WebP, an SVG, and libheif's `example.heic` (1280×854).

### Opening, zoom and filmstrip

Five separate runs, one per file. The current image's settled lines
[observed]:

```text
01-jpeg.jpg  Zoom settled: ... image=800x600, view=1252x550, zoom=0.9167, fit-mode=BestFit, best-fit=true
             Filmstrip settled: ... current=Some(0), selected=0, catalog=5, bound=Some(0)..=Some(4) (5 cells), window=1252x692
02-png.png   Zoom settled: ... image=800x600, view=1252x550, zoom=0.9167, fit-mode=BestFit, best-fit=true
             Filmstrip settled: ... current=Some(1), selected=1, catalog=5, bound=Some(0)..=Some(4) (5 cells), window=1252x692
03-webp.webp Zoom settled: ... image=800x600, view=1252x550, zoom=0.9167, fit-mode=BestFit, best-fit=true
             Filmstrip settled: ... current=Some(2), selected=2, catalog=5, bound=Some(0)..=Some(4) (5 cells), window=1252x692
04-svg.svg   Zoom settled: ... image=800x600, view=1252x550, zoom=0.9167, fit-mode=BestFit, best-fit=true
             Filmstrip settled: ... current=Some(3), selected=3, catalog=5, bound=Some(0)..=Some(4) (5 cells), window=1252x692
05-heic.heic Zoom settled: ... image=1280x854, view=1252x550, zoom=0.6440, fit-mode=BestFit, best-fit=true
             Filmstrip settled: ... current=Some(4), selected=4, catalog=5, bound=Some(0)..=Some(4) (5 cells), window=1252x692
```

All five reached `Revealing image`; the HEIC loader reported no error, and the
filmstrip catalog held all five files. No decode errors in any log.

The GPU warnings (`vdrm_device_connect failed`,
`VK_ERROR_INCOMPATIBLE_DRIVER`) are the headless compositor having no GPU; the
Pixman renderer still drew and the app carried on.

### GSettings schema and persistence

With `GSETTINGS_SCHEMA_DIR=<store>/share/gsettings-schemas/gimage-0.1.0/glib-2.0/schemas`:

```text
$ gsettings get io.github.kcanady21.Gimage show-filmstrip
true
$ gsettings set io.github.kcanady21.Gimage show-filmstrip false
$ gsettings get io.github.kcanady21.Gimage show-filmstrip   # new process
false
$ find $XDG_CONFIG_HOME -type f
/tmp/gimage-m4a/config/glib-2.0/settings/keyfile
```

The next app run logged
`Filmstrip inset: 0, ... shown=false, ... show-filmstrip=false`, so the Nix
build found its own schema and read the persisted key. [observed]

### Rename matrix (short form)

Three copies `a.jpg`, `b.jpg`, `c.jpg`; the app started on `b.jpg`, then
`b.jpg` became `b.txt` while it ran. [observed]

```text
before: Filmstrip settled: ... current=Some(1), selected=1, catalog=3, bound=Some(0)..=Some(2) (3 cells)
rename: gimage::file_model: File moved from 'file:///tmp/gimage-m4a/rename/b.jpg' to '.../b.txt'
        gimage::widgets::image::loading: Moved to file:///tmp/gimage-m4a/rename/b.txt
        gimage::widgets::image::loading: Loading file file:///tmp/gimage-m4a/rename/b.txt
after:  Filmstrip settled: ... current=Some(1), selected=1, catalog=2, bound=Some(0)..=Some(1) (2 cells)
```

The strip drops the row (3 → 2), and the open image follows the new name and
still decodes at 800×600; it is no longer a filmstrip candidate because `.txt`
is not an image. This is the M1 behaviour.

## Nix build's glycin encoder list

The Nix build uses glycin loaders **2.2.3** (Ubuntu in M3a used 2.1.5). The
loader configuration lists these editors with `Creator=true` [read from
`glycin-loaders-2.2.3/share/glycin-loaders/2+/conf.d`]:

| MIME | encode in Nix | Ubuntu (M3a) |
|---|---|---|
| `image/jpeg` | yes | yes |
| `image/png` | yes | yes |
| `image/webp` | yes | yes |
| `image/avif` | yes | yes |
| `image/heif` | yes | yes |
| `image/heic` | no editor entry; same HEIF loader | no |
| `image/tiff` | yes | yes |
| `image/gif` | yes | yes |
| `image/bmp` | yes | yes |
| `image/vnd.microsoft.icon` | yes | no (`image/x-icon` was probed) |
| `image/svg+xml` | no | no |
| `image/jxl` | **yes** | no |
| `image/qoi` | **yes** | not probed |
| `image/x-tga` | **yes** | not probed |
| `image/x-exr` | **yes** | not probed |

Decode is broader: the same confs list loaders for AVIF/HEIF (including the
HEIC sample actually opened), JPEG, PNG/APNG, GIF, WebP, TIFF, TGA, DDS, BMP,
ICO/CUR, Radiance, EXR, PNM, QOI, XPM/XBM, JPEG 2000 and JPEG XL, plus SVG and
SVGZ. The 1280×854 HEIC decode above confirms the HEIF path.

The extra encoders do not change Gimage's marked saves: `marked_output_mime`
still keeps JPEG and PNG and sends every other source to JPEG (or PNG when it
has transparency), so AVIF/HEIF/TIFF/GIF/BMP/ICO/JXL/QOI/TGA/EXR are decoded
and then re-encoded as JPEG/PNG.

### Save-pipeline check in the Nix build

```text
$ nix build .#checks.x86_64-linux.markupPipeline
running 1 test
HEIC source: a marked save was checked as JPEG.
test marked_save_keeps_marks_and_drops_gps ... ok
test result: ok. 1 passed; 0 failed; ...
/nix/store/1fbwqi32f6vph157j1a9kp1dz3xzq3kx-gimage-markup-pipeline-0.1.0
```

The check uses the same `tests/markup_pipeline.rs` as Ubuntu and covers the
M3c rules:

- marked JPEG with camera/date, GPS, orientation and an IFD1 thumbnail →
  marks kept, GPS and thumbnail gone, orientation 1;
- marked opaque WebP → JPEG with camera/date, no GPS;
- marked PNG → PNG with the ICC profile and description kept, XMP dropped;
- transparent WebP → PNG;
- real HEIC → JPEG.

**Fixture change:** the test used to inject an intentionally short extended
XMP APP1 segment. glycin 2.2.3's `glycin-image-rs` rejects that whole JPEG
("Too small Extended XMP segment"), while 2.1.5 ignored it. The fixture now
writes a structurally valid extended-XMP segment (namespace, 32-byte GUID,
full length, offset, chunk), so both loaders read it and the test still proves
XMP is dropped. This is a test-only change; the save path is untouched.

## The gimbal-nix patch

`docs/notes/M4-gimbal-nix.patch` adds:

- `inputs.gimage = { url = "github:Kcanady21/gimage/v0.1.0"; inputs.nixpkgs.follows = "nixpkgs"; }`
  after `nixos-hardware`;
- `gimage` to the `outputs` arguments;
- `gimage.nixosModules.default` and `{ programs.gimage.enable = true; }` after
  `./laptop.nix` in `desktopModules`.

`git apply --check` against a scratch copy of gimbal-nix at `74ef203`:

```text
Checking patch flake.nix...
APPLIES
```

`nix eval` of the patched copy in the VM, with the not-yet-pushed tag replaced
by the local source:

```text
$ nix eval .#nixosConfigurations.gimbal-vm.config.system.build.toplevel.drvPath \
    --override-input gimage path:/tmp/gimage-m4a-src
"/nix/store/0bm0j4qkxl14dchzqayik3s8g8nfkvxa-nixos-system-gimbal-vm-26.11.20261128.8ce6465.drv"
```

`config.xdg.mime.defaultApplications` then has 27 `image/*` entries pointing
at `io.github.kcanady21.Gimage.desktop`, while `application/pdf` is still
`zen.desktop` and `text/html` still `zen.desktop`; the explicit
`desktop/files.nix` mappings win. `nixos-rebuild` was not run.

**Gimbal Text conflict:** the patches do conflict in one line. Both add a name
to the single-line `outputs` argument list, so whichever is applied second
fails that hunk (`flake.nix:32` if Gimage is second, `flake.nix:27` if Gimbal
Text is second), even though the input blocks and desktopModules entries do
not overlap. M4b should keep both names (`gimbal-text` and `gimage`) on that
line; the patch header says so.

## Tests and checks

- `scripts/check.sh`: all checks passed, `cargo fmt`, `clippy -D warnings`,
  `cargo test`, meson build, `cargo deny` (`advisories ok, bans ok, licenses
  ok, sources ok`).
- `meson test -C _build`: 5/5 OK (`Validate desktop file`,
  `validate-gschema`, `Validate metainfo file`, `MIME list matches desktop
  file`, `cargo-test`).
- `cargo test --profile release --features x11 -- --test-threads=1`: 90 unit
  tests, the markup pipeline test and two doctests pass.
- `nix flake check --no-build` in the gimage flake: `all checks passed!`; the
  package, the markup-pipeline check and `nixosModules.default` all evaluate.

### Test fixes

- `src/widgets/filmstrip_thumbnails.rs`: the cancelled-load test used
  `glib::MainContext::default().block_on`. In meson's `--test-threads=1` run
  the default context is owned by another test thread, so it panicked
  ("already acquired by another thread"). It now creates a private
  `MainContext` and runs inside `with_thread_default`. This is a test-only
  change; `meson test` was failing before it.
- The extended-XMP fixture change described above.

## Not verified

- The real greeter desktop: no user was logged in, so the app ran in a
  headless Mango session. Pointer/keyboard interactions (markup by hand,
  About dialog on screen) were not performed.
- The About dialog's rendered text. The version value is proven by the meson
  `VERSION=0.1.0` environment, the binary's embedded string, and
  `config::VERSION`; the dialog was not opened.
- A full `nixos-rebuild` / deployed Gimbal OS (that is M4b), and the actual
  `github:Kcanady21/gimage/v0.1.0` fetch (the tag does not exist yet; the eval
  used `--override-input`).
- Real-device HEIC rotation (still in `TESTING-BACKLOG.md`), and marked AVIF
  and TIFF in the app.
- `nix flake check` of gimbal-nix was not run; `nix eval` of the VM system
  configuration was, as the brief allows.
