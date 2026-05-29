//! Headless CLI reports: size report, budget gate, and build-vs-build diff.
//! Each command prints a human table and serializes the same data to JSON.

use crate::diff::{self, DiffNode};
use crate::model::{self, FileEntry, Node};
use crate::treemap::human;
use serde::Serialize;

#[derive(Serialize)]
pub struct TypeRow {
    pub category: String,
    pub compressed: u64,
    pub uncompressed: u64,
    pub count: u64,
}

#[derive(Serialize)]
pub struct AssetRow {
    pub path: String,
    pub category: String,
    pub compressed: u64,
    pub uncompressed: u64,
}

#[derive(Serialize)]
pub struct Report {
    pub apk: String,
    pub total_compressed: u64,
    pub total_uncompressed: u64,
    pub asset_count: u64,
    pub by_type: Vec<TypeRow>,
    pub top: Vec<AssetRow>,
}

fn collect_leaves(node: &Node, prefix: &str, out: &mut Vec<AssetRow>) {
    for c in &node.children {
        let path = if prefix.is_empty() { c.name.clone() } else { format!("{prefix}/{}", c.name) };
        if c.is_dir {
            collect_leaves(c, &path, out);
        } else {
            out.push(AssetRow {
                path,
                category: model::node_category(c).to_string(),
                compressed: c.compressed,
                uncompressed: c.uncompressed,
            });
        }
    }
}

/// Build a size report from the flat file list. Assets are grouped (.uasset/.uexp/.ubulk
/// merged) so "top" reflects the real per-asset footprint, matching the GUI default.
pub fn build_report(apk: &str, files: &[FileEntry], top_n: usize) -> Report {
    let tree = model::group_assets(&model::build_tree("OBB", files));
    let mut leaves = Vec::new();
    collect_leaves(&tree, "", &mut leaves);

    let total_compressed = leaves.iter().map(|a| a.compressed).sum();
    let total_uncompressed = leaves.iter().map(|a| a.uncompressed).sum();
    let asset_count = leaves.len() as u64;

    let mut by: std::collections::BTreeMap<String, (u64, u64, u64)> = std::collections::BTreeMap::new();
    for a in &leaves {
        let e = by.entry(a.category.clone()).or_default();
        e.0 += a.compressed;
        e.1 += a.uncompressed;
        e.2 += 1;
    }
    let mut by_type: Vec<TypeRow> = by
        .into_iter()
        .map(|(category, (c, u, n))| TypeRow { category, compressed: c, uncompressed: u, count: n })
        .collect();
    by_type.sort_by_key(|t| std::cmp::Reverse(t.compressed));

    leaves.sort_by_key(|a| std::cmp::Reverse(a.compressed));
    leaves.truncate(top_n);

    Report { apk: apk.to_string(), total_compressed, total_uncompressed, asset_count, by_type, top: leaves }
}

pub fn print_report(r: &Report) {
    println!("SqueezeSniffer report  -  {}", r.apk);
    println!("  total compressed:   {}", human(r.total_compressed));
    println!("  total uncompressed: {}", human(r.total_uncompressed));
    println!("  assets:             {}", r.asset_count);
    println!();
    println!("  By type:");
    for t in &r.by_type {
        println!("    {:<13} {:>11}   ({} files)", t.category, human(t.compressed), t.count);
    }
    println!();
    println!("  Top {} assets:", r.top.len());
    for a in &r.top {
        println!("    {:>11}   {}", human(a.compressed), a.path);
    }
}

/// Parse a size like "50MB", "1.5gb", "500k", or raw bytes (1024-based, case-insensitive).
pub fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim();
    let split = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let n: f64 = num.trim().parse().ok()?;
    // Reject negatives, NaN/inf, and overflow rather than letting the float->u64 cast silently
    // saturate (a negative would become 0 and a huge value u64::MAX, flipping a CI budget/fail-over
    // gate's meaning instead of surfacing the bad input as an error).
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    let mult: f64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    let bytes = n * mult;
    if bytes >= u64::MAX as f64 {
        return None;
    }
    Some(bytes as u64)
}

pub struct Budget {
    pub max_total: Option<u64>,
    pub max_type: Vec<(String, u64)>,
}

/// Returns one message per exceeded limit; empty means the budget passed.
pub fn check_budget(r: &Report, b: &Budget) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(max) = b.max_total {
        if r.total_compressed > max {
            out.push(format!("total {} exceeds budget {}", human(r.total_compressed), human(max)));
        }
    }
    for (cat, max) in &b.max_type {
        let got = r.by_type.iter().find(|t| &t.category == cat).map(|t| t.compressed).unwrap_or(0);
        if got > *max {
            out.push(format!("type '{cat}' {} exceeds budget {}", human(got), human(*max)));
        }
    }
    out
}

#[derive(Serialize)]
pub struct DiffRow {
    pub path: String,
    pub before: u64,
    pub after: u64,
    pub delta: i64,
}

