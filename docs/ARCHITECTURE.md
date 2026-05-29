# SqueezeSniffer — Architecture & Technical Notes

## Stack / crates
- `eframe` + `egui` — windowing + immediate-mode UI + custom canvas (treemap).
- `zip` — read APK and OBB (both are zips). Exposes `data_start()`, `compressed_size()`, `compression()`.
- `rfd` — native file-open dialog.
- `serde` + `serde_json` — recent-files config.
- `anyhow` — error handling.
- **No `repak` dependency.** repak's public `PakReader` exposes only file *names* + content
  (`files()` / `get()` / `read_file()`); its `index` / `Entry` are private, so per-entry
  **sizes are not reachable**. We instead read the pak index ourselves in `pak.rs`, with the
  binary format ported from repak's source (MIT/Apache-2.0). This keeps the dependency set
  minimal and the exe fully self-contained.

## Module layout
- `main.rs` — entry point. With a CLI arg (`squeezesniffer <apk>`) runs the analysis and prints
  a validation summary; with no args launches the GUI. (`#![windows_subsystem = "windows"]` in release later.)
- `ranged_reader.rs` — `Read + Seek` window `[start, start+len)` over the APK `File`; lets `zip`
  and our pak reader read nested data in place (valid while the nested data is *stored*).
- `pak.rs` — our read-only pak index reader: footer trial-by-version → primary index →
  full directory index → encoded-entries blob; yields `(path, compressed, uncompressed)` per
  entry. Versions V3–V11 (incl. the V8A `u8`-compression-index variant). No asset decompression /
  Oodle; AES-256-ECB decryption of the *index* only, when a key is supplied.
- `model.rs` — `Node` size tree (dir/file, compressed + uncompressed) + `build_tree`,
  `initial_nav`, sibling grouping (`group_assets`/`group_files`), `filter_tree`, `node_category`.
- `scan.rs` — pipeline `analyze()`: find OBB in APK → walk OBB (loose files + locate paks) →
  read each pak index in place → merge into one `Node` tree. Returns `Analysis` (tree + stats).
  Also the `.sqize` snapshot save/load.
- `diff.rs` — build-vs-build union tree (`DiffNode`, `build_diff`, `signed_delta`).
- `treemap.rs` — squarify layout + egui draw (single + diff), tooltips, legend, colors, search.
- `report.rs` — headless report/budget/diff builders + size parsing (`parse_size`).
- `cli.rs` — headless command implementations (report/budget/diff/snapshot/pack/logos/summary).
- `config.rs` — portable recent-files + theme JSON beside the exe.
- `logo.rs` — procedural logo/icon generation.
- `main.rs` keeps the thin CLI dispatch plus the eframe GUI and `--screenshot*` modes.

## Data flow
```
APK file
  └─ scan.rs: find assets/*.obb.png (stored) -> [data_start, size]
       └─ RangedReader over APK -> OBB zip
            └─ scan.rs: loose files (compressed_size) + locate *.pak (data_start in OBB)
                 └─ pak_abs = obb_start + pak_data_start ; RangedReader over APK
                      └─ pak.rs: read index -> (path, compressed, uncompressed)
                           └─ model.rs: build_tree -> Node (compressed-sized)
                                └─ main.rs: print summary (M2)  /  egui treemap (M3+)
```

## Pak format (ported from repak source, MIT/Apache-2.0)
- **Footer** read from end of pak. MAGIC = `0x5A6F12E1`. Footer size is version-dependent; we
  trial candidate versions newest→oldest and accept the one whose magic + version_major match.
  V11 footer = 221 bytes. Footer yields `index_offset`, `index_size`, `encrypted`, version.
- **Primary index** (at `index_offset`): mount point (FString), entry count, then for V10+
  (PathHashIndex): path-hash seed; optional path-hash index header (we skip its body); optional
  **full directory index** header (offset/size) — we seek there and parse it as
  `dir -> { file -> i32 encoded-offset }`; then the **encoded-entries blob** and any
  non-encoded entries.
