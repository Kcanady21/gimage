# M1a: fork setup — notes

Written 2026-11-30 by Claude. Base: Loupe `51.2` (`ffce31a`).

## What was built

Gimage is now a separate application: id `io.github.kcanady21.Gimage`, binary
and Rust crate `gimage`, display name Gimage, its own GResource path
`/io/github/kcanady21/Gimage`, its own GSettings schema path
`/io/github/kcanady21/Gimage/`, and the existing Loupe translations under the
`gimage` gettext domain. It builds with meson on Ubuntu and with a Nix flake
against the nixpkgs pin Gimbal OS uses.

New files:

- `CLAUDE.md` — Kyle's agent rules for this fork; includes the fork rules from
  the brief and where to read GTK, libadwaita, Loupe and glycin.
- `GIMBAL-CHANGES.md` — every upstream file changed, with the reason.
- `scripts/install.sh`, `scripts/uninstall.sh` — install into `~/.local` from a
  finished meson build; uninstall removes exactly the recorded files.
- `scripts/check.sh` — fmt, clippy, test, meson build, `cargo deny check`.
- `flake.nix`, `flake.lock` — `packages.x86_64-linux.gimage`.
- This file.

Renamed and edited upstream files are all listed in `GIMBAL-CHANGES.md`.

## Verified

All commands below ran from `$PROJ` with
`PATH="$HOME/.rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin:$PATH"`.

### Build and checks

- [observed] `meson setup _build --prefix="$HOME/.local"`, `meson compile -C
  _build`: succeeds.
- [observed] `meson test -C _build "Validate desktop file" "Validate metainfo
  file" validate-gschema`: all 3 OK.
- [observed] `scripts/check.sh` ends with `all checks passed`:
  - `cargo fmt --all --check` passes (rustfmt prints warnings about the
    unstable `.rustfmt.toml` options on stable; upstream has the same);
  - `cargo clippy --all-targets -- -D warnings -A clippy::result_unit_err`
    passes;
  - `cargo test` passes, including the two doctests in `src/util/gettext.rs`;
  - `meson compile -C _build` passes;
  - `cargo deny check`: `advisories ok, bans ok, licenses ok, sources ok`.

The one clippy suppression is deliberate: clippy 1.95 reports
`result_unit_err` on upstream `src/file_model.rs:319`, which upstream's CI
toolchain did not. check.sh suppresses only that lint rather than editing
upstream code.

### Identity

- [observed] `gsettings` under `GSETTINGS_SCHEMA_DIR=_build/data`:
  `gsettings get io.github.kcanady21.Gimage show-properties` → `false`.
- [observed] While the app runs, D-Bus has
  `io.github.kcanady21.Gimage` with object `/io/github/kcanady21/Gimage`
  (`gdbus introspect`), so the app id and GResource base path agree.
- [observed] The build output is `_build/src/gimage`; the installed files are
  named `io.github.kcanady21.Gimage.desktop`, `.service`, `.metainfo.xml`,
  `.gschema.xml`, and the two icons. Ubuntu's `loupe` package 50.0 is still
  installed and was not touched.

### Translations

- [observed] `_build/po/de/LC_MESSAGES/gimage.mo` exists, and
  `TEXTDOMAINDIR=_build/po LANGUAGE=de gettext -d gimage -s "Image Viewer"`
  prints `Bildbetrachter`.
- [observed] The merged desktop file has
  `Comment[de]=Bilder betrachten und bearbeiten`; the merged metainfo has four
  `xml:lang="de"` strings. So Loupe's `po/` is still used and still loads.

### Install / uninstall

Tested in a scratch prefix (`/tmp/gimage-m1a/install`), not in Kyle's
`~/.local`:

- [observed] `scripts/install.sh --prefix /tmp/gimage-m1a/install` wrote 561
  files/symlinks (binary, desktop, metainfo, D-Bus service, schema + compiled
  schema, icons, C locale help and all translated help pages and figures,
  every `gimage.mo`, install marker and manifest).
- [observed] `scripts/uninstall.sh --prefix /tmp/gimage-m1a/install` removed
  561 entries and left the prefix empty (0 entries).
- [observed] `meson install` runs the post-install scripts, so
  `glib-compile-schemas`, `update-desktop-database` and
  `gtk4-update-icon-cache` are part of the install.
- [observed] After installing, the desktop entry's line is
  `Exec="/tmp/gimage-m1a/install/bin/gimage" %U`, so the launcher still works
  when `~/.local/bin` is not on the session's PATH; the entry passes
  `desktop-file-validate`.

A first version of `install.sh` used `meson configure -Dprefix=…`; [observed]
that does not regenerate `meson-info/intro-installed.json`, so the install went
to the previously configured `~/.local` while the manifest named the new
prefix. The script now always runs `meson setup --reconfigure --prefix=…`, and
aborts if the plan contains any path outside the requested prefix. Every file
the buggy run put under `~/.local` (binary, desktop, metainfo, service, schema,
icons, help pages and locale files) was removed by hand, the schema cache was
regenerated, and `find ~/.local \( -path '*gimage*' -o -path '*Gimage*' \)` is
now empty. Kyle's `~/.local` was otherwise not modified.

### Nix

