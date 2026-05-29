//! Pipeline: APK -> embedded OBB -> pak index(es) -> merged size tree.

use crate::model::{build_tree, FileEntry, Node};
use crate::pak;
use crate::ranged_reader::RangedReader;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::File;
use zip::ZipArchive;

pub struct Analysis {
    pub apk_path: String,
    pub apk_size: u64,
    pub obb_name: String,
    pub obb_size: u64,
    pub pak_count: usize,
    pub pak_version: Option<u32>,
    pub pak_total_stored: u64,
    pub pak_entry_count: usize,
    pub pak_compressed_sum: u64,
    pub pak_uncompressed_sum: u64,
    pub loose_count: usize,
    pub loose_compressed_sum: u64,
    pub top: Vec<(String, u64, u64)>,
    pub files: Vec<FileEntry>,
    pub root: Node,
    pub warnings: Vec<String>,
    /// True if at least one pak's index was encrypted and we couldn't read it (no key, or the
    /// supplied key was wrong) — the UI uses this to prompt for an AES key.
    pub needs_key: bool,
}

/// `.sqize` snapshot format version. Bump on breaking changes; every field uses
/// `#[serde(default)]`, so older snapshots still load (missing data simply isn't shown) and
/// newer snapshots load in older builds (unknown fields are ignored).
pub const SQIZE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub format_version: u32,
    #[serde(default)]
    pub source_name: String,
    #[serde(default)]
    pub apk_size: u64,
    #[serde(default)]
    pub obb_name: String,
    #[serde(default)]
    pub obb_size: u64,
    #[serde(default)]
    pub pak_count: usize,
    #[serde(default)]
    pub pak_version: Option<u32>,
    #[serde(default)]
    pub pak_total_stored: u64,
    #[serde(default)]
    pub pak_entry_count: usize,
    #[serde(default)]
    pub pak_compressed_sum: u64,
    #[serde(default)]
    pub pak_uncompressed_sum: u64,
    #[serde(default)]
    pub loose_count: usize,
    #[serde(default)]
    pub loose_compressed_sum: u64,
    #[serde(default)]
    pub warnings: Vec<String>,
    /// True if the snapshot is partial because an encrypted pak couldn't be read (no/wrong key) —
    /// carried so diffs/reports against this `.sqize` know the footprint is undercounted.
    #[serde(default)]
    pub needs_key: bool,
    #[serde(default)]
    pub files: Vec<FileEntry>,
}

/// Save the analysis as a small `.sqize` snapshot — just the per-file sizes + metadata we
/// extracted, no asset bytes. Lets you diff many releases without keeping the multi-GB APKs.
pub fn save_snapshot(a: &Analysis, path: &str) -> Result<()> {
    let source_name = std::path::Path::new(&a.apk_path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| a.apk_path.clone());
    let snap = Snapshot {
        format_version: SQIZE_VERSION,
        source_name,
        apk_size: a.apk_size,
        obb_name: a.obb_name.clone(),
        obb_size: a.obb_size,
        pak_count: a.pak_count,
        pak_version: a.pak_version,
        pak_total_stored: a.pak_total_stored,
        pak_entry_count: a.pak_entry_count,
        pak_compressed_sum: a.pak_compressed_sum,
        pak_uncompressed_sum: a.pak_uncompressed_sum,
        loose_count: a.loose_count,
        loose_compressed_sum: a.loose_compressed_sum,
        warnings: a.warnings.clone(),
        needs_key: a.needs_key,
        files: a.files.clone(),
    };
    let json = serde_json::to_string(&snap).context("serialize snapshot")?;
    std::fs::write(path, json).with_context(|| format!("write {path}"))?;
    Ok(())
}

