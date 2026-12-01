# Gimage

Gimage is Gimbal OS's image viewer: a fork of
[GNOME Loupe](https://gitlab.gnome.org/GNOME/loupe) at tag `51.2`, with a
filmstrip, more zoom options and built-in markup added. It is licensed
GPL-3.0-or-later, like Loupe.

Loupe is GNOME's default Image Viewer, and all of its features and credit stay
with it. See [GIMBAL-CHANGES.md](GIMBAL-CHANGES.md) for every upstream file the
fork changes.

## Technical Details

- Fast GPU-accelerated image rendering with tiled rendering for SVGs
- Extendable and sandboxed image decoding via [glycin](https://gnome.pages.gitlab.gnome.org/glycin/)
- Support for more than 15 image formats by default
- Editing with crop, rotate, and flip for PNG and JPEG
- Extensive support for touchpad and touchscreen gestures
- Accessible presentation of the most important metadata
- Sleek but powerful interface developed in conjunction with GNOME Human Interface Guidelines

![Image Viewer Screenshot](https://static.gnome.org/appdata/gnome-48/loupe/loupe-main.png)

## Building on Ubuntu

Gimage uses meson, like Loupe:

```
export PATH="$HOME/.rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin:$PATH"
meson setup _build --prefix="$HOME/.local"
meson compile -C _build
scripts/install.sh          # Kyle runs this; it does not build
```

`scripts/uninstall.sh` removes exactly what `scripts/install.sh` installed.
`scripts/check.sh` runs the format, clippy, test, build and dependency checks.

System packages: `gtk4`, `libadwaita`, `libgweather-4`, `libseccomp`, `lcms2`,
`glycin` and `glycin-loaders`, `itstool`, `meson` and `ninja`.

## Supported Image Formats

Gimage uses [glycin](https://gitlab.gnome.org/GNOME/glycin) for loading images. You can check [glycin's README](https://gitlab.gnome.org/GNOME/glycin#supported-image-formats) for more details about the formats supported by the default loaders. However, glycin supports adding loaders for additional formats. Therefore, the supported formats on your system may vary and might be changed by installing or removing glycin loaders.

## Contributing

Gimage follows Loupe's code rules; read [CONTRIBUTING.md](CONTRIBUTING.md) and
[CLAUDE.md](CLAUDE.md).
