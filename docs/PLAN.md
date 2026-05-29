# SqueezeSniffer — Plan

## Purpose
A visual treemap analyzer for **Unreal Engine game APKs** that shows
each asset's **true compressed footprint** (the bytes that actually ship), not its inflated
extracted size.

## Problem
When you extract an APK / OBB / pak and look at file sizes, decompressed assets can be ~10×
their shipped size. That hides the real cost and misdirects optimization. We need to see
**compressed** sizes as they sit in the shipped artifact.

## Core insight (the approach)
A `.pak` index already stores, per entry, the **compressed** and uncompressed size. The OBB
zip directory already stores each loose file's compressed size. So we **read those numbers
directly** — no extraction, no re-zip.

> Earlier idea of "extract the pak, re-zip the OBB folder, measure" was dropped: a DEFLATE
> re-zip would misreport vs the pak's real Oodle compression, and is far slower. Reading the
> index is the source of truth.

## Locked decisions
| Topic | Decision |
|---|---|
| Stack | Rust + `repak` + `egui`/`eframe`; single self-contained portable exe |
| Size source | Compressed size from pak index (repak) + OBB zip directory ("Option 2") |
| Extraction | None. Read the pak index in place via a ranged reader over the APK |
| OBB location | Match `assets/*.obb.png` (disguised zip, stored uncompressed) |
| Multiple paks | Supported (enumerate all `*.pak`) |
| Encryption | None (no AES key handling) |
| Asset grouping | Group Unreal siblings (`.uasset/.uexp/.ubulk/.uptnl`) into one logical asset; per-file detail on hover |
| Hover | Show compressed + uncompressed + ratio + path |
| Color | By file role/extension (uexp, ubulk, umap, audio, textures, shaders, config, other) |
| Detail control | "Less / More detail" = global nesting depth |
| Navigation | Click to drill into a folder; Back; Home |
| Start screen | Pick / drag APK + recent-files list |
| Recent files | Portable JSON next to exe; **no result cache** (reprocess each open) |
| Edge cases | Warn but show what we can (see below) |
| Diff (two APKs) | Out of scope for v1 — **shipped post-v1** (see PROGRESS.md roadmap) |

## Pipeline
1. Open APK (zip). Find `assets/*.obb.png`.
2. OBB is stored → read it in place (ranged reader); else extract once to temp.
3. Open OBB (zip): collect loose files (path + compressed size); locate every `*.pak` + its absolute byte range.
4. For each pak: our ported `pak.rs` reader parses the index → entries (path, compressed, uncompressed). (No `repak` dependency — its index/sizes aren't public; see ARCHITECTURE.md.)
5. Merge into one tree: OBB loose files + each pak replaced by its internal directory tree; group Unreal siblings.
6. Render the nested treemap sized by compressed bytes.

## Edge-case behavior (v1)
- No embedded OBB → clear error.
- IoStore (`.utoc` / `.ucas`) detected → warn "not supported in v1".
- OBB present but no `.pak` → still render the loose files.

## Scope
- **In v1:** single-APK analysis, nested treemap, drill / back / home, less/more detail, role colors, hover ratios, recent files, progress bar.
- **Out of v1 (later):** filters / tagging, APK-vs-APK diff, semantic asset-class coloring (needs header parsing), IoStore support, encrypted paks.
  - *Update:* build-vs-build diff, sibling grouping + filters, and the headless CLI all shipped as post-v1 roadmap steps — see PROGRESS.md. IoStore + encrypted paks remain deferred.

## Milestones
1. **Scaffold** — window + Start screen (pick/drag APK, recent list).
2. **Backend** — APK→OBB→pak-index pipeline; dump sized tree to log; validate numbers on a real APK.
3. **Treemap** — render the nested map (full depth).
4. **Interaction** — drill / Back / Home, Less/More detail, hover tooltip.
5. **Color + threading** — role colors + legend, progress bar, edge-case messaging.
6. **Polish + release** — release build (no console, stripped), portable config, optional icon.

## Needed inputs
- A **sample Unreal APK with embedded OBB** to validate from M2 onward (place in project root or provide a path).
