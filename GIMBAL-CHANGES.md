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

## Not changed on purpose (M1a)

- `build-aux/flatpak/org.gnome.Loupe.Devel.json` — the Flatpak manifest still
  names upstream's files. There is no Flatpak build in scope; rebasing this
  manifest is a later decision.
- `CONTRIBUTING.md` and `.gitlab-ci.yml` — upstream's contribution and CI
  files. GitLab CI cannot run on the GitHub fork; replacing it is not part of
  M1a.
- `NEWS` and `news.d/` — upstream's release notes. Our changes are recorded
  here and in `docs/notes/`.
