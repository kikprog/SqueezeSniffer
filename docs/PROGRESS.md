# SqueezeSniffer — Progress / Resume Log

> **To resume work:** read `PLAN.md` (goal + decisions) and `ARCHITECTURE.md` (design), then
> the **Current status** + **Next action** below. This file is the source of truth for
> *where we are*. Keep it updated as milestones progress.

## Current status
- **v1 complete + UI polish done & verified.** Working tree clean. Push pending repo creation.
- **Final artifact:** `target/release/squeezesniffer.exe` — ~**4.45 MB**, static MSVC CRT
  (no vcruntime/redist), no engine, no DLLs; vise `logo.png` embedded as window + exe icon (build.rs).
- **UI polish (2026-05-28):** single-row wrapping **top bar** (controls + name at the end, non-selectable)
  and **bottom bar** (Font, Theme, legend — all inline-wrapping, no balloon/collapse); **theme-aware**
  treemap squares (System/Light/Dark, saved); Open/Close buttons; Go-to subfolder dropdown; clear-recent;
  depth control (default 3, renamed from "detail"); deepest-folder click; mouse tooltip.
  Layout lesson: only `horizontal_wrapped` wraps reliably — `right_to_left`/`with_main_wrap` ballooned
  the panel height, so bars are single wrapping rows (name/legend not hard right-anchored).
- **Last updated:** 2026-05-28.

## How to use / build
- GUI: double-click the exe, or `cargo run`. Drop an APK, **Open APK…**, or pick a **Recent**.
- Navigate: click a box → jump to that folder (any depth); **Back** / **Home**; **−/+** detail;
  **Go to** dropdown (reach tiny folders); breadcrumbs; hover for compressed/uncompressed/ratio;
  font-size slider in the bottom bar.
- Validation (debug console): `cargo run -- <apk>`.
- Screenshot (debug): `cargo run -- --screenshot <apk> <out.png> [navIdx...]`.
- Logos: `cargo run -- --logos` → `logo_a/b/c.png`.
- Release: `cargo build --release` (static CRT via `.cargo/config.toml`).

## Environment
- Project root: `D:\Personal\claude-backup\SqueezeSniffer`. OS: Windows 11; PowerShell.
- Rust: stable 1.95.0 (was 1.84.1; deps need ≥1.88).
- Sample APK: `test.apk` (1.62 GB). Note: `main.obb` (1.46 GB extracted OBB) + `src.zip` also sit in the folder — gitignored.
- repak source reference: `reference/repak/*.rs` (not compiled, gitignored).

## Source files
`main.rs` (CLI + eframe app), `scan.rs` (pipeline), `pak.rs` (ported index reader),
`model.rs` (tree + `initial_nav`), `ranged_reader.rs` (in-place window), `treemap.rs`
(squarify + draw + tooltip + legend), `config.rs` (recent files), `logo.rs` (icon/logos).

## M2 verification — test.apk
- 35,779 pak entries. Σ(compressed)=1,523,103,248 vs pak stored 1,528,752,337 → 0.37% overhead.
- Σ(uncompressed)=3,048,555,793 → 2.00x overall; per-file up to ~6.9x.

## Milestones — all complete
- [x] M1 Scaffold · [x] M2 Backend (verified) · [x] M3 Treemap (squarified, unit-tested)
- [x] M4 Interaction · [x] M5 Color/legend/banners · [x] M6 Recent files + release (static CRT)

## Feedback round 1 (2026-05-28) — applied
- **#1** click jumps to the **deepest folder** under the pointer (any depth), not one level.
- **#2** initial view = first folder with >1 subfolder (`model::initial_nav`). For `test.apk`
  the OBB root already branches (VehicleGame + Engine), so it stays at root there.
