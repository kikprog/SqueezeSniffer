# SqueezeSniffer — Progress / Resume Log

> **To resume work:** read `PLAN.md` (goal + decisions) and `ARCHITECTURE.md` (design), then
> the **Current status** + **Next action** below. This file is the source of truth for
> *where we are*. Keep it updated as milestones progress.

## Current status
- **v0.1.6 (2026-05-30)** — pak coverage + encryption. **V8A** support (per-entry compression index is
  `u8`, not `u32`; A/B distinction carried from footer detection) — versions V3–V11 now decode.
  **AES-256-ECB encrypted-index decryption** when a 32-byte key is supplied (index/FDI only, never asset
  data): typed `EncryptedNeedsKey` (no key) and `WrongKey` (decrypt+parse failed) errors; key via GUI
  prompt (re-keyable APK sources only — a `.sqize` can't be re-keyed), CLI `--key`/`--key-file`, or
  `$SS_AES_KEY`; `parse_aes_key` accepts hex or UE base64. Incomplete-scan integrity: a skipped encrypted
  pak sets `Analysis::needs_key` + a warning; report/budget/diff print warnings and budget/diff exit 1
  (refuse to certify) on an incomplete scan; `snapshot` persists `needs_key` and prints `(PARTIAL)`. New
  deps `aes` + `base64` (pure Rust). Reviewed (multi-agent /code-review high): 7 findings fixed + 4
  regressions caught and fixed. **Validated on real APKs** (encrypted decrypt + V8A) by the user.
  Deferred: index-hash verification (closes the rare wrong-key-that-still-parses; needs a real sample to
  pin the plaintext-vs-ciphertext span), IoStore `.utoc`. Merged `feat/v8a-aes-index` → main; tag `v0.1.6`.
- **v0.1.5 (2026-05-29)** — second (multi-agent) review pass + fixes. Hardened the untrusted-input
  path: bounded the `non_enc_count` pak allocation (was an unbounded `with_capacity` → OOM/abort),
  capped path-depth recursion in `build_tree`/`build_diff` (`MAX_PATH_DEPTH`, stops a crafted `.sqize`
  from stack-overflowing), saturating size sums everywhere, `RangedReader::new` validates the window
  against the real file size, overflow-safe diff deltas (`diff::signed_delta`), and `join_mount`
  strips `..`/`.` from entry paths too. **CLI gate integrity:** `parse_size` rejects negative/overflow,
  `budget` requires ≥1 limit and validates `--max-type` categories, unknown/misspelled flags error,
  `--fail-over` compares as u64. **UX:** the **depth control now caps at the tree's real nesting depth**
  (single + diff) instead of a hardcoded 14, and clamps the stored value on load; `initial_nav` keeps
  loose sibling files visible; tooltips clamp/clip to the panel; `SS_DEPTH`/`SS_MIN` clamped to UI ranges.
  **Tooling:** CI now builds+tests on Windows/Linux/macOS with a `clippy -D warnings` gate and `--locked`;
  release build uses `--locked`; `.deb` ships the LICENSE. clippy 19→0 warnings. Docs refreshed
  (ARCHITECTURE module layout + color legend, PLAN diff/`repak` notes, README size/`*.obb.png` wording).
- **v0.1.4 released (2026-05-29)** — review-pass hardening on top of v0.1.3 (which added `.sqize`
  snapshots, right-click copy, in-app About, GPL-3.0): bounded pak index allocations to the stream
  length, faster search (precomputed match-set) + debounced min-size slider, **grouping extended to
  diff mode** (toggle), a **depth control in diff mode**, and the CLI moved to its own `cli` module.
  Multi-platform GitHub Release (Windows x64/ARM64, Linux x64 + `.deb`, macOS Intel/ARM), all CI green.
  Repo `github.com/kikprog/SqueezeSniffer` (private); history squashed to a clean initial commit;
  releases cut on a `v*` tag (bump `Cargo.toml` + tag, or `cargo release patch`).
- **Post-v1 feature roadmap (step numbers, NOT app versions): diff ✅, grouping + filters ✅, CLI ✅** — all on `main`. App version stays small: **v0.1.4** released (current).
- **Final artifact:** `target/release/squeezesniffer.exe` — ~**4.6 MB**, static MSVC CRT (no engine/DLLs),
  `logo.png` embedded as window + exe icon. `zip` trimmed to deflate-only (no C deps → ARM64 cross builds work).
- **In-app release badge:** green ✓ up-to-date / yellow ↑ update / gray • unknown-or-private (drawn, not glyphs);
  re-checks GitHub latest release on a 10s/30s/60s/10m/2h backoff (curl on a background thread).
- **Last updated:** 2026-05-29.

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
`main.rs` (eframe app + thin CLI dispatch), `cli.rs` (report/budget/diff/snapshot/pack/logos/summary),
`scan.rs` (pipeline + `.sqize` snapshots), `pak.rs` (ported index reader), `model.rs`
(tree, `initial_nav`, `group_assets`, `group_files`, `filter_tree`, `node_category`), `diff.rs`
(build-vs-build union), `report.rs` (report/budget/diff builders), `ranged_reader.rs` (in-place window),
`treemap.rs` (squarify + draw + tooltips + legend + diff render), `config.rs` (recent files), `logo.rs`.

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

## Post-v1 feature roadmap (step numbers below are NOT app versions; the app stays v0.1.x)
1. **Build-vs-build diff** — ✅ done (step 1). Single `max(Before,After)` layout (positions never reshuffle, Swap is instant), per-asset deltas (grew/shrank/added/removed), changes-only + %/absolute toggles, two labeled pickers, header shows totals + net Δ.
2. **Sibling grouping + filters** — ✅ done (step 2). Group `.uasset`/`.uexp`/`.ubulk`/`.uptnl` per asset (on by default, toggle, dominant-part color, breakdown tooltip). Filters: **name search** (case-insensitive, separator-tolerant tokens, dims non-matches + auto-expands matched branches past the depth limit), **legend type toggle**, **min-size slider**. Bottom bar split into two rows. ("Color by compression ratio" was offered but not chosen — easy to add.)
3. **Polish** — exe icon ✅, theme persist ✅. Per user (2026-05-29): keyboard nav **dropped** (low ROI vs the cost of making shortcuts discoverable); filter persistence **dropped**; window size/pos is **optional** and only with a safe fallback (restore size clamped to a minimum; restore position only if it lands on a connected monitor, else center the primary display).
4. **CLI / headless report + size budget** — ✅ done (step 4, brought forward). `report` (totals, by-type, top assets), `budget` (`--max`, repeatable `--max-type cat=SIZE`; exit 1 on overage for CI), `diff` (`--fail-over SIZE`). Human table + JSON sidecar (`--json` overrides path); size parsing (`50MB`/`1.5GB`/raw bytes). Windows GUI-subsystem binary re-attaches to the parent console so CLI output shows in a terminal (no-op when redirected/double-clicked).
- Format coverage: encrypted classic pak ✅ (key-supplied, v0.1.6); IoStore `.utoc/.ucas` still deferred.

## Next action
- v0.1.6 shipped (V8A + AES encrypted-index decryption). Optional remaining: IoStore (`.utoc/.ucas`);
  index-hash verification (closes the rare wrong-key-that-still-parses; needs a real encrypted sample to
  pin the hashed-span semantics); "color by compression ratio" filter; window size/pos with a safe
  fallback. Optional code-quality follow-ups deferred from review: single-source category/color table,
  tree-walk / `current_node` / toolbar de-duplication, per-frame search-set caching, config `%APPDATA%`
  fallback. (Private, never in-repo: the lib.so AES-key extractor.)
- Cut a release with `cargo release patch` (bumps `Cargo.toml`, commits, tags `vX.Y.Z`, pushes → the
  multi-platform Release workflow).
