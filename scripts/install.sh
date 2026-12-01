#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Install or remove Gimage for the current user. It never runs cargo, never
# builds, and never needs sudo.
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
repo_root="$(cd -- "$script_dir/.." && pwd -P)"

usage() {
    cat <<'EOF'
Usage: install.sh [--prefix DIR] [--build-dir DIR] [--uninstall]

Install Gimage under ~/.local (or DIR), or remove the files this script
installed. Build it first with `meson setup` and `meson compile`; this script
only installs the finished build.

  --prefix DIR     install under DIR instead of ~/.local
  --build-dir DIR  use DIR instead of _build
  --uninstall      remove exactly the files recorded by the last install
  -h, --help       show this help
EOF
}

error() {
    echo "install.sh: error: $*" >&2
    exit 1
}

prefix=""
build_dir=""
uninstall=false
while (( $# > 0 )); do
    case "$1" in
        --prefix)
            [[ -n "${2:-}" && "$2" != --* ]] || error "--prefix needs a directory"
            prefix="$2"
            shift 2
            ;;
        --prefix=*)
            prefix="${1#*=}"
            [[ -n "$prefix" ]] || error "--prefix needs a directory"
            shift
            ;;
        --build-dir)
            [[ -n "${2:-}" && "$2" != --* ]] || error "--build-dir needs a directory"
            build_dir="$2"
            shift 2
            ;;
        --build-dir=*)
            build_dir="${1#*=}"
            [[ -n "$build_dir" ]] || error "--build-dir needs a directory"
            shift
            ;;
        --uninstall)
            uninstall=true
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            error "unknown argument: $1"
            ;;
    esac
done

if [[ -z "$prefix" ]]; then
    [[ -n "${HOME:-}" ]] || error "HOME is not set; use --prefix DIR"
    prefix="${HOME%/}/.local"
