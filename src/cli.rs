//! Headless CLI command implementations. `main` keeps the thin dispatch and the GUI /
//! `--screenshot*` modes (which drive eframe); the actual command logic lives here.

use crate::{file_name, logo, pak, report, scan, treemap};

/// Resolve an AES-256 key from `--key <hex|base64>`, `--key-file <path>`, or `$SS_AES_KEY`
/// (in that order). Returns an error if a value was supplied but isn't a valid 32-byte key.
fn aes_key(args: &[String]) -> anyhow::Result<Option<[u8; 32]>> {
    // --key wins; else --key-file (a read failure is a hard error, not a silent fall-through);
    // else $SS_AES_KEY.
    let raw = match (flag_value(args, "--key"), flag_value(args, "--key-file")) {
        (Some(k), _) => Some(k),
        (None, Some(p)) => Some(std::fs::read_to_string(&p).map_err(|e| anyhow::anyhow!("read --key-file {p}: {e}"))?),
        (None, None) => std::env::var("SS_AES_KEY").ok(),
    };
    match raw {
        Some(s) if !s.trim().is_empty() => pak::parse_aes_key(&s)
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("invalid AES key (expected 32-byte hex or base64)")),
        _ => Ok(None),
    }
}

pub fn cmd_logos() -> anyhow::Result<()> {
    for (v, name) in [(0u8, "logo_a.png"), (1, "logo_b.png"), (2, "logo_c.png")] {
        logo::variant(v, 256).save(name)?;
        println!("wrote {name}");
    }
    logo::phone(256).save("logo_d.png")?;
    println!("wrote logo_d.png");
    Ok(())
}

pub fn cmd_pack(args: &[String]) -> anyhow::Result<()> {
    // Build a zip from a TSV spec: "STORE|DEFLATE<TAB>entryName<TAB>sourcePath" per line.
    // Used by tools/make_demo_apks.ps1 to produce truly STORED entries (.NET can't).
    let spec = args.get(2).ok_or_else(|| anyhow::anyhow!("usage: --pack <spec.tsv> <out.zip>"))?;
    let out = args.get(3).ok_or_else(|| anyhow::anyhow!("usage: --pack <spec.tsv> <out.zip>"))?;
    pack_zip(spec, out)
}

pub fn cmd_report(args: &[String]) -> anyhow::Result<()> {
    let apk = args.get(2).ok_or_else(|| anyhow::anyhow!("usage: report <apk> [--top N] [--json <path>]"))?;
    reject_unknown_flags(args, &["--top", "--json", "--key", "--key-file"])?;
    let top = flag_value(args, "--top").and_then(|v| v.parse().ok()).unwrap_or(20);
    let key = aes_key(args)?;
    let a = scan::analyze_with_key(apk, key.as_ref())?;
    for w in &a.warnings {
        eprintln!("WARN: {w}");
    }
    let r = report::build_report(&file_name(apk), &a.files, top);
    report::print_report(&r);
    let path = flag_value(args, "--json").unwrap_or_else(|| default_json(apk, "report"));
    std::fs::write(&path, serde_json::to_string_pretty(&r)?)?;
    println!("\nwrote {path}");
    Ok(())
}

pub fn cmd_budget(args: &[String]) -> anyhow::Result<()> {
    let apk = args
        .get(2)
        .ok_or_else(|| anyhow::anyhow!("usage: budget <apk> --max <SIZE> [--max-type <type>=<SIZE> ...]"))?;
    reject_unknown_flags(args, &["--max", "--max-type", "--json", "--key", "--key-file"])?;
    let max_total = match flag_value(args, "--max") {
        Some(v) => Some(report::parse_size(&v).ok_or_else(|| anyhow::anyhow!("bad --max value: {v}"))?),
        None => None,
    };
    let valid_cats: Vec<&str> = treemap::legend().iter().map(|(k, _)| *k).collect();
    let mut max_type = Vec::new();
    for spec in flag_values(args, "--max-type") {
        let (cat, size) = spec
            .split_once('=')
            .ok_or_else(|| anyhow::anyhow!("--max-type expects <type>=<SIZE>, got '{spec}'"))?;
        if !valid_cats.contains(&cat) {
            anyhow::bail!("unknown --max-type category '{cat}'; valid: {}", valid_cats.join(", "));
        }
        let sz = report::parse_size(size).ok_or_else(|| anyhow::anyhow!("bad size in --max-type: {size}"))?;
        max_type.push((cat.to_string(), sz));
    }
    // Without any limit the gate can only ever say "budget OK" — that's almost always a
    // misconfigured CI invocation, so fail instead of silently passing.
    if max_total.is_none() && max_type.is_empty() {
        anyhow::bail!("budget needs at least one limit: --max <SIZE> and/or --max-type <type>=<SIZE>");
    }
    let key = aes_key(args)?;
    let a = scan::analyze_with_key(apk, key.as_ref())?;
    for w in &a.warnings {
        eprintln!("WARN: {w}");
    }
    let r = report::build_report(&file_name(apk), &a.files, 20);
    report::print_report(&r);
    let path = flag_value(args, "--json").unwrap_or_else(|| default_json(apk, "budget"));
    std::fs::write(&path, serde_json::to_string_pretty(&r)?)?;
    println!("\nwrote {path}");
    let violations = report::check_budget(&r, &report::Budget { max_total, max_type });
    for v in &violations {
        eprintln!("OVER BUDGET: {v}");
    }
    // An incomplete scan (an encrypted pak we couldn't read) can't certify a budget — the missing
    // pak could blow it. Fail rather than print a misleading "budget OK".
    if a.needs_key {
        eprintln!("INCOMPLETE: an encrypted pak was not read — provide --key/--key-file for an APK, or re-create a partial .sqize from the APK with a key; budget cannot be certified");
        std::process::exit(1);
    }
    if violations.is_empty() {
        println!("budget OK");
    } else {
        std::process::exit(1);
    }
    Ok(())
}

