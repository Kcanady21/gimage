#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Gimage's check: the Rust checks Loupe's CI runs, the meson build, and the
# dependency/licence check. Stops at the first failure.
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
repo_root="$(cd -- "${script_dir}/.." && pwd -P)"
toolchain_dir="${HOME}/.rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin"

if [[ ! -x "${toolchain_dir}/cargo" ]]; then
    echo "error: rustup 1.95.0 toolchain not found at ${toolchain_dir}" >&2
    exit 1
fi

export PATH="${toolchain_dir}:${HOME}/.cargo/bin:${PATH}"
cd -- "${repo_root}"

build_dir="${GIMAGE_BUILD_DIR:-_build}"
if [[ ! -f "${build_dir}/build.ninja" ]]; then
    meson setup "${build_dir}" --prefix="${HOME}/.local"
fi

step() {
    local label="$1"
    shift
    echo "==> ${label}"
    "$@"
}

step "cargo fmt --all --check" cargo fmt --all --check
# result_unit_err is an upstream 51.2 wart that clippy 1.95 reports and the
# toolchain upstream's CI uses did not. Suppress just that lint rather than
# editing upstream code.
step "cargo clippy --all-targets -- -D warnings -A clippy::result_unit_err" \
    cargo clippy --all-targets -- -D warnings -A clippy::result_unit_err
# Tests that start GTK open real windows; run them on a private display so
# they never appear on the desktop or take its focus (scripts/headless.sh;
# Kyle, Dec 9, 2026: a dozen test windows took over his desktop).
step "cargo test" "${script_dir}/headless.sh" cargo test
step "meson compile -C ${build_dir}" meson compile -C "${build_dir}"
step "cargo deny check" cargo deny check

echo "all checks passed"