fi
case "$prefix" in
    /*) ;;
    *) prefix="$(pwd -P)/$prefix" ;;
esac
prefix="${prefix%/}"
[[ -n "$prefix" ]] || prefix="/"

if [[ -z "$build_dir" ]]; then
    build_dir="$repo_root/_build"
fi
case "$build_dir" in
    /*) ;;
    *) build_dir="$(pwd -P)/$build_dir" ;;
esac
build_dir="${build_dir%/}"

marker_dir="$prefix/share/gimage"
marker="$marker_dir/install.toml"
manifest="$marker_dir/installed-files.txt"

refresh_caches() {
    if command -v glib-compile-schemas >/dev/null 2>&1 && [[ -d "$prefix/share/glib-2.0/schemas" ]]; then
        glib-compile-schemas "$prefix/share/glib-2.0/schemas" >/dev/null 2>&1 || true
    fi
    if command -v update-desktop-database >/dev/null 2>&1 && [[ -d "$prefix/share/applications" ]]; then
        update-desktop-database "$prefix/share/applications" >/dev/null 2>&1 || true
    fi
    if command -v gtk4-update-icon-cache >/dev/null 2>&1 && [[ -d "$prefix/share/icons/hicolor" ]]; then
        gtk4-update-icon-cache -f -t "$prefix/share/icons/hicolor" >/dev/null 2>&1 || true
    fi
}

if $uninstall; then
    [[ -f "$manifest" ]] || error "no install manifest at $manifest; nothing was installed by this script under $prefix"
    dirs_tmp="$(mktemp "${TMPDIR:-/tmp}/gimage-uninstall.XXXXXX")"
    trap 'rm -f -- "$dirs_tmp"' EXIT

    removed=0
    while IFS= read -r file; do
        [[ -n "$file" ]] || continue
        case "$file" in
            "$prefix"/*) ;;
            *) error "refusing to remove $file: it is outside $prefix" ;;
        esac
        if [[ -e "$file" || -L "$file" ]]; then
            rm -f -- "$file"
            removed=$((removed + 1))
        fi
    done <"$manifest"

    # Collect every directory above an installed path, but not $prefix itself,
    # so the cleanup leaves the prefix in place.
    while IFS= read -r file; do
        [[ -n "$file" ]] || continue
        dir="$(dirname -- "$file")"
        while [[ "$dir" == "$prefix"/* ]]; do
            printf '%s\n' "$dir"
            dir="$(dirname -- "$dir")"
        done
    done <"$manifest" | sort -ru >"$dirs_tmp"

    # Caches that the install's post_install step generated are not in the
    # manifest. Drop them when nothing else in the shared directory needs them;
    # refresh_caches regenerates the ones that still have content.
    rm -f -- "$prefix/share/icons/hicolor/icon-theme.cache" \
        "$prefix/share/applications/mimeinfo.cache"
    if [[ -d "$prefix/share/glib-2.0/schemas" ]] \
        && ! compgen -G "$prefix/share/glib-2.0/schemas/*.gschema.xml" >/dev/null; then
        rm -f -- "$prefix/share/glib-2.0/schemas/gschemas.compiled"
    fi

    rm -f -- "$manifest" "$marker"
    rmdir --ignore-fail-on-non-empty -- "$marker_dir" 2>/dev/null || true

    while IFS= read -r dir; do
        rmdir --ignore-fail-on-non-empty -- "$dir" 2>/dev/null || true
    done <"$dirs_tmp"

    refresh_caches
    rm -f -- "$dirs_tmp"
    echo "Removed $removed Gimage file(s) from $prefix"
    exit 0
fi

# The build must already be finished; --no-rebuild keeps this script from
# starting cargo.
if [[ ! -f "$build_dir/meson-info/intro-installed.json" ]]; then
    error "$build_dir is not a configured meson build directory; run 'meson setup $build_dir --prefix $prefix' first"
fi
[[ -f "$build_dir/src/gimage" ]] || error "$build_dir/src/gimage is missing; run 'meson compile -C $build_dir' first (this script never builds)"

# Re-running setup (not just `meson configure`) regenerates the recorded
# install paths. Do it every time: intro-installed.json can otherwise describe
# an older prefix even when the option has changed.
meson setup --reconfigure "$build_dir" --prefix="$prefix" >/dev/null

build_prefix="$(meson introspect "$build_dir" --buildoptions \
    | python3 -c 'import json,sys; print(next(o["value"] for o in json.load(sys.stdin) if o["name"] == "prefix"))')"
[[ "$build_prefix" == "$prefix" ]] \
    || error "the build still installs to $build_prefix instead of $prefix"

version="$(sed -n "s/^  version: '\([^']*\)',/\1/p" "$repo_root/meson.build" | head -n 1)"
[[ -n "$version" ]] || error "could not read the version from meson.build"

mkdir -p -- "$marker_dir"

# Record every path meson will install. The install plan includes the
# help-page symlinks that `meson introspect --installed` omits, so uninstall
# can remove exactly those files. This is a dry run: nothing is written yet.
manifest_tmp="$manifest.tmp.$$"
marker_tmp="$marker.tmp.$$"
trap 'rm -f -- "$manifest_tmp" "$marker_tmp"' EXIT
meson install -C "$build_dir" --no-rebuild --dry-run | python3 -c '
import os, sys
for line in sys.stdin:
    line = line.rstrip("\n")
    if line.startswith("Installing symlink pointing to "):
        print(line.rsplit(" to ", 1)[1])
    elif line.startswith("Installing "):
        src, dest = line[len("Installing "):].rsplit(" to ", 1)
        print(os.path.join(dest, os.path.basename(src)))
' | sort -u >"$manifest_tmp"

while IFS= read -r path; do
    case "$path" in
        "$prefix"/*) ;;
        *) error "the build wants to install $path, which is outside $prefix; refusing to install" ;;
    esac
done <"$manifest_tmp"
[[ -s "$manifest_tmp" ]] || error "the build lists no files to install"

meson install -C "$build_dir" --no-rebuild

# Meson writes Exec=gimage, which only works if ~/.local/bin is on the
# session's PATH. Point the installed entry at the absolute binary instead,
# like Gimbal Files' installer does.
desktop_file="$prefix/share/applications/io.github.kcanady21.Gimage.desktop"
if [[ -f "$desktop_file" ]]; then
    exec_path="$prefix/bin/gimage"
    escaped="${exec_path//\\/\\\\}"
    escaped="${escaped//\"/\\\"}"
    escaped="${escaped//\`/\\\`}"
    escaped="${escaped//\$/\\$}"
    case "$prefix" in
        *'|'*|*$'\n'*)
            echo "warning: not rewriting the desktop entry's Exec line: the prefix contains '|' or a newline" >&2
            ;;
        *)
            sed -i "s|^Exec=gimage |Exec=\"$escaped\" |" "$desktop_file"
            ;;
    esac
fi

refresh_caches

mv -f -- "$manifest_tmp" "$manifest"
{
    printf '# SPDX-License-Identifier: GPL-3.0-or-later\n'
    printf 'prefix = "%s"\n' "$prefix"
    printf 'build_dir = "%s"\n' "$build_dir"
    printf 'version = "%s"\n' "$version"
} >"$marker_tmp"
chmod 0644 "$marker_tmp"
mv -f -- "$marker_tmp" "$marker"

echo "Installed Gimage $version to $prefix"