- [observed] `nix build .#gimage` succeeds in the Gimbal NixOS VM
  (`/tmp/gimage-m1a-src`, reached with
  `ssh -i ~/.ssh/gimbal_nixvm -p 2222 root@127.0.0.1`), against the
  `nixos-26.11` pin `8ce6465c7afa9179ae4f6d785e1f06dc1a5a6862` that
  `gimbal-nix/flake.lock` uses.
- [observed] Result: `/nix/store/rq7vyz9ylha8h5gm6z1jrl5z71w3dlkp-gimage-51.2`,
  closure 948.9 MiB (`nix path-info -Sh`). It contains the binary wrapper,
  desktop, D-Bus service, metainfo, both icons, every locale `gimage.mo`, and
  the schema under `share/gsettings-schemas/gimage-51.2/`.
- [observed] The wrapper adds `glycin-loaders-2.2.3/share` to `XDG_DATA_DIRS`,
  so the system-style loader discovery works in Nix too.
- [observed] `flake.lock` pins nixpkgs at the same rev as Gimbal OS. The
  derivation follows nixpkgs' `pkgs/by-name/lo/loupe/package.nix`: meson,
  `fetchCargoVendor`, `libglycin.patchVendorHook`, `glycin-loaders`,
  `wrapGAppsHook4`, and the `CARGO_BUILD_TARGET` post-patch.

### Glycin on Ubuntu

- [observed] The `glycin` crate 4.0.5 on Linux re-exports `glycin-external`
  (`glycin-4.0.5/src/lib.rs:64-66`), so it never uses the built-in loaders:
  built-ins are the non-Linux path.
- [read] `glycin-core-4.0.5/src/lib.rs:68` sets `COMPAT_VERSION = 2`, and
  `src/config.rs:344-356` reads `<data-dir>/glycin-loaders/2+/conf.d/*.conf`
  from `XDG_DATA_DIRS`.
- [observed] App log at debug level:
  - it scans `/usr/share/glycin-loaders/2+/conf.d`;
  - it runs `bwrap … /usr/libexec/glycin-loaders/2+/glycin-image-rs`, and
    `glycin-heif` and `glycin-svg` for those formats;
  - loader versions report `glycin-image-rs v2.1.5`, `glycin-heif v2.1.0`,
    `glycin-svg v2.1.0`.
- [observed] Opened from `/tmp/gimage-m1a/images/` (copies, never Kyle's
  files): JPEG, PNG, HEIC (`example.heic` from libheif) and SVG. All four got
  metadata and reached `Revealing image`; no load errors. The sandbox is
  active (`bwrap sandboxing available: true`).

## System packages

Everything needed was already installed except **`itstool`**:

```
sudo apt install itstool
```

(`itstool` pulls `python3-libxml2`; both are needed by `gnome.yelp()` for the
help pages.)

[observed] Already present and used: `libgtk-4-dev` 4.22.4, `libadwaita-1-dev`
1.9.1, `libgweather-4-dev` 4.4.4, `libseccomp-dev` 2.6.0, `liblcms2-dev` 2.17,
`libglycin-2-dev` 2.1.5, `libfontconfig-dev`, `libglib2.0-dev`, `meson` 1.10.1,
`ninja-build` 1.13.2, `gettext`, `libxml2-utils`, `bubblewrap` 0.11.1,
`glycin-loaders` 2.1.5, `desktop-file-utils`, `appstream`.

For this session `itstool` was unpacked into `/tmp/gimage-deps` with
`apt-get download` + `dpkg-deb -x` so the build could be verified without
sudo. Nothing was installed system-wide. On Kyle's machine the apt package is
the right fix.

## Live checks (Claude, after Kyle installs)

Kyle runs:

```
export PATH="$HOME/.rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin:$PATH"
meson setup _build --prefix="$HOME/.local"   # if not configured yet
meson compile -C _build
scripts/install.sh
```

Then:

1. Gimbal Files → Open with → Gimage opens the image.
2. Ubuntu's Loupe still opens normally.
3. Arrow keys move through a folder.
4. Crop and print still work.

## Decisions and things to know

- **Icon placeholder.** The brief says "Loupe's icon with 'Gimbal' in the file
  name". Keeping `Gimbal` in the installed filename would break icon lookup,
  whose name must equal the app id, so the artwork is still Loupe's, the
  installed files are named `io.github.kcanady21.Gimage*.svg`, and the editable
  source's `sodipodi:docname` is `gimbal-gimage.Source.svg` as the placeholder
  marker. Kyle's own icon can replace the contents later without touching the
  installed names.
- **Help.** The C help pages now say Gimage (title and prose), because the fork
  is what a user opens. Translated help still carries Loupe's text until the
  strings are retranslated; only `help/C` was edited.
- **Flatpak manifest left alone.** `build-aux/flatpak/org.gnome.Loupe.Devel.json`
  still names upstream files. There is no Flatpak build in scope.
- **README** was rebranded at the top and credits Loupe; the technical section is
  unchanged.
- **Nix flake fileset** includes only what meson/cargo need. Bumping Loupe's
  version means updating both `meson.build` and the `version` in `flake.nix`
  (and the cargo vendor hash after any dependency change).
- **`scripts/check.sh` uses `_build`** unless `GIMAGE_BUILD_DIR` is set. It
  configures the build dir with `--prefix="$HOME/.local"` if it does not exist.