#[derive(Serialize)]
pub struct DiffReport {
    pub before: String,
    pub after: String,
    pub total_before: u64,
    pub total_after: u64,
    pub net_delta: i64,
    pub grew: Vec<DiffRow>,
    pub shrank: Vec<DiffRow>,
    pub added: Vec<DiffRow>,
    pub removed: Vec<DiffRow>,
}

fn collect_diff_leaves(node: &DiffNode, prefix: &str, out: &mut Vec<DiffRow>) {
    for c in &node.children {
        let path = if prefix.is_empty() { c.name.clone() } else { format!("{prefix}/{}", c.name) };
        if c.is_dir {
            collect_diff_leaves(c, &path, out);
        } else {
            out.push(DiffRow { path, before: c.before, after: c.after, delta: c.after as i64 - c.before as i64 });
        }
    }
}

pub fn build_diff_report(before_name: &str, before: &[FileEntry], after_name: &str, after: &[FileEntry], top_n: usize) -> DiffReport {
    // Group sibling asset parts so the diff is per-asset, matching the GUI default.
    let tree = diff::build_diff("OBB", &model::group_files("OBB", before), &model::group_files("OBB", after));
    let mut rows = Vec::new();
    collect_diff_leaves(&tree, "", &mut rows);

    let total_before: u64 = before.iter().map(|f| f.compressed).sum();
    let total_after: u64 = after.iter().map(|f| f.compressed).sum();

    let (mut grew, mut shrank, mut added, mut removed) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for r in rows {
        if r.before == 0 {
            added.push(r);
        } else if r.after == 0 {
            removed.push(r);
        } else if r.delta > 0 {
            grew.push(r);
        } else if r.delta < 0 {
            shrank.push(r);
        }
    }
    grew.sort_by_key(|r| std::cmp::Reverse(r.delta));
    shrank.sort_by_key(|a| a.delta);
    added.sort_by_key(|r| std::cmp::Reverse(r.after));
    removed.sort_by_key(|r| std::cmp::Reverse(r.before));
    grew.truncate(top_n);
    shrank.truncate(top_n);
    added.truncate(top_n);
    removed.truncate(top_n);

    DiffReport {
        before: before_name.to_string(),
        after: after_name.to_string(),
        total_before,
        total_after,
        net_delta: total_after as i64 - total_before as i64,
        grew,
        shrank,
        added,
        removed,
    }
}

fn delta(d: i64) -> String {
    if d >= 0 {
        format!("+{}", human(d as u64))
    } else {
        format!("-{}", human((-d) as u64))
    }
}

pub fn print_diff_report(d: &DiffReport) {
    println!("SqueezeSniffer diff  -  {}  ->  {}", d.before, d.after);
    println!("  {}  ->  {}   (net {})", human(d.total_before), human(d.total_after), delta(d.net_delta));
    let section = |title: &str, rows: &[DiffRow]| {
        if rows.is_empty() {
            return;
        }
        println!("\n  {title}:");
        for r in rows {
            println!("    {:>11}   {}  ({} -> {})", delta(r.delta), r.path, human(r.before), human(r.after));
        }
    };
    section("Grew", &d.grew);
    section("Shrank", &d.shrank);
    section("Added", &d.added);
    section("Removed", &d.removed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fe(p: &str, c: u64) -> FileEntry {
        FileEntry { path: p.into(), compressed: c, uncompressed: c }
    }

    #[test]
    fn parse_size_units() {
        assert_eq!(parse_size("1024"), Some(1024));
        assert_eq!(parse_size("1kb"), Some(1024));
        assert_eq!(parse_size("1.5MB"), Some((1.5 * 1024.0 * 1024.0) as u64));
        assert_eq!(parse_size("2 GB"), Some(2u64 * 1024 * 1024 * 1024));
        assert_eq!(parse_size("nope"), None);
        assert_eq!(parse_size("-5MB"), None); // negative rejected (was silently Some(0))
        assert_eq!(parse_size("99999999999999GB"), None); // overflow rejected (was Some(u64::MAX))
    }

    #[test]
    fn report_groups_and_budget_flags_overages() {
        let files = vec![
            fe("G/Content/Audio/m.wem", 200),
            fe("G/Content/Tex/t.ubulk", 100),
            fe("G/Content/Mesh/a.uasset", 10),
            fe("G/Content/Mesh/a.uexp", 90), // groups with a.uasset into "a" = 100
        ];
        let r = build_report("x.apk", &files, 10);
        assert_eq!(r.total_compressed, 400);
        assert_eq!(r.asset_count, 3); // m.wem, t.ubulk, grouped "a"
        let audio = r.by_type.iter().find(|t| t.category == "audio").unwrap();
        assert_eq!(audio.compressed, 200);

        let over = check_budget(&r, &Budget { max_total: Some(300), max_type: vec![("audio".into(), 150)] });
        assert_eq!(over.len(), 2);
        let ok = check_budget(&r, &Budget { max_total: Some(500), max_type: vec![] });
        assert!(ok.is_empty());
    }
}