- **#5** label text color is luminance-based (light on dark cells, dark on light) — no more black-on-dark.
- **#6** tooltip is drawn at the mouse position and always shows when hovering a cell.
- **#8** font-size slider in the bottom bar controls treemap label size.
- **#9** tiny folders (e.g. Engine, a 1-px sliver) reachable via the **Go to** dropdown.
- **#4** three logo concepts (`logo_a/b/c.png`); variant A (treemap + magnifier) wired as the window icon.
- **#7** verified NOT a bug: uncompressed != compressed is correct. 1.0x cells are genuinely
  incompressible (movies, ASTC textures, shader bytecode); `.uexp/.uasset` show real ratios.
- **#3** superseded by #9 (Engine wasn't missing, just a tiny sliver).

## Git
- Local repo committed clean: **18 files**, commit by `kikprog@gmail.com`. `.git` ≈ 0.8 MB.
- Ignored: `*.apk`, `*.obb`, `*.zip`, `/target`, `/reference`, root `shot_*.png`/`logo_*.png`, recents.
- Remote `origin` = `https://github.com/kikprog/SqueezeSniffer.git`.
- Round 2 (2026-05-28): phone logo + window icon; default depth **3**; "detail" renamed "depth".
- Push via existing Git Credential Manager (`manager`); `gh` not used.

## Design decisions logged
- Option 2 (read compressed sizes from pak index + OBB dir; no extraction). No repak dep (ported reader). No UnrealPak.
- No worker thread (index-only analysis is sub-second). Release windowed; CLI prints in debug only. Static CRT. Role-based colors.

## Known limitations / optional future work
- Classic `.pak` only (no IoStore); unencrypted only; deflated-container fallback not implemented (bails clearly).
- No app icon file beyond the in-app window icon (logo PNGs exist; .ico not generated).
- Possible follow-ups: semantic asset-class colors, group `.uasset`+`.uexp`+`.ubulk` as one asset, filters/tagging, APK-vs-APK diff, IoStore support.

## Feedback round 3 (2026-05-28) — applied
- App name + version moved to the right of the top bar; "Home" is plain text (no tofu glyph).
- Open APK + Close buttons (switch/close APKs without restarting).
- Theme switch (System/Light/Dark, System default) next to the font slider; saved in config.
- Default depth lowered to 3 (less initial noise).
- Unit tests added (6 passing): build_tree, initial_nav, join_mount, human formatting.
- `.github/workflows/ci.yml` (build + test) and `release.yml` (tag `v*` → builds exe + GitHub Release).

## v2 roadmap (build one at a time; user review gates each step; start after current release is tested)
1. **Build-vs-build diff** — single map, ONE canonical layout sized by `max(Before, After)` (so positions never reshuffle and Swap is free). Delta = After − Before; unchanged = muted gray, grew = red, shrank = green, added = blue, removed = ghost outline; small noise threshold; "changes-only" + absolute/% toggles. Two **labeled pickers** (Before / After; drag-drop or pick). **Swap ⇄ is instant** — `max` is symmetric so the layout is unchanged; only colors flip + header updates; both parsed trees stay cached (no re-read). Header shows `Before → After` totals + net Δ and which build is bigger.
2. **Sibling grouping + ratio/filter** — group `.uasset`+`.uexp`+`.ubulk`+`.uptnl` into one logical asset; highlight high-ratio files; filter/search by ext/size/name.
3. **Polish** — embed the phone icon into the `.exe` (Explorer/taskbar), persist window size + last depth/theme, keyboard nav.
4. **CLI / headless report + size budget** — **LAST, lowest priority** (per user): CSV/JSON export + optional CI threshold fail.
- Format coverage (IoStore `.utoc/.ucas`, encrypted paks): deferred ("not sure yet"); revisit if packaging changes.

## Next action
- Create the private GitHub repo, then push (my non-interactive shell can't do GitHub browser auth — push from your session via `! git push -u origin main` or a GUI client).
- Then tag a version (`git tag v0.1.0 && git push origin v0.1.0`) to trigger the release workflow.
- v2: start with **diff mode** once the current release is tested & approved.