/// Load a `.sqize` snapshot back into an `Analysis` (the tree + top list are recomputed).
pub fn load_snapshot(path: &str) -> Result<Analysis> {
    let data = std::fs::read(path).with_context(|| format!("read {path}"))?;
    let snap: Snapshot = serde_json::from_slice(&data).context("parse .sqize snapshot")?;
    let mut warnings = snap.warnings;
    if snap.format_version > SQIZE_VERSION {
        warnings.push(format!(
            "snapshot format v{} is newer than this build (v{SQIZE_VERSION}); unknown data ignored",
            snap.format_version
        ));
    }
    let obb_name = if snap.obb_name.is_empty() { "OBB".to_string() } else { snap.obb_name };
    let root = build_tree(&obb_name, &snap.files);
    let mut sorted: Vec<(String, u64, u64)> = snap
        .files
        .iter()
        .map(|f| (f.path.clone(), f.compressed, f.uncompressed))
        .collect();
    sorted.sort_by_key(|t| std::cmp::Reverse(t.1));
    let top = sorted.into_iter().take(20).collect();
    Ok(Analysis {
        apk_path: path.to_string(),
        apk_size: snap.apk_size,
        obb_name,
        obb_size: snap.obb_size,
        pak_count: snap.pak_count,
        pak_version: snap.pak_version,
        pak_total_stored: snap.pak_total_stored,
        pak_entry_count: snap.pak_entry_count,
        pak_compressed_sum: snap.pak_compressed_sum,
        pak_uncompressed_sum: snap.pak_uncompressed_sum,
        loose_count: snap.loose_count,
        loose_compressed_sum: snap.loose_compressed_sum,
        top,
        files: snap.files,
        root,
        warnings,
        needs_key: snap.needs_key,
    })
}

/// Analyze without an AES key (most call sites). Encrypted paks surface via `Analysis::needs_key`.
pub fn analyze(apk_path: &str) -> Result<Analysis> {
    analyze_with_key(apk_path, None)
}

pub fn analyze_with_key(apk_path: &str, key: Option<&[u8; 32]>) -> Result<Analysis> {
    if apk_path.to_lowercase().ends_with(".sqize") {
        return load_snapshot(apk_path);
    }
    let apk_size = std::fs::metadata(apk_path)
        .with_context(|| format!("stat {apk_path}"))?
        .len();
    let mut warnings = Vec::new();

    // 1. Find the embedded OBB (assets/*.obb.png), expected to be stored.
    let (obb_name, obb_start, obb_len) = {
        let f = File::open(apk_path).context("open apk")?;
        let mut zip = ZipArchive::new(f).context("read apk as zip")?;
        let mut found = None;
        for i in 0..zip.len() {
            let zf = zip.by_index(i)?;
            let name = zf.name().to_string();
            if name.to_lowercase().ends_with(".obb.png") {
                if zf.compression() != zip::CompressionMethod::Stored {
                    bail!("OBB '{name}' is deflated in the APK; temp-extract fallback not implemented yet");
                }
                found = Some((name, zf.data_start(), zf.compressed_size()));
                break;
            }
        }
        found.context("no embedded OBB (assets/*.obb.png) found in APK")?
    };

    // 2. Walk the OBB: collect loose files + locate pak(s).
    let mut loose: Vec<FileEntry> = Vec::new();
    let mut paks: Vec<(String, u64, u64)> = Vec::new(); // (name, data_start_in_obb, size)
    {
        let f = File::open(apk_path)?;
        let rr = RangedReader::new(f, obb_start, obb_len)?;
        let mut zip = ZipArchive::new(rr).context("read OBB as zip")?;
        for i in 0..zip.len() {
            let zf = zip.by_index(i)?;
            let name = zf.name().to_string();
            if name.ends_with('/') {
                continue;
            }
            let lname = name.to_lowercase();
            if lname.ends_with(".pak") {
                if zf.compression() != zip::CompressionMethod::Stored {
                    bail!("pak '{name}' is deflated in the OBB; temp-extract fallback not implemented yet");
                }
                paks.push((name, zf.data_start(), zf.compressed_size()));
            } else {
                if lname.ends_with(".ucas") || lname.ends_with(".utoc") {
                    warnings.push(format!("IoStore container present ({name}); not analyzed in v1"));
                }
                loose.push(FileEntry {
                    path: name,
                    compressed: zf.compressed_size(),
                    uncompressed: zf.size(),
                });
            }
        }
    }

    let loose_count = loose.len();
    let loose_compressed_sum: u64 = loose.iter().map(|f| f.compressed).fold(0u64, u64::saturating_add);

    // 3. Read each pak's index (in place) and expand into the file list.
    let mut files: Vec<FileEntry> = loose;
    let mut pak_total_stored = 0u64;
    let mut pak_entry_count = 0usize;
    let mut pak_compressed_sum = 0u64;
    let mut pak_uncompressed_sum = 0u64;
    let mut pak_version: Option<u32> = None;
    let mut needs_key = false;

    for (pname, pstart_in_obb, psize) in &paks {
        pak_total_stored = pak_total_stored.saturating_add(*psize);
        let pak_abs = obb_start.saturating_add(*pstart_in_obb);
        // A single unreadable pak (encrypted, unsupported layout, corrupt) must not throw away the
        // loose files and the other paks we already parsed. Collect it as a warning and continue —
        // the same partial-success posture used for IoStore containers and newer snapshots.
        // (No `.with_context` on read_index, so the EncryptedNeedsKey type survives for downcast.)
        let index = match (|| -> Result<pak::PakIndex> {
            let f = File::open(apk_path)?;
            let mut rr = RangedReader::new(f, pak_abs, *psize)?;
            pak::read_index(&mut rr, key)
        })() {
            Ok(index) => index,
            Err(e) => {
                // needs_key is set ONLY for the two key-related typed errors, so a genuinely
                // corrupt/unsupported (unencrypted) pak doesn't spuriously trigger the key prompt.
                if e.downcast_ref::<pak::EncryptedNeedsKey>().is_some() {
                    needs_key = true;
                    warnings.push(format!("pak {pname}: index is encrypted — provide the AES key to include it"));
                } else if e.downcast_ref::<pak::WrongKey>().is_some() {
                    needs_key = true;
                    warnings.push(format!("pak {pname}: could not read the decrypted index (wrong AES key or unsupported layout)"));
                } else {
                    warnings.push(format!("skipped pak {pname}: {e:#}"));
                }
                continue;
            }
        };
        if pak_version.is_none() {
            pak_version = Some(index.version_major);
        }
        for e in index.entries {
            let path = join_mount(&index.mount_point, &e.path);
            pak_entry_count += 1;
            pak_compressed_sum = pak_compressed_sum.saturating_add(e.compressed);
            pak_uncompressed_sum = pak_uncompressed_sum.saturating_add(e.uncompressed);
            files.push(FileEntry {
                path,
                compressed: e.compressed,
                uncompressed: e.uncompressed,
            });
        }
    }

    let mut sorted: Vec<(String, u64, u64)> = files
        .iter()
        .map(|f| (f.path.clone(), f.compressed, f.uncompressed))
        .collect();
    sorted.sort_by_key(|t| std::cmp::Reverse(t.1));
    let top: Vec<(String, u64, u64)> = sorted.into_iter().take(20).collect();

    let root = build_tree(&obb_name, &files);

    Ok(Analysis {
        apk_path: apk_path.to_string(),
        apk_size,
        obb_name,
        obb_size: obb_len,
        pak_count: paks.len(),
        pak_version,
        pak_total_stored,
        pak_entry_count,
        pak_compressed_sum,
        pak_uncompressed_sum,
        loose_count,
        loose_compressed_sum,
        top,
        files,
        root,
        warnings,
        needs_key,
    })
}

