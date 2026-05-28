<div align="center">

<img src="docs/logo.png" width="96" height="96" alt="SqueezeSniffer logo">

# SqueezeSniffer

**A treemap analyzer for Unreal Engine game APKs — sized by true *compressed* footprint.**

</div>

![SqueezeSniffer screenshot](docs/screenshot.png)

## Why

When you extract an Unreal APK and look at file sizes, decompressed assets can be many times
larger than what actually ships. That hides the real cost and sends you optimizing the wrong
files. SqueezeSniffer shows each asset at its **compressed footprint** — the bytes that
actually ship — so the expensive things are obvious at a glance.

It reads the sizes **directly from the source of truth** (the OBB zip directory and the `.pak`
index) — no extraction, no re-zip, no UnrealPak, no temp copies, no engine install.

## Features

- Nested **squarified treemap** sized by compressed bytes.
- Reads the embedded `assets/*.obb.png` and the `.pak` index **in place** (multi-GB safe).
- Click a folder to drill in; **Back** / **Home**; **Less** / **More** detail; breadcrumbs;
  a **Go to** dropdown to jump to any subfolder (even tiny ones).
- Hover for **compressed + uncompressed size + ratio** + full path.
- Color by file role (uexp / ubulk / uasset·umap / shader / video / audio / data / config),
  with a legend and an adjustable label font size.
- Recent-files list; fully portable.
- **Diff two builds** — `Compare…` lays both on one stable map (sized by `max(before, after)`) and colors per-asset size deltas: grew / shrank / added / removed.

![Diff mode](docs/diff.png)

## Usage

Run the app (double-click `squeezesniffer.exe` or `cargo run`), then **drop an APK** on the
window, click **Open APK…**, or pick a **Recent** entry.

It doubles as a **headless CLI** — each command prints a table and writes a matching JSON sidecar:

```
squeezesniffer report <apk> [--top N]                          # totals, by-type, biggest assets
squeezesniffer budget <apk> --max 50MB [--max-type audio=8MB]  # CI gate: exit 1 if over
squeezesniffer diff <before.apk> <after.apk> [--fail-over 1MB] # grew / shrank / added / removed
```

Sizes accept `50MB` / `1.5GB` / `500KB` / raw bytes; `budget` and `diff --fail-over` exit
non-zero when a limit is exceeded (for CI). `--json <path>` overrides the JSON location.

## How it works

1. The APK is a ZIP → find `assets/*.obb.png` (Unreal stores the OBB disguised as a PNG, so it
   is *stored*, not compressed).
2. The OBB is a ZIP → list loose files (compressed size from the directory) and locate the
   `.pak`(s). Because both are *stored*, byte ranges compose, so we read everything in place.
3. Parse each `.pak` **index** to get every entry's compressed + uncompressed size (no
   decompression, no AES, no Oodle).
4. Merge into one tree and draw it.

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the full design and the pak-format notes,
and [`docs/PLAN.md`](docs/PLAN.md) / [`docs/PROGRESS.md`](docs/PROGRESS.md) for scope and status.

## Build

Requires Rust (stable, ≥ 1.88).

```
cargo build --release
```

The release profile statically links the MSVC C runtime (`.cargo/config.toml`), producing a
single self-contained `target/release/squeezesniffer.exe` (~4 MB) that needs no runtime, engine,
or DLLs.

## Releasing

Releases are built for **Windows** (x64, ARM64), **Linux** (x64 binary + `.deb`), and **macOS**
(Intel + Apple-Silicon) by `.github/workflows/release.yml` on any `v*` tag.

Cut one with [cargo-release](https://github.com/crate-ci/cargo-release):

```sh
cargo install cargo-release
cargo release patch     # 0.1.1 -> 0.1.2: bumps Cargo.toml, commits, tags v0.1.2, pushes
```

The pushed tag triggers the workflow, which publishes a GitHub Release with every binary
attached. It never publishes to crates.io. macOS builds are unsigned (first launch: right-click -> Open).

## Limitations

- Classic `.pak` only (no IoStore `.utoc/.ucas` yet); unencrypted paks only.
- Assumes the OBB and pak are *stored* inside their containers (the normal Unreal Android case);
  deflated containers are reported with a clear message rather than handled.

## Credits

- Pak file-format reading was ported from [trumank/repak](https://github.com/trumank/repak)
  (MIT/Apache-2.0).
- Built with [egui / eframe](https://github.com/emilk/egui).
