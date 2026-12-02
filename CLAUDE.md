# Gimage: rules for agents

Gimage is Gimbal OS's image viewer: a fork of GNOME's **Loupe 51.2** with a
filmstrip, more zoom options and built-in markup added. Kyle owns it and
approves every change. Agents write most of the code from briefs in
`../gimage-prompts/`. Claude reviews each return, runs the live checks and
commits.

**Read `../gimage-prompts/SCOPE.md` and the brief you were given before
writing code.** The brief lists the only files you may create or change.

## Layout

```
meson.build          the app id, version and install paths
src/                 the Rust app (lib + bin), Loupe's upstream structure
src/widgets/         GTK widgets; new features go in new files here
data/                desktop entry, metainfo, GSettings schema, icons, CSS
po/                  Loupe's translations (kept and still used)
help/                the help pages
scripts/install.sh   installs a finished build under ~/.local
scripts/uninstall.sh removes exactly what install.sh recorded
scripts/check.sh     every check below, in order
docs/notes/          one notes file per brief
GIMBAL-CHANGES.md    every upstream file we changed, and why
```

The fork is a small series of commits on top of the upstream `51.2` tag, and
is rebased onto each new Loupe release. Treat upstream code as somebody else's.

## Paths and toolchain

```
PROJ="/home/kyle/Documents/03.) Code-Projects/gimage"
T="$HOME/.rustup/toolchains/1.95.0-x86_64-unknown-linux-gnu/bin"
```

Quote every path: the folder names contain a space and parentheses. The distro
`cargo` has no `fmt` or `clippy`, so run every cargo command with
`PATH="$T:$PATH"`. Loupe needs Rust ≥ 1.93 and edition 2024.

The Ubuntu build is meson:

```
export PATH="$T:$PATH"
meson setup _build --prefix="$HOME/.local"
meson compile -C _build
```

Build directories are `_build` (git-ignored). Agents may build. **Agents may
not install**: Kyle runs `scripts/install.sh`.

## Done means (every change)

From `$PROJ`:

```
scripts/check.sh
```

It runs, and stops at the first failure:

```
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
meson compile -C _build
cargo deny check
```

Also do the live checks the brief lists, and put their results in the notes.

## Version rule

- **Gimage releases bump Gimage's own version** (`0.1.0`, `0.2.0`, ...), not
  Loupe's. It is set in `meson.build` and `flake.nix`, written with the M1–M3
  summary in the metainfo `<release>` entry, and recorded in
  `GIMBAL-CHANGES.md`. Claude tags the release on Kyle's go.
- **A rebase onto a new Loupe release bumps at least the minor version** and
  updates the "Based on Loupe X.Y" text in `src/about.rs` and the metainfo
  description. The thumbnail failure folder follows `config::VERSION`, so old
  markers are ignored automatically.

## Fork rules (they outrank convenience)

- **Base:** Loupe 51.2. Read its code before changing it. A read-only copy is in
  `../gimbal-refs/loupe-51.2/`; this repo has the full history.
- **Keep the diff small.**
  - New features go in new files (`src/widgets/filmstrip.rs`,
    `src/widgets/edit/markup*.rs`).
  - Edits to upstream files are only the hooks that wire a feature in.
  - Every upstream file you change gets a line in `GIMBAL-CHANGES.md`: the
    file, what changed, and why.
- **Don't reformat, rename or reorder upstream code** you aren't changing.
  Rebases depend on it.
- **Licence:** GPL-3.0-or-later.
  - Keep every upstream copyright header exactly as it is.
  - New files start with `// SPDX-License-Identifier: GPL-3.0-or-later`
    (`#` for shell, TOML and YAML).
  - Adapted code keeps its origin and licence in a comment.
- **Loupe's own rules still apply:** `CONTRIBUTING.md`'s code rules,
  `deny.toml`, its clippy lints and its `tracing` logging.

## What you may run