pub fn cmd_diff(args: &[String]) -> anyhow::Result<()> {
    let before = args
        .get(2)
        .ok_or_else(|| anyhow::anyhow!("usage: diff <before.apk> <after.apk> [--fail-over <SIZE>] [--top N]"))?;
    let after = args
        .get(3)
        .ok_or_else(|| anyhow::anyhow!("usage: diff <before.apk> <after.apk> [--fail-over <SIZE>] [--top N]"))?;
    reject_unknown_flags(args, &["--fail-over", "--top", "--json", "--key", "--key-file"])?;
    let top = flag_value(args, "--top").and_then(|v| v.parse().ok()).unwrap_or(15);
    let key = aes_key(args)?;
    let ba = scan::analyze_with_key(before, key.as_ref())?;
    let aa = scan::analyze_with_key(after, key.as_ref())?;
    for w in ba.warnings.iter().chain(&aa.warnings) {
        eprintln!("WARN: {w}");
    }
    let dr = report::build_diff_report(&file_name(before), &ba.files, &file_name(after), &aa.files, top);
    report::print_diff_report(&dr);
    let path = flag_value(args, "--json").unwrap_or_else(|| format!("{}_vs_{}.diff.json", stem(before), stem(after)));
    std::fs::write(&path, serde_json::to_string_pretty(&dr)?)?;
    println!("\nwrote {path}");
    if let Some(v) = flag_value(args, "--fail-over") {
        // Validate the limit first, so a typo'd value is reported even when the scan is incomplete.
        let limit = report::parse_size(&v).ok_or_else(|| anyhow::anyhow!("bad --fail-over value: {v}"))?;
        // An incomplete scan can't certify a growth gate — a missing encrypted pak could hide growth.
        if ba.needs_key || aa.needs_key {
            eprintln!("INCOMPLETE: an encrypted pak was not read — provide --key/--key-file for an APK, or re-create a partial .sqize from the APK with a key; diff gate cannot be certified");
            std::process::exit(1);
        }
        // Compare as u64 (limit can exceed i64::MAX); only positive net growth can ever exceed a
        // non-negative byte limit, so `limit as i64` is never used (it could go negative and flip the gate).
        if dr.net_delta > 0 && dr.net_delta as u64 > limit {
            eprintln!("FAIL: net growth {} exceeds --fail-over {v}", treemap::human(dr.net_delta.max(0) as u64));
            std::process::exit(1);
        }
    }
    Ok(())
}

pub fn cmd_snapshot(args: &[String]) -> anyhow::Result<()> {
    let apk = args.get(2).ok_or_else(|| anyhow::anyhow!("usage: snapshot <apk> [out.sqize] [--key <hex|base64>]"))?;
    let out = args.get(3).filter(|s| !s.starts_with("--")).cloned().unwrap_or_else(|| format!("{}.sqize", stem(apk)));
    let key = aes_key(args)?;
    let a = scan::analyze_with_key(apk, key.as_ref())?;
    for w in &a.warnings {
        eprintln!("WARN: {w}");
    }
    scan::save_snapshot(&a, &out)?;
    let sz = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    // The .sqize records needs_key, so a partial snapshot stays flagged for later diffs/reports.
    let partial = if a.needs_key { "  (PARTIAL — an encrypted pak was not read; provide --key)" } else { "" };
    println!("wrote {out}  ({} files, {sz} bytes){partial}", a.files.len());
    Ok(())
}

pub fn cmd_summary(args: &[String]) -> anyhow::Result<()> {
    let path = args.get(1).ok_or_else(|| anyhow::anyhow!("usage: <apk> [--key <hex|base64>]"))?;
    let key = aes_key(args)?;
    let a = scan::analyze_with_key(path, key.as_ref())?;
    print_summary(&a);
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

/// Reject any `--flag` token that isn't recognized, so a typo (`--maxx`, `--fial-over`) fails loudly
/// instead of being silently ignored — important for the budget/diff gates run in CI. `known` lists
/// the value-taking flags for the command; each is assumed to consume the following token.
fn reject_unknown_flags(args: &[String], known: &[&str]) -> anyhow::Result<()> {
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a.starts_with("--") {
            if known.contains(&a) {
                i += 2; // skip this flag's value
                continue;
            }
            anyhow::bail!("unknown flag '{a}'");
        }
        i += 1;
    }
    Ok(())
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
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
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
