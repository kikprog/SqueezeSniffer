#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod diff;
mod logo;
mod model;
mod pak;
mod ranged_reader;
mod report;
mod scan;
mod treemap;

use eframe::egui;

const DIFF_THRESHOLD: u64 = 16 * 1024; // deltas under this count as "unchanged"
const RELEASES_URL: &str = "https://github.com/kikprog/SqueezeSniffer/releases";

#[derive(Clone)]
enum VersionStatus {
    Checking,
    Latest,
    Update(String),
    Unknown,
}

fn parse_ver(s: &str) -> Vec<u64> {
    s.trim()
        .trim_start_matches('v')
        .split('.')
        .map(|seg| seg.chars().take_while(|c| c.is_ascii_digit()).collect::<String>())
        .filter_map(|d| d.parse::<u64>().ok())
        .collect()
}

fn fetch_latest_tag() -> Option<String> {
    let mut cmd = std::process::Command::new("curl");
    cmd.args([
        "-sSL",
        "--max-time",
        "6",
        "-H",
        "Accept: application/vnd.github+json",
        "-H",
        "User-Agent: SqueezeSniffer",
        "https://api.github.com/repos/kikprog/SqueezeSniffer/releases/latest",
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flash from the GUI app
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    json.get("tag_name")?.as_str().map(|s| s.to_string())
}

fn check_latest() -> VersionStatus {
    match fetch_latest_tag() {
        Some(tag) => {
            let cur = parse_ver(env!("CARGO_PKG_VERSION"));
            let latest = parse_ver(&tag);
            if latest.is_empty() {
                VersionStatus::Unknown
            } else if latest > cur {
                VersionStatus::Update(tag)
            } else {
                VersionStatus::Latest
            }
        }
        None => VersionStatus::Unknown,
    }
}

/// The release binary is a GUI-subsystem app (no console flash), so when run as a CLI from an
/// existing terminal its stdout is not connected. Re-attach to the parent console for the
/// headless commands. No-op when stdout is already redirected (pipe/file, e.g. CI) or when there
/// is no parent console (double-clicked).
#[cfg(windows)]
fn attach_parent_console() {
    use std::os::raw::c_void;
    type Handle = *mut c_void;
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6; // -10
    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5; // -11
    const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // -12
    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_RW: u32 = 0x0000_0003;
    const OPEN_EXISTING: u32 = 3;
    extern "system" {
        fn GetStdHandle(which: u32) -> Handle;
        fn SetStdHandle(which: u32, h: Handle) -> i32;
        fn AttachConsole(pid: u32) -> i32;
        fn CreateFileW(name: *const u16, access: u32, share: u32, sec: *mut c_void, disp: u32, flags: u32, template: Handle) -> Handle;
    }
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    unsafe {
        let invalid = usize::MAX as Handle;
        let existing = GetStdHandle(STD_OUTPUT_HANDLE);
        if !existing.is_null() && existing != invalid {
            return; // already connected (terminal or redirected) - leave it alone
        }
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return; // no parent console (double-clicked)
        }
        let out = wide("CONOUT$");
        let h = CreateFileW(out.as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_RW, std::ptr::null_mut(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if !h.is_null() && h != invalid {
            SetStdHandle(STD_OUTPUT_HANDLE, h);
            SetStdHandle(STD_ERROR_HANDLE, h);
        }
        let inp = wide("CONIN$");
        let hi = CreateFileW(inp.as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_RW, std::ptr::null_mut(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if !hi.is_null() && hi != invalid {
            SetStdHandle(STD_INPUT_HANDLE, hi);
        }
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(windows)]
    {
        let console_cmd = matches!(args.get(1).map(|s| s.as_str()), Some("--pack") | Some("--logos"))
            || args.get(1).map_or(false, |s| !s.starts_with("--"));
        if console_cmd {
            attach_parent_console();
        }
    }
    match args.get(1).map(|s| s.as_str()) {
        Some("--logos") => {
            for (v, name) in [(0u8, "logo_a.png"), (1, "logo_b.png"), (2, "logo_c.png")] {
                logo::variant(v, 256).save(name)?;
                println!("wrote {name}");
            }
            logo::phone(256).save("logo_d.png")?;
            println!("wrote logo_d.png");
        }
        Some("--pack") => {
            // Build a zip from a TSV spec: "STORE|DEFLATE<TAB>entryName<TAB>sourcePath" per line.
            // Used by tools/make_demo_apks.ps1 to produce truly STORED entries (.NET can't).
            let spec = args.get(2).ok_or_else(|| anyhow::anyhow!("usage: --pack <spec.tsv> <out.zip>"))?;
            let out = args.get(3).ok_or_else(|| anyhow::anyhow!("usage: --pack <spec.tsv> <out.zip>"))?;
            pack_zip(spec, out)?;
        }
        Some("--screenshot") => {
            let apk = args.get(2).ok_or_else(|| anyhow::anyhow!("usage: --screenshot <apk> <out.png> [navIdx...]"))?;
            let out = args.get(3).ok_or_else(|| anyhow::anyhow!("usage: --screenshot <apk> <out.png> [navIdx...]"))?;
            let nav: Vec<usize> = args.iter().skip(4).filter_map(|s| s.parse().ok()).collect();
            let analysis = scan::analyze(apk)?;
            run_gui(Some(analysis), Some(out.clone()), nav).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        Some("--screenshot-diff") => {
            // Demo: synthesize a perturbed "before" from one APK so diff colors can be verified.
            let apk = args.get(2).ok_or_else(|| anyhow::anyhow!("usage: --screenshot-diff <apk> <out.png>"))?;
            let out = args.get(3).ok_or_else(|| anyhow::anyhow!("usage: --screenshot-diff <apk> <out.png>"))?;
            let after = scan::analyze(apk)?;
            let after_files = after.files;
            let mut before_files = Vec::new();
            for (i, f) in after_files.iter().enumerate() {
                match i % 9 {
                    0 => {} // dropped from before => "added" in after
                    1 => before_files.push(model::FileEntry { path: f.path.clone(), compressed: f.compressed * 7 / 4, uncompressed: f.uncompressed }), // shrank
                    2 => before_files.push(model::FileEntry { path: f.path.clone(), compressed: f.compressed / 2, uncompressed: f.uncompressed }), // grew
                    _ => before_files.push(f.clone()),
                }
            }
            before_files.push(model::FileEntry { path: "VehicleGame/Content/OldStuff/removed_a.uexp".into(), compressed: 40_000_000, uncompressed: 40_000_000 });
            before_files.push(model::FileEntry { path: "VehicleGame/Content/OldStuff/removed_b.ubulk".into(), compressed: 12_000_000, uncompressed: 12_000_000 });
            let dv = DiffView::build("before (demo)".into(), before_files, file_name(apk), after_files);
            run_gui_diff(dv, Some(out.clone())).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        Some("--screenshot-compare") => {
            let a = args.get(2).ok_or_else(|| anyhow::anyhow!("usage: --screenshot-compare <before.apk> <after.apk> <out.png>"))?;
            let b = args.get(3).ok_or_else(|| anyhow::anyhow!("usage: --screenshot-compare <before.apk> <after.apk> <out.png>"))?;
            let out = args.get(4).ok_or_else(|| anyhow::anyhow!("usage: --screenshot-compare <before.apk> <after.apk> <out.png>"))?;
            let before = scan::analyze(a)?;
            let after = scan::analyze(b)?;
            let dv = DiffView::build(file_name(a), before.files, file_name(b), after.files);
            run_gui_diff(dv, Some(out.clone())).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        Some("--screenshot-start") => {
            let out = args.get(2).ok_or_else(|| anyhow::anyhow!("usage: --screenshot-start <out.png>"))?;
            run_gui(None, Some(out.clone()), Vec::new()).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        Some("report") => {
            let apk = args.get(2).ok_or_else(|| anyhow::anyhow!("usage: report <apk> [--top N] [--json <path>]"))?;
            let top = flag_value(&args, "--top").and_then(|v| v.parse().ok()).unwrap_or(20);
            let a = scan::analyze(apk)?;
            let r = report::build_report(&file_name(apk), &a.files, top);
            report::print_report(&r);
            let path = flag_value(&args, "--json").unwrap_or_else(|| default_json(apk, "report"));
            std::fs::write(&path, serde_json::to_string_pretty(&r)?)?;
            println!("\nwrote {path}");
        }
        Some("budget") => {
            let apk = args
                .get(2)
                .ok_or_else(|| anyhow::anyhow!("usage: budget <apk> --max <SIZE> [--max-type <type>=<SIZE> ...]"))?;
            let max_total = match flag_value(&args, "--max") {
                Some(v) => Some(report::parse_size(&v).ok_or_else(|| anyhow::anyhow!("bad --max value: {v}"))?),
                None => None,
            };
            let mut max_type = Vec::new();
            for spec in flag_values(&args, "--max-type") {
                let (cat, size) = spec
                    .split_once('=')
                    .ok_or_else(|| anyhow::anyhow!("--max-type expects <type>=<SIZE>, got '{spec}'"))?;
                let sz = report::parse_size(size).ok_or_else(|| anyhow::anyhow!("bad size in --max-type: {size}"))?;
                max_type.push((cat.to_string(), sz));
            }
            let a = scan::analyze(apk)?;
            let r = report::build_report(&file_name(apk), &a.files, 20);
            report::print_report(&r);
            let path = flag_value(&args, "--json").unwrap_or_else(|| default_json(apk, "budget"));
            std::fs::write(&path, serde_json::to_string_pretty(&r)?)?;
            println!("\nwrote {path}");
            let violations = report::check_budget(&r, &report::Budget { max_total, max_type });
            if violations.is_empty() {
                println!("budget OK");
            } else {
                for v in &violations {
                    eprintln!("OVER BUDGET: {v}");
                }
                std::process::exit(1);
            }
        }
        Some("diff") => {
            let before = args
                .get(2)
                .ok_or_else(|| anyhow::anyhow!("usage: diff <before.apk> <after.apk> [--fail-over <SIZE>] [--top N]"))?;
            let after = args
                .get(3)
                .ok_or_else(|| anyhow::anyhow!("usage: diff <before.apk> <after.apk> [--fail-over <SIZE>] [--top N]"))?;
            let top = flag_value(&args, "--top").and_then(|v| v.parse().ok()).unwrap_or(15);
            let ba = scan::analyze(before)?;
            let aa = scan::analyze(after)?;
            let dr = report::build_diff_report(&file_name(before), &ba.files, &file_name(after), &aa.files, top);
            report::print_diff_report(&dr);
            let path = flag_value(&args, "--json").unwrap_or_else(|| format!("{}_vs_{}.diff.json", stem(before), stem(after)));
            std::fs::write(&path, serde_json::to_string_pretty(&dr)?)?;
            println!("\nwrote {path}");
            if let Some(v) = flag_value(&args, "--fail-over") {
                let limit = report::parse_size(&v).ok_or_else(|| anyhow::anyhow!("bad --fail-over value: {v}"))?;
                if dr.net_delta > limit as i64 {
                    eprintln!("FAIL: net growth {} exceeds --fail-over {v}", treemap::human(dr.net_delta.max(0) as u64));
                    std::process::exit(1);
                }
            }
        }
        Some("snapshot") => {
            let apk = args.get(2).ok_or_else(|| anyhow::anyhow!("usage: snapshot <apk> [out.sqize]"))?;
            let out = args.get(3).cloned().unwrap_or_else(|| format!("{}.sqize", stem(apk)));
            let a = scan::analyze(apk)?;
            scan::save_snapshot(&a, &out)?;
            let sz = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
            println!("wrote {out}  ({} files, {sz} bytes)", a.files.len());
        }
        Some(path) => {
            let a = scan::analyze(path)?;
            print_summary(&a);
        }
        None => {
            run_gui(None, None, Vec::new()).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
    }
    Ok(())
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn flag_values(args: &[String], name: &str) -> Vec<String> {
    args.iter()
        .enumerate()
        .filter(|(_, a)| a.as_str() == name)
        .filter_map(|(i, _)| args.get(i + 1).cloned())
        .collect()
}

fn stem(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "out".into())
}

fn default_json(apk: &str, kind: &str) -> String {
    format!("{}.{}.json", stem(apk), kind)
}

// ---------- CLI summary ----------

fn print_summary(a: &scan::Analysis) {
    println!("APK: {} ({} bytes)", a.apk_path, fmt(a.apk_size));
    println!("OBB: {} ({} bytes, stored)", a.obb_name, fmt(a.obb_size));
    println!("Paks: {} (v{}, total stored {} bytes)", a.pak_count, a.pak_version.map(|v| v.to_string()).unwrap_or_else(|| "?".into()), fmt(a.pak_total_stored));
    println!("Pak entries: {}  compressed sum = {}  uncompressed sum = {}", a.pak_entry_count, fmt(a.pak_compressed_sum), fmt(a.pak_uncompressed_sum));
    println!("Loose files: {}  compressed sum = {}", a.loose_count, fmt(a.loose_compressed_sum));
    let diff = a.pak_total_stored as i64 - a.pak_compressed_sum as i64;
    println!("CHECK pak stored {} vs sum(entry compressed) {} -> diff {} bytes", fmt(a.pak_total_stored), fmt(a.pak_compressed_sum), diff);
    println!("Grand total compressed = {} (tree root = {})", fmt(a.pak_compressed_sum + a.loose_compressed_sum), fmt(a.root.compressed));
    for w in &a.warnings {
        println!("WARN: {w}");
    }
    println!("\nTop {} entries by compressed size:", a.top.len());
    for (p, c, u) in &a.top {
        println!("  {:>15}  ({:>5.1}x)  {}", fmt(*c), *u as f64 / (*c).max(1) as f64, p);
    }
}

fn fmt(n: u64) -> String {
    let s = n.to_string();
    let len = s.len();
    let mut out = String::with_capacity(len + len / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

// ---------- GUI ----------

fn native_options(is_screenshot: bool) -> eframe::NativeOptions {
    let size = if is_screenshot {
        let w = std::env::var("SS_W").ok().and_then(|v| v.parse().ok()).unwrap_or(1400.0);
        let h = std::env::var("SS_H").ok().and_then(|v| v.parse().ok()).unwrap_or(900.0);
        [w, h]
    } else {
        [1200.0, 800.0]
    };
    let icon = {
        let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/icon64.png"));
        match image::load_from_memory(bytes) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                egui::IconData { rgba: rgba.into_raw(), width: w, height: h }
            }
            Err(_) => egui::IconData { rgba: vec![0, 0, 0, 0], width: 1, height: 1 },
        }
    };
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SqueezeSniffer")
            .with_inner_size(size)
            .with_icon(std::sync::Arc::new(icon)),
        ..Default::default()
    }
}

fn run_gui(analysis: Option<scan::Analysis>, screenshot: Option<String>, nav: Vec<usize>) -> eframe::Result<()> {
    let opts = native_options(screenshot.is_some());
    eframe::run_native(
        "SqueezeSniffer",
        opts,
        Box::new(move |_cc| Ok(Box::new(SqueezeApp::new(analysis, screenshot, nav)))),
    )
}

fn run_gui_diff(dv: DiffView, screenshot: Option<String>) -> eframe::Result<()> {
    let opts = native_options(screenshot.is_some());
    eframe::run_native(
        "SqueezeSniffer",
        opts,
        Box::new(move |_cc| Ok(Box::new(SqueezeApp::new_diff(dv, screenshot)))),
    )
}

struct DiffView {
    before_files: Vec<model::FileEntry>,
    after_files: Vec<model::FileEntry>,
    before_label: String,
    after_label: String,
    tree: diff::DiffNode,
    nav: Vec<usize>,
    changes_only: bool,
    percent: bool,
    group: bool,
}

impl DiffView {
    fn build(before_label: String, before_files: Vec<model::FileEntry>, after_label: String, after_files: Vec<model::FileEntry>) -> Self {
        let group = true;
        let tree = Self::make_tree(group, &before_files, &after_files);
        Self { before_files, after_files, before_label, after_label, tree, nav: Vec::new(), changes_only: false, percent: false, group }
    }
    fn make_tree(group: bool, before: &[model::FileEntry], after: &[model::FileEntry]) -> diff::DiffNode {
        if group {
            diff::build_diff("OBB", &model::group_files("OBB", before), &model::group_files("OBB", after))
        } else {
            diff::build_diff("OBB", before, after)
        }
    }
    fn rebuild(&mut self) {
        self.tree = Self::make_tree(self.group, &self.before_files, &self.after_files);
    }
    fn swap(&mut self) {
        std::mem::swap(&mut self.before_files, &mut self.after_files);
        std::mem::swap(&mut self.before_label, &mut self.after_label);
        self.rebuild();
    }
}

struct SqueezeApp {
    analysis: Option<scan::Analysis>,
    diff: Option<DiffView>,
    nav: Vec<usize>,
    max_depth: usize,
    font_size: f32,
    error: Option<String>,
    screenshot: Option<ScreenshotJob>,
    config: config::Config,
    version_status: std::sync::Arc<std::sync::Mutex<VersionStatus>>,
    version_checked: bool,
    group_siblings: bool,
    display_root: model::Node,
    search: String,
    hidden: std::collections::HashSet<String>,
    min_kb: u64,
    menu_target: Option<(String, String)>, // (name without extension, in-APK path) for the right-click menu
    show_about: bool,
}

struct ScreenshotJob {
    out: String,
    frame: u32,
    requested: bool,
}

impl SqueezeApp {
    fn new(analysis: Option<scan::Analysis>, screenshot: Option<String>, nav: Vec<usize>) -> Self {
        Self::common(analysis, None, nav, screenshot)
    }

    fn new_diff(dv: DiffView, screenshot: Option<String>) -> Self {
        Self::common(None, Some(dv), Vec::new(), screenshot)
    }

    fn common(analysis: Option<scan::Analysis>, diff: Option<DiffView>, nav: Vec<usize>, screenshot: Option<String>) -> Self {
        let mut config = config::load();
        if let Ok(t) = std::env::var("SS_THEME") {
            config.theme = t;
        }
        let max_depth = std::env::var("SS_DEPTH").ok().and_then(|d| d.parse().ok()).unwrap_or(3);
        let group_siblings = true;
        let search = std::env::var("SS_SEARCH").unwrap_or_default();
        let min_kb: u64 = std::env::var("SS_MIN").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
        let hidden: std::collections::HashSet<String> = std::env::var("SS_HIDE")
            .map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect())
            .unwrap_or_default();
        let display_root = match &analysis {
            Some(a) => {
                let grouped = if group_siblings { model::group_assets(&a.root) } else { a.root.clone() };
                if hidden.is_empty() && min_kb == 0 {
                    grouped
                } else {
                    model::filter_tree(&grouped, &hidden, min_kb * 1024).unwrap_or_default()
                }
            }
            None => model::Node::default(),
        };
        let nav = if nav.is_empty() { model::initial_nav(&display_root) } else { nav };
        let forced = std::env::var("SS_STATUS").ok();
        let version_status = std::sync::Arc::new(std::sync::Mutex::new(match forced.as_deref() {
            Some("latest") => VersionStatus::Latest,
            Some("update") => VersionStatus::Update("v9.9.9".to_string()),
            Some("unknown") => VersionStatus::Unknown,
            _ => VersionStatus::Checking,
        }));
        Self {
            analysis,
            diff,
            nav,
            max_depth,
            font_size: 11.0,
            error: None,
            screenshot: screenshot.map(|out| ScreenshotJob { out, frame: 0, requested: false }),
            config,
            version_status,
            version_checked: forced.is_some(),
            group_siblings,
            display_root,
            search,
            hidden,
            min_kb,
            menu_target: None,
            show_about: std::env::var("SS_ABOUT").is_ok(),
        }
    }

    fn rebuild_view(&mut self) {
        if let Some(a) = &self.analysis {
            let grouped = if self.group_siblings {
                model::group_assets(&a.root)
            } else {
                a.root.clone()
            };
            self.display_root = if self.hidden.is_empty() && self.min_kb == 0 {
                grouped
            } else {
                model::filter_tree(&grouped, &self.hidden, self.min_kb * 1024).unwrap_or_default()
            };
            self.nav = model::initial_nav(&self.display_root);
        }
    }

    fn open(&mut self, path: &str) {
        match scan::analyze(path) {
            Ok(a) => {
                self.analysis = Some(a);
                self.diff = None;
                self.error = None;
                self.rebuild_view();
                config::add_recent(&mut self.config, path);
                config::save(&self.config);
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }

    fn compare(&mut self) {
        let bp = rfd::FileDialog::new().add_filter("APK or snapshot", &["apk", "sqize"]).set_title("Pick BEFORE (baseline) APK").pick_file();
        let Some(bp) = bp else { return };
        let ap = rfd::FileDialog::new().add_filter("APK or snapshot", &["apk", "sqize"]).set_title("Pick AFTER (new) APK").pick_file();
        let Some(ap) = ap else { return };
        let bps = bp.to_string_lossy().to_string();
        let aps = ap.to_string_lossy().to_string();
        match (scan::analyze(&bps), scan::analyze(&aps)) {
            (Ok(b), Ok(a)) => {
                self.diff = Some(DiffView::build(file_name(&bps), b.files, file_name(&aps), a.files));
                self.analysis = None;
                self.error = None;
            }
            (Err(e), _) | (_, Err(e)) => self.error = Some(format!("{e:#}")),
        }
    }

    fn save_sqize(&mut self) {
        let Some(a) = self.analysis.as_ref() else { return };
        let stem = std::path::Path::new(&a.apk_path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "snapshot".to_string());
        let picked = rfd::FileDialog::new()
            .add_filter("SqueezeSniffer snapshot", &["sqize"])
            .set_file_name(format!("{stem}.sqize"))
            .save_file();
        let Some(p) = picked else { return };
        let result = scan::save_snapshot(a, &p.to_string_lossy());
        if let Err(e) = result {
            self.error = Some(format!("save .sqize: {e:#}"));
        }
    }
}

fn current_node<'a>(root: &'a model::Node, nav: &[usize]) -> &'a model::Node {
    let mut n = root;
    for &i in nav {
        match n.children.get(i) {
            Some(c) => n = c,
            None => break,
        }
    }
    n
}

fn current_diff_node<'a>(root: &'a diff::DiffNode, nav: &[usize]) -> &'a diff::DiffNode {
    let mut n = root;
    for &i in nav {
        match n.children.get(i) {
            Some(c) => n = c,
            None => break,
        }
    }
    n
}

fn apply_theme(ctx: &egui::Context, theme: &str) -> bool {
    let dark = match theme {
        "light" => false,
        "dark" => true,
        _ => !matches!(ctx.input(|i| i.raw.system_theme), Some(egui::Theme::Light)),
    };
    ctx.set_visuals(if dark { egui::Visuals::dark() } else { egui::Visuals::light() });
    dark
}

fn theme_label(t: &str) -> &'static str {
    match t {
        "light" => "Light",
        "dark" => "Dark",
        _ => "System",
    }
}

fn pick_apk() -> Option<String> {
    rfd::FileDialog::new().add_filter("APK or snapshot", &["apk", "sqize"]).pick_file().map(|p| p.to_string_lossy().to_string())
}

fn file_name(path: &str) -> String {
    std::path::Path::new(path).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string())
}

fn name_no_ext(name: &str) -> String {
    name.rsplit_once('.').map(|(stem, _)| stem.to_string()).unwrap_or_else(|| name.to_string())
}

fn version_label(ui: &mut egui::Ui, status: &VersionStatus) {
    let text = egui::RichText::new(concat!("SqueezeSniffer  v", env!("CARGO_PKG_VERSION"))).strong();
    let resp = ui
        .add(egui::Label::new(text).selectable(false).sense(egui::Sense::click()))
        .on_hover_text("Open releases page")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(RELEASES_URL));
    }
    enum Mark {
        Check,
        Arrow,
        Dot,
    }
    let cur = env!("CARGO_PKG_VERSION");
    let (color, mark, tip): (egui::Color32, Mark, String) = match status {
        VersionStatus::Checking => (egui::Color32::from_gray(150), Mark::Dot, "Checking for updates\u{2026}".to_string()),
        VersionStatus::Latest => (egui::Color32::from_rgb(70, 195, 110), Mark::Check, format!("Up to date (latest release, v{cur})")),
        VersionStatus::Update(v) => (egui::Color32::from_rgb(230, 185, 50), Mark::Arrow, format!("Update available: {v} (you have v{cur})")),
        VersionStatus::Unknown => (egui::Color32::from_gray(120), Mark::Dot, "Couldn't check for updates (offline, or repo still private)".to_string()),
    };
    let h = 15.0_f32;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(h + 2.0, h), egui::Sense::hover());
    let painter = ui.painter();
    let c = rect.center();
    let r = h * 0.5;
    painter.circle_filled(c, r, color);
    let stroke = egui::Stroke::new((h * 0.11).max(1.5), egui::Color32::WHITE);
    match mark {
        Mark::Check => {
            let p1 = c + egui::vec2(-r * 0.45, r * 0.02);
            let p2 = c + egui::vec2(-r * 0.10, r * 0.38);
            let p3 = c + egui::vec2(r * 0.50, -r * 0.42);
            painter.line_segment([p1, p2], stroke);
            painter.line_segment([p2, p3], stroke);
        }
        Mark::Arrow => {
            let top = c + egui::vec2(0.0, -r * 0.5);
            painter.line_segment([c + egui::vec2(0.0, r * 0.5), top], stroke);
            painter.line_segment([top, c + egui::vec2(-r * 0.42, -r * 0.05)], stroke);
            painter.line_segment([top, c + egui::vec2(r * 0.42, -r * 0.05)], stroke);
        }
        Mark::Dot => {
            painter.circle_filled(c, r * 0.34, egui::Color32::WHITE);
        }
    }
    resp.on_hover_text(tip);
}

fn human_delta(d: i64) -> String {
    if d > 0 {
        format!("+{}", treemap::human(d as u64))
    } else if d < 0 {
        format!("-{}", treemap::human((-d) as u64))
    } else {
        "=".to_string()
    }
}

fn theme_combo(ui: &mut egui::Ui, config: &mut config::Config) {
    ui.label("Theme");
    egui::ComboBox::from_id_salt("theme")
        .selected_text(theme_label(&config.theme))
        .show_ui(ui, |ui| {
            for (val, label) in [("system", "System"), ("light", "Light"), ("dark", "Dark")] {
                let selected = config.theme == val || (config.theme.is_empty() && val == "system");
                if ui.selectable_label(selected, label).clicked() {
                    config.theme = val.to_string();
                    config::save(config);
                }
            }
        });
}

impl eframe::App for SqueezeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dark = apply_theme(ctx, &self.config.theme);
        if !self.version_checked {
            self.version_checked = true;
            let st = self.version_status.clone();
            let ctx2 = ctx.clone();
            std::thread::spawn(move || {
                // Check at launch, then re-check after 10s, 30s, 60s, 10min, 2h, then every 2h,
                // so a release published mid-session is noticed. Stop once an update is found.
                let delays = [
                    std::time::Duration::from_secs(10),
                    std::time::Duration::from_secs(30),
                    std::time::Duration::from_secs(60),
                    std::time::Duration::from_secs(10 * 60),
                    std::time::Duration::from_secs(2 * 60 * 60),
                ];
                let mut i = 0usize;
                loop {
                    let r = check_latest();
                    let found_update = matches!(r, VersionStatus::Update(_));
                    if let Ok(mut g) = st.lock() {
                        *g = r;
                    }
                    ctx2.request_repaint();
                    if found_update {
                        break;
                    }
                    std::thread::sleep(delays[i.min(delays.len() - 1)]);
                    i += 1;
                }
            });
        }
        if self.diff.is_some() {
            self.show_diff(ctx, dark);
        } else {
            self.show_single(ctx, dark);
        }
        egui::Window::new("About SqueezeSniffer")
            .collapsible(false)
            .resizable(false)
            .open(&mut self.show_about)
            .show(ctx, |ui| {
                ui.heading(concat!("SqueezeSniffer  v", env!("CARGO_PKG_VERSION")));
                ui.label("Treemap analyzer for Unreal Engine game APKs - true compressed footprint.");
                ui.add_space(8.0);
                ui.label("Copyright (C) 2026 kikprog");
                ui.horizontal(|ui| {
                    ui.label("License:");
                    ui.hyperlink_to("GPL-3.0-or-later", "https://www.gnu.org/licenses/gpl-3.0.html");
                });
                ui.hyperlink_to("Source & releases on GitHub", "https://github.com/kikprog/SqueezeSniffer");
                ui.add_space(8.0);
                ui.separator();
                ui.label("Pak reader ported from trumank/repak (MIT / Apache-2.0).");
                ui.label("Built with egui / eframe.");
                ui.label("Full third-party notices: THIRD-PARTY-NOTICES.md");
            });
        self.drive_screenshot(ctx);
    }
}

