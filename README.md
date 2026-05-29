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

**See the true cost**
- Every asset is sized by its **compressed, shipped** footprint — read straight from the OBB zip
  directory and the `.pak` index. No extraction, no decompression, no UnrealPak or engine; reads
  multi-GB APKs **in place**.
- Colored by file role (uexp / ubulk / uasset·umap / shader / video / audio / data / config) with a
  legend; hover any cell for **compressed + uncompressed + ratio + full path**.

**Navigate**
- Click a box to drill into the deepest folder under the cursor; **Back** / **Home**; depth **−/+**
  (capped at the data's real nesting — raising it past that has no effect, so it stops there);
  breadcrumbs; a **Go to** dropdown to reach tiny folders; adjustable label font; **System / Light /
  Dark** theme (remembered).

**Group & filter**
- **Sibling grouping** (on by default) — an asset's `.uasset` + `.uexp` + `.ubulk` collapse into one
  cell sized by their total (the real per-asset footprint); toggle off for raw files; hover shows the
  per-part breakdown.
- **Search** — case-insensitive and separator-tolerant (`textur_` still finds `texture_array`);
  matches stay vivid, the rest dims, and matched folders auto-expand so deep hits surface.
- **Type toggle** (click a legend swatch) and a **min-size slider** to hide the long tail.

**Compare two builds**
- `Compare…` lays both APKs on **one stable map** (sized by `max(before, after)`, so nothing
  reshuffles) and colors each asset's delta — **grew / shrank / added / removed**. Grouping applies
  here too (default on), so sibling parts diff as one asset; plus changes-only, %/absolute, depth, and
  instant **Swap**.

![Diff mode](docs/diff.png)

**Snapshots (`.sqize`)** — **Save .sqize** writes a tiny (KB) versioned file with just the sizes +
metadata (no asset bytes). Open a `.sqize` exactly like an APK, or `Compare…` two of them — so you
can diff many releases **without keeping the multi-GB APKs**. The format is forward/backward-compatible
(old snapshots keep working; missing data is simply omitted).

**Right-click an asset** — copy its **name** (no extension) or full **in-APK path**.

**Headless CLI** (prints a table *and* writes JSON — handy for CI):
- `report` — totals, by-type breakdown, biggest assets.
- `budget` — exit non-zero when a size limit is exceeded (`--max`, `--max-type`).
- `diff` — before-vs-after, with optional `--fail-over`.

**Ships everywhere** — one portable executable (no runtime/DLLs); releases for **Windows x64/ARM64,
Linux x64 + `.deb`, macOS Intel/ARM**; an in-app badge flags when a newer release is out.

## Usage

Run the app (double-click `squeezesniffer.exe` or `cargo run`), then **drop an APK** on the
window, click **Open APK…**, or pick a **Recent** entry.

It doubles as a **headless CLI** — each command prints a table and writes a matching JSON sidecar:

```
squeezesniffer report <apk> [--top N]                          # totals, by-type, biggest assets
squeezesniffer budget <apk> --max 50MB [--max-type audio=8MB]  # CI gate: exit 1 if over
squeezesniffer diff <before.apk> <after.apk> [--fail-over 1MB] # grew / shrank / added / removed
squeezesniffer snapshot <apk> [out.sqize]                      # write a tiny .sqize to diff later
```

Sizes accept `50MB` / `1.5GB` / `500KB` / raw bytes; `budget` and `diff --fail-over` exit
non-zero when a limit is exceeded (for CI). `--json <path>` overrides the JSON location. Any
`<apk>` argument — and the GUI/file pickers — also accepts a `.sqize` snapshot.

## How it works

1. The APK is a ZIP → find the entry whose name ends in `.obb.png` (normally `assets/*.obb.png`;
   Unreal stores the OBB disguised as a PNG, so it is *stored*, not compressed).
2. The OBB is a ZIP → list loose files (compressed size from the directory) and locate the
   `.pak`(s). Because both are *stored*, byte ranges compose, so we read everything in place.
3. Parse each `.pak` **index** to get every entry's compressed + uncompressed size (no asset
   decompression, no Oodle). If a pak's index is AES-encrypted, supply the key (see below) and we
   decrypt just the small index — never the asset data.
4. Merge into one tree and draw it.

Pak versions **V3–V11** are handled (UE4 through UE5), including the V8A footer/`u8`-compression-index
variant. **Encrypted indexes:** paste the AES-256 key (hex or UE's base64 `.ini` form) in the field
that appears, pass `--key <hex|base64>` / `--key-file <path>` on the CLI, or set `$SS_AES_KEY`; a
wrong/absent key is reported clearly rather than crashing. SqueezeSniffer never extracts keys — you
provide the key for builds you own.

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the full design and the pak-format notes,
and [`docs/PLAN.md`](docs/PLAN.md) / [`docs/PROGRESS.md`](docs/PROGRESS.md) for scope and status.

## Build

Requires Rust (stable, ≥ 1.88).

```
cargo build --release
```

The release profile statically links the MSVC C runtime (`.cargo/config.toml`), producing a
single self-contained `target/release/squeezesniffer.exe` (~4.6 MB) that needs no runtime, engine,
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

- Classic `.pak` only (no IoStore `.utoc/.ucas` yet). Encrypted indexes are supported **only when
  you provide the AES key** (the tool does not recover keys).
- Assumes the OBB and pak are *stored* inside their containers (the normal Unreal Android case);
  deflated containers are reported with a clear message rather than handled.

## License

Licensed under the **GNU General Public License v3.0 or later** — see [`LICENSE`](LICENSE).
You may use, modify, and share it; any distributed build or fork must stay open under the GPL and
keep attribution. Copyright © 2026 kikprog.

Third-party components (the ported repak reader and the linked crates) are listed in
[`THIRD-PARTY-NOTICES.md`](THIRD-PARTY-NOTICES.md).

## Credits

- Pak file-format reading was ported from [trumank/repak](https://github.com/trumank/repak)
  (MIT/Apache-2.0).
- Built with [egui / eframe](https://github.com/emilk/egui).