- **Per entry:** if encoded-offset ≥ 0, seek into the encoded blob and decode (bit-packed:
  flags u32, then var-int offset/uncompressed/compressed); if < 0, it indexes the non-encoded
  list. `i32::MIN` = deleted sentinel (skipped). We keep compressed + uncompressed; ignore
  block lists (not needed for sizes).
- **Encryption.** Reading sizes needs no *decompression* (no Oodle), but the index itself may be
  AES-256-ECB encrypted (the footer `encrypted` flag). When a 32-byte key is supplied we decrypt the
  primary index and full-directory-index buffers in place (16-byte blocks) before parsing; a wrong
  key fails the FString bounds check and is reported, not crashed. Without a key, an encrypted pak
  surfaces via `Analysis::needs_key` so the UI can prompt. We never decrypt asset data — the tool
  stays offline and self-contained.

## In-place reads (no temp copies)
- `zip` `data_start()` + `compression()`: when the OBB (and the pak inside it) are *Stored*,
  their bytes are contiguous, so offsets compose: `pak_abs = obb_data_start + pak_data_start`.
- The `.png`-disguised OBB is stored uncompressed in the APK (that's the point of the disguise),
  so the in-place path is the normal case. Deflated nested data would need a one-time
  temp-extract fallback (**not yet implemented**; we currently bail with a clear message).

## UnrealPak rejected (info only)
`UnrealPak.exe` (165 KB) is a thin launcher needing ~110 `UnrealPak-*.dll` modules (>100 MB;
Core 10.7 MB, CoreUObject 7.8 MB, PakFile, Slate, RenderCore, IoStoreUtilities, …). Not
portable; conflicts with "minimal dependencies". (We don't call or bundle it.)

## Tree-building rules
- Path split on `/`; nested dirs; leaf = file with compressed + uncompressed.
- Children sorted by compressed desc; folders sum children.
- *(M3)* group Unreal siblings (`.uasset/.uexp/.ubulk/.uptnl/.umap` sharing a base name) into
  one logical Asset node, keeping members for hover.

## Treemap (M3+)
- Squarified nested rectangles, depth-limited by detail level.
- Labels when a box is large enough; hover tooltip = name, compressed, uncompressed, ratio, path.

## Color mapping (M5, role-based)
Nine categories (see `model::category_for_ext` / `treemap::legend`): `uexp` / `ubulk` (`.ubulk/.uptnl`) /
`uasset/umap` / shader (`.ushaderbytecode`) / video (`.mp4/.bk2/.webm`) / audio (`.wem/.bnk/.ogg/.wav`) /
data (`.bin`) / config (`.ini/.json/.uplugin/.uproject/.txt`) / other. Legend in treemap view.

## Validation strategy
- Σ(pak entry compressed) ≈ pak stored size in OBB (± index/padding overhead).
- Σ(all leaf compressed) ≈ APK size − zip overhead.
- For `test.apk`: pak stored = 1,528,752,337; expect Σ(entry compressed) just under that.

## Risks & fallbacks
- pak version ≠ 11 on a real sample → footer trial covers V3–V11; confirm on first APK.
- OBB or pak stored *deflated* → temp-extract fallback (not yet implemented; bails clearly).
- IoStore build (no `.pak`, has `.ucas/.utoc`) → warn, show loose files.
- V8A (U8 compression index) is not distinguished by major version; we assume U32 — irrelevant
  for our UE5.5/V11 target.

## Toolchain
- Requires Rust **≥ 1.88** (dependency tree pulls edition2024 crates). Dev machine updated to
  stable **1.95.0** (2026-04-14).

## Distribution
- `cargo build --release`; `windows_subsystem="windows"` (no console); strip + lto. Portable:
  recent-files JSON beside the exe. Single exe, no runtime, no engine, no DLLs.