- The commands above. Cargo may download the crates pinned in `Cargo.lock` from
  crates.io and meson may use the system libraries. Nothing else may be
  downloaded.
- The app, **only** on images copied under `/tmp/gimage-*` that you created.
  Run it for at most 10 seconds at a time, and stop it by its PID with SIGTERM.
  Never leave it running.
- Whenever you run the app, set `XDG_CONFIG_HOME`, `XDG_STATE_HOME`,
  `XDG_DATA_HOME` and `XDG_CACHE_HOME` to folders under `/tmp/gimage-*`, so it
  never reads or writes Kyle's real `~/.config/io.github.kcanady21.Gimage`,
  `~/.local/share/io.github.kcanady21.Gimage` or
  `~/.cache/thumbnails`. If Kyle's instance is already running
  (`pgrep -a gimage`), a plain launch hands its arguments to his window
  (GApplication). Don't launch then: write in your notes what still needs a run.
  **Never use `dbus-run-session`** to get around it: each private session leaves
  about 15 services running, and nine such launches once used up Kyle's inotify
  limit, which broke file watching for every app on his desktop.
- Read-only commands: `niri msg --json …`, `pkg-config`, `ls`, `grep`, and
  reading files anywhere.

## What you must never do

- Only Kyle, ChatGPT (the primary reviewer) and Claude may run git commands.
  Git commands that change files, staging, commits, branches or remotes require
  Kyle's explicit approval; push only when Kyle says “push”. Other coding agents
  must run no git commands, including read-only ones. No `sudo` for any agent.
- No pointer or keyboard injection of any kind: no `/dev/uinput`, `wtype`,
  `ydotool` or `xdotool`. Claude does every live interaction.
- No `niri msg action …`, no changes to `~/.config` (Noctalia, GTK, niri), and
  no `gsettings set`.
- **Never delete, move or overwrite a user file.** Tests use scratch folders
  under `/tmp/gimage-*` that they create and remove themselves. In the app,
  deletes go to the trash by default.
- Don't edit a file your brief doesn't list under Output. If something outside
  your files needs a change, say so in your notes.

## How to write the code

- **Verify, don't recall.** GTK4, libadwaita, GIO, glycin and Wayland APIs
  change. Check every name against:
  - Loupe's source in this repo and `../gimbal-refs/loupe-51.2/`;
  - GTK's C source in `../gimbal-refs/gtk-4.22.4/`;
  - libadwaita's C source in `../gimbal-refs/libadwaita-1.9.1/`;
  - the pinned Rust crate sources in
    `~/.cargo/registry/src/*/<crate>-<version>/` (including
    `glycin-4.0.5`, `gtk4-0.11.x` and `libadwaita-0.9.x`);
  - docs.rs at that exact version.

  When you use something non-obvious, cite `crate-version:path:line` in your
  notes. Tag every claim **[read]**, **[observed]** or **[inferred]**.
- **Small changes.** One feature or fix per brief, with a summary Kyle can
  review in minutes.
- **No new dependency without a reason.** Write the reason in your notes. Keep
  its licence GPL-3.0-compatible (`cargo deny check` enforces this). Prefer the
  crates Loupe already has.
- **Attribution.** Ideas from other viewers are fine. Adapted code keeps its
  origin and licence in a comment.
- **Tests.** Unit-test model and cache logic with `cargo test`. Put UI logic
  (layout arithmetic, index maths, state transitions) in pure functions and
  test those. Kyle checks the rest by hand.
- **Logging.** Use Loupe's `tracing` macros. Don't add a second logger.

## Notes file

Each brief writes `docs/notes/<brief>.md` with:

- what you built;
- what you verified and how (the commands and their output);
- the API citations;
- what needs a live session (Claude checks those);
- anything you'd change outside your files.

## Stop and ask

Stop and write the question in your notes before anything irreversible, or when
what you find changes the plan. Missing system packages are a stop: list them
for Kyle and don't work around them with sudo.