impl SqueezeApp {
    fn show_single(&mut self, ctx: &egui::Context, dark: bool) {
        let vstatus = self.version_status.lock().map(|g| g.clone()).unwrap_or(VersionStatus::Unknown);
        let mut open_path: Option<String> = None;
        let mut do_close = false;
        let mut do_save = false;
        let mut do_compare = false;
        let mut clear_recent = false;
        let mut go_home = false;
        let mut go_back = false;
        let mut goto: Option<usize> = None;
        let mut dropdown_pick: Option<usize> = None;
        let mut drill_path: Option<Vec<usize>> = None;
        let mut group_siblings = self.group_siblings;
        let mut search = self.search.clone();
        let mut min_committed = false;
        let mut toggle_cat: Option<String> = None;
        let mut open_about = false;
        let in_shot = self.screenshot.is_some();

        ctx.input(|i| {
            if let Some(p) = i.raw.dropped_files.iter().find_map(|f| f.path.clone()) {
                open_path = Some(p.to_string_lossy().to_string());
            }
        });

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Open APK\u{2026}").clicked() {
                    open_path = pick_apk();
                }
                if ui.button("Compare\u{2026}").clicked() {
                    do_compare = true;
                }
                if self.analysis.is_some() {
                    if ui.button("Close").clicked() {
                        do_close = true;
                    }
                    if ui.button("Save .sqize").on_hover_text("Save this analysis as a small snapshot, to diff later without keeping the APK").clicked() {
                        do_save = true;
                    }
                    ui.separator();
                    if ui.button("Home").clicked() {
                        go_home = true;
                    }
                    if ui.add_enabled(!self.nav.is_empty(), egui::Button::new("Back")).clicked() {
                        go_back = true;
                    }
                    ui.separator();
                    if ui.add(egui::Button::new("-").min_size(egui::vec2(32.0, 26.0))).on_hover_text("less depth").clicked() {
                        self.max_depth = self.max_depth.saturating_sub(1).max(1);
                    }
                    ui.add_sized([62.0, 26.0], egui::Label::new(format!("depth {}", self.max_depth)));
                    if ui.add(egui::Button::new("+").min_size(egui::vec2(32.0, 26.0))).on_hover_text("more depth").clicked() {
                        self.max_depth = (self.max_depth + 1).min(14);
                    }
                    ui.separator();
                    egui::ComboBox::from_id_salt("goto").selected_text("Go to\u{2026}").show_ui(ui, |ui| {
                        let node = current_node(&self.display_root, &self.nav);
                        let mut any = false;
                        for (i, c) in node.children.iter().enumerate() {
                            if c.is_dir {
                                any = true;
                                if ui.selectable_label(false, format!("{}  ({})", c.name, treemap::human(c.compressed))).clicked() {
                                    dropdown_pick = Some(i);
                                }
                            }
                        }
                        if !any {
                            ui.label("(no subfolders)");
                        }
                    });
                    ui.separator();
                    if ui.button("OBB").clicked() {
                        go_home = true;
                    }
                    let mut n = &self.display_root;
                    for (depth_i, &idx) in self.nav.iter().enumerate() {
                        if let Some(c) = n.children.get(idx) {
                            ui.label("/");
                            if ui.button(&c.name).clicked() {
                                goto = Some(depth_i + 1);
                            }
                            n = c;
                        }
                    }
                }
                ui.separator();
                version_label(ui, &vstatus);
                if ui.small_button("About").clicked() {
                    open_about = true;
                }
            });
        });

        if self.analysis.is_some() {
            egui::TopBottomPanel::bottom("legend").show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut group_siblings, "Group assets")
                        .on_hover_text("Merge each asset's .uasset / .uexp / .ubulk into one cell sized by their total");
                    ui.separator();
                    ui.label("Search");
                    ui.add(egui::TextEdit::singleline(&mut search).desired_width(120.0).hint_text("name\u{2026}"));
                    if !search.is_empty() && ui.small_button("x").on_hover_text("clear search").clicked() {
                        search.clear();
                    }
                    ui.separator();
                    ui.label("Min");
                    let min_resp = ui
                        .add(egui::Slider::new(&mut self.min_kb, 0..=2048).suffix(" KB"))
                        .on_hover_text("hide files smaller than this (applied on release)");
                    if min_resp.drag_stopped() || (min_resp.changed() && !min_resp.dragged()) {
                        min_committed = true;
                    }
                });
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label("Font");
                    ui.add(egui::Slider::new(&mut self.font_size, 7.0..=18.0).fixed_decimals(0));
                    ui.separator();
                    theme_combo(ui, &mut self.config);
                    ui.separator();
                    for (name, col) in treemap::legend() {
                        let is_hidden = self.hidden.contains(name);
                        let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, 2.0, if is_hidden { col.gamma_multiply(0.3) } else { col });
                        let txt = if is_hidden {
                            egui::RichText::new(name).strikethrough().weak()
                        } else {
                            egui::RichText::new(name)
                        };
                        if ui
                            .add(egui::Label::new(txt).sense(egui::Sense::click()))
                            .on_hover_text("click to show / hide this type")
                            .clicked()
                        {
                            toggle_cat = Some(name.to_string());
                        }
                        ui.add_space(6.0);
                    }
                });
            });
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            if let Some(err) = &self.error {
                ui.colored_label(egui::Color32::LIGHT_RED, err);
            }
            if let Some(a) = &self.analysis {
                for w in &a.warnings {
                    ui.colored_label(egui::Color32::from_rgb(230, 190, 90), format!("\u{26a0} {w}"));
                }
                let node = current_node(&self.display_root, &self.nav);
                let (resp, painter) = ui.allocate_painter(ui.available_size(), egui::Sense::click());
                let pointer = resp.hover_pos().or_else(|| if in_shot { Some(resp.rect.center()) } else { None });
                let mut hover = None;
                let mut picked = None;
                let mut trail = Vec::new();
                let search_lower = search.to_lowercase();
                let mut match_set = std::collections::HashSet::new();
                let matches = if search_lower.is_empty() {
                    None
                } else {
                    treemap::collect_matches(node, &search_lower, &mut match_set);
                    Some(&match_set)
                };
                treemap::draw(&painter, node, resp.rect, 0, self.max_depth, "", pointer, self.font_size, dark, matches, &mut hover, &mut trail, &mut picked);
                if resp.clicked() {
                    if let Some(p) = picked {
                        if !p.is_empty() {
                            drill_path = Some(p);
                        }
                    }
                }
                if resp.secondary_clicked() {
                    self.menu_target = hover.as_ref().map(|h| (name_no_ext(&h.name), h.path.clone()));
                }
                if let (Some(ptr), Some(h)) = (pointer, hover.as_ref()) {
                    treemap::draw_tooltip(&painter, resp.rect, ptr, h, self.font_size);
                }
                resp.context_menu(|ui| match &self.menu_target {
                    Some((name, path)) => {
                        if ui.button(format!("Copy name:  {name}")).clicked() {
                            ui.ctx().copy_text(name.clone());
                            ui.close_menu();
                        }
                        if ui.button("Copy in-APK path").on_hover_text(path.as_str()).clicked() {
                            ui.ctx().copy_text(path.clone());
                            ui.close_menu();
                        }
                    }
                    None => {
                        ui.label("right-click an asset");
                    }
                });
            } else {
                ui.vertical_centered(|ui| {
                    ui.add_space(50.0);
                    ui.label("Drop an Unreal APK here, or");
                    ui.add_space(6.0);
                    if ui.button("Open APK\u{2026}").clicked() {
                        open_path = pick_apk();
                    }
                    ui.add_space(4.0);
                    if ui.button("Compare two APKs\u{2026}").clicked() {
                        do_compare = true;
                    }
                    if !self.config.recent.is_empty() {
                        ui.add_space(18.0);
                        ui.label("Recent:");
                        for r in &self.config.recent {
                            if ui.button(r).clicked() {
                                open_path = Some(r.clone());
                            }
                        }
                        ui.add_space(6.0);
                        if ui.small_button("Clear recent").clicked() {
                            clear_recent = true;
                        }
                    }
                });
            }
        });

        if search != self.search {
            self.search = search;
        }
        let mut needs_rebuild = false;
        if group_siblings != self.group_siblings {
            self.group_siblings = group_siblings;
            needs_rebuild = true;
        }
        if min_committed {
            needs_rebuild = true;
        }
        if let Some(cat) = toggle_cat {
            if !self.hidden.remove(&cat) {
                self.hidden.insert(cat);
            }
            needs_rebuild = true;
        }
        if needs_rebuild {
            self.rebuild_view();
        }
        if open_about {
            self.show_about = true;
        }
        if go_home {
            self.nav.clear();
        }
        if go_back {
            self.nav.pop();
        }
        if let Some(i) = goto {
            self.nav.truncate(i);
        }
        if let Some(i) = dropdown_pick {
            self.nav.push(i);
        }
        if let Some(p) = drill_path {
            self.nav.extend(p);
        }
        if do_save {
            self.save_sqize();
        }
        if do_close {
            self.analysis = None;
            self.nav.clear();
            self.error = None;
        }
        if clear_recent {
            self.config.recent.clear();
            config::save(&self.config);
        }
        if do_compare {
            self.compare();
        }
        if let Some(p) = open_path {
            self.open(&p);
        }
    }

    fn show_diff(&mut self, ctx: &egui::Context, dark: bool) {
        let in_shot = self.screenshot.is_some();
        let (before_label, after_label, total_b, total_a, mut changes_only, mut percent, mut group) = {
            let dv = self.diff.as_ref().unwrap();
            (dv.before_label.clone(), dv.after_label.clone(), dv.tree.before, dv.tree.after, dv.changes_only, dv.percent, dv.group)
        };
        let mut exit = false;
        let mut home = false;
        let mut go_back = false;
        let mut goto: Option<usize> = None;
        let mut drill: Option<Vec<usize>> = None;
        let mut swap = false;

        egui::TopBottomPanel::top("dtop").show(ctx, |ui| {
            ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Exit diff").clicked() {
                    exit = true;
                }
                ui.separator();
                if ui.button("Home").clicked() {
                    home = true;
                }
                let dv = self.diff.as_ref().unwrap();
                if ui.add_enabled(!dv.nav.is_empty(), egui::Button::new("Back")).clicked() {
                    go_back = true;
                }
                ui.separator();
                if ui.button("Swap").on_hover_text("swap Before/After").clicked() {
                    swap = true;
                }
                ui.checkbox(&mut group, "Group assets").on_hover_text("merge each asset's .uasset / .uexp / .ubulk into one cell");
                ui.checkbox(&mut changes_only, "Changes only");
                ui.checkbox(&mut percent, "% relative").on_hover_text("color intensity by percent change instead of absolute bytes");
                ui.separator();
                if ui.button("OBB").clicked() {
                    home = true;
                }
                let mut n = &dv.tree;
                for (depth_i, &idx) in dv.nav.iter().enumerate() {
                    if let Some(c) = n.children.get(idx) {
                        ui.label("/");
                        if ui.button(&c.name).clicked() {
                            goto = Some(depth_i + 1);
                        }
                        n = c;
                    }
                }
                ui.separator();
                let net = total_a as i64 - total_b as i64;
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!(
                            "{} {}   ->   {} {}    net {}",
                            before_label,
                            treemap::human(total_b),
                            after_label,
                            treemap::human(total_a),
                            human_delta(net)
                        ))
                        .strong(),
                    )
                    .selectable(false),
                );
            });
        });

        egui::TopBottomPanel::bottom("dlegend").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Font");
                ui.add(egui::Slider::new(&mut self.font_size, 7.0..=18.0).fixed_decimals(0));
                ui.separator();
                theme_combo(ui, &mut self.config);
                ui.separator();
                for (name, col) in treemap::diff_legend() {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                    ui.painter().rect_filled(r, 2.0, col);
                    ui.label(name);
                    ui.add_space(6.0);
                }
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            let dv = self.diff.as_ref().unwrap();
            let node = current_diff_node(&dv.tree, &dv.nav);
            let (resp, painter) = ui.allocate_painter(ui.available_size(), egui::Sense::click());
            let pointer = resp.hover_pos().or_else(|| if in_shot { Some(resp.rect.center()) } else { None });
            let mut hover = None;
            let mut picked = None;
            let mut trail = Vec::new();
            treemap::draw_diff(&painter, node, resp.rect, 0, self.max_depth, "", pointer, self.font_size, dark, changes_only, percent, DIFF_THRESHOLD, &mut hover, &mut trail, &mut picked);
            if resp.clicked() {
                if let Some(p) = picked {
                    if !p.is_empty() {
                        drill = Some(p);
                    }
                }
            }
            if let (Some(ptr), Some(h)) = (pointer, hover.as_ref()) {
                treemap::draw_diff_tooltip(&painter, resp.rect, ptr, h, self.font_size);
            }
        });

        if exit {
            self.diff = None;
        } else if let Some(dv) = self.diff.as_mut() {
            dv.changes_only = changes_only;
            dv.percent = percent;
            if group != dv.group {
                dv.group = group;
                dv.rebuild();
                dv.nav.clear();
            }
            if home {
                dv.nav.clear();
            }
            if go_back {
                dv.nav.pop();
            }
            if let Some(i) = goto {
                dv.nav.truncate(i);
            }
            if let Some(p) = drill {
                dv.nav.extend(p);
            }
            if swap {
                dv.swap();
            }
        }
    }

    fn drive_screenshot(&mut self, ctx: &egui::Context) {
        if let Some(job) = &mut self.screenshot {
            job.frame += 1;
            if job.frame == 3 && !job.requested {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
                job.requested = true;
            }
            let shot = ctx.input(|i| {
                i.events.iter().find_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            });
            if let Some(image) = shot {
                match save_png(&image, &job.out) {
                    Ok(()) => println!("screenshot saved: {}", job.out),
                    Err(e) => eprintln!("screenshot save failed: {e:#}"),
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if job.frame > 180 {
                eprintln!("screenshot timed out");
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint();
        }
    }
}

fn save_png(ci: &egui::ColorImage, path: &str) -> anyhow::Result<()> {
    let [w, h] = ci.size;
    let mut buf = Vec::with_capacity(w * h * 4);
    for p in &ci.pixels {
        buf.extend_from_slice(&[p.r(), p.g(), p.b(), p.a()]);
    }
    let img = image::RgbaImage::from_raw(w as u32, h as u32, buf).ok_or_else(|| anyhow::anyhow!("bad screenshot buffer"))?;
    img.save(path)?;
    Ok(())
}

fn pack_zip(spec: &str, out: &str) -> anyhow::Result<()> {
    use std::io::Write;
    let text = std::fs::read_to_string(spec)?;
    let f = std::fs::File::create(out)?;
    let mut zw = zip::ZipWriter::new(f);
    for line in text.lines() {
        let line = line.trim_end_matches(['\r', '\n']);
        if line.trim().is_empty() {
            continue;
        }
        let mut it = line.splitn(3, '\t');
        let method = it.next().unwrap_or("");
        let name = it.next().ok_or_else(|| anyhow::anyhow!("bad spec line: {line}"))?;
        let src = it.next().ok_or_else(|| anyhow::anyhow!("bad spec line: {line}"))?;
        let cm = if method.eq_ignore_ascii_case("STORE") {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        let opts = zip::write::SimpleFileOptions::default().compression_method(cm);
        zw.start_file(name, opts)?;
        zw.write_all(&std::fs::read(src)?)?;
    }
    zw.finish()?;
    println!("packed {out}");
    Ok(())
}