/// Combine the pak mount point with an entry path, dropping the leading "../"
/// segments Unreal uses (mount point is typically "../../../").
fn join_mount(mount: &str, path: &str) -> String {
    // Normalize both halves: drop "", "." and ".." segments so a traversal segment in an untrusted
    // pak entry path can't survive into the tree (it would only ever be a cosmetic ".." node, but
    // keeping the output free of traversal segments is cheap and avoids surprising any consumer).
    let normalized = format!("{}/{}", mount.replace('\\', "/"), path.replace('\\', "/"));
    normalized
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".." && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::join_mount;

    #[test]
    fn join_mount_strips_dotdot() {
        assert_eq!(
            join_mount("../../../", "VehicleGame/Content/a.uasset"),
            "VehicleGame/Content/a.uasset"
        );
        assert_eq!(join_mount("../../../Game/", "Content/x"), "Game/Content/x");
        assert_eq!(join_mount("/", "a/b"), "a/b");
    }

    #[test]
    fn snapshot_back_and_forward_compatible() {
        // An old / minimal snapshot missing most fields still loads (missing data defaults).
        let old = r#"{"format_version":1,"files":[{"path":"a/b.uexp","compressed":10,"uncompressed":30}]}"#;
        let snap: super::Snapshot = serde_json::from_str(old).unwrap();
        assert_eq!(snap.files.len(), 1);
        assert_eq!(snap.pak_count, 0); // defaulted

        // A newer snapshot with an unknown field still loads (forward-compatible).
        let newer = r#"{"format_version":2,"future_field":7,"files":[]}"#;
        let snap2: super::Snapshot = serde_json::from_str(newer).unwrap();
        assert_eq!(snap2.format_version, 2);
    }
}
