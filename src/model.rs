//! Size tree model + builder.

use std::collections::BTreeMap;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub compressed: u64,
    pub uncompressed: u64,
}

#[derive(Clone)]
pub struct AssetPart {
    pub ext: String,
    pub compressed: u64,
    pub uncompressed: u64,
}

#[derive(Default, Clone)]
pub struct Node {
    pub name: String,
    pub compressed: u64,
    pub uncompressed: u64,
    pub is_dir: bool,
    pub children: Vec<Node>,
    /// Non-empty when this leaf is a grouped Unreal asset (its .uasset/.uexp/.ubulk parts).
    pub parts: Vec<AssetPart>,
}

#[derive(Default)]
struct Builder {
    dirs: BTreeMap<String, Builder>,
    files: Vec<(String, u64, u64)>,
}

impl Builder {
    fn insert(&mut self, parts: &[&str], c: u64, u: u64) {
        if parts.len() == 1 {
            self.files.push((parts[0].to_string(), c, u));
        } else {
            self.dirs
                .entry(parts[0].to_string())
                .or_default()
                .insert(&parts[1..], c, u);
        }
    }

    fn into_node(self, name: String) -> Node {
        let mut children = Vec::new();
        let mut tc = 0u64;
        let mut tu = 0u64;
        for (dname, db) in self.dirs {
            let n = db.into_node(dname);
            tc = tc.saturating_add(n.compressed);
            tu = tu.saturating_add(n.uncompressed);
            children.push(n);
        }
        for (fname, fc, fu) in self.files {
            tc = tc.saturating_add(fc);
            tu = tu.saturating_add(fu);
            children.push(Node {
                name: fname,
                compressed: fc,
                uncompressed: fu,
                is_dir: false,
                children: Vec::new(),
                parts: Vec::new(),
            });
        }
        children.sort_by_key(|c| std::cmp::Reverse(c.compressed));
        Node {
            name,
            compressed: tc,
            uncompressed: tu,
            is_dir: true,
            children,
            parts: Vec::new(),
        }
    }
}

/// Height of the tree in edges — the `max_depth` at which the treemap fully expands it (a leaf is
/// 0). Used to cap the depth control so it can't be raised past the data's real nesting.
pub fn tree_depth(node: &Node) -> usize {
    node.children.iter().map(tree_depth).max().map_or(0, |d| d + 1)
}

/// Initial view: descend through pure wrapper folders — those whose *only* child is a single
/// subdirectory — stopping as soon as a folder has more than one child. Requiring a single child
/// (not just a single subdirectory) means a folder holding one subdir plus loose files is left
/// visible, so sizable sibling files aren't hidden from the first view.
pub fn initial_nav(root: &Node) -> Vec<usize> {
    let mut nav = Vec::new();
    let mut node = root;
    while node.children.len() == 1 && node.children[0].is_dir {
        nav.push(0);
        node = &node.children[0];
    }
    nav
}

/// Maximum path nesting we will build a tree for. Real Unreal asset paths are ~10-15 deep; a path
/// with thousands of segments only comes from corrupt/crafted input (e.g. a hand-written `.sqize`),
/// and building it would recurse per segment and overflow the stack. We drop such entries.
pub const MAX_PATH_DEPTH: usize = 64;

pub fn build_tree(root_name: &str, files: &[FileEntry]) -> Node {
    let mut b = Builder::default();
    for f in files {
        let parts: Vec<&str> = f.path.split('/').filter(|s| !s.is_empty()).collect();
        if parts.is_empty() || parts.len() > MAX_PATH_DEPTH {
            continue;
        }
        b.insert(&parts, f.compressed, f.uncompressed);
    }
    b.into_node(root_name.to_string())
}

/// Unreal cooked-asset component extensions merged per stem when grouping.
const ASSET_PART_EXTS: [&str; 5] = ["uasset", "umap", "uexp", "ubulk", "uptnl"];

fn split_stem_ext(name: &str) -> (&str, String) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, ext.to_ascii_lowercase()),
        _ => (name, String::new()),
    }
}

/// Merge each Unreal asset's sibling parts (Foo.uasset + Foo.uexp + Foo.ubulk)
/// within a directory into one leaf sized by their total. Returns a new tree.
pub fn group_assets(node: &Node) -> Node {
    let mut children: Vec<Node> = Vec::new();
    let mut groups: std::collections::BTreeMap<String, Vec<&Node>> = std::collections::BTreeMap::new();
    for c in &node.children {
        if c.is_dir {
            children.push(group_assets(c));
            continue;
        }
        let (stem, ext) = split_stem_ext(&c.name);
        if ASSET_PART_EXTS.contains(&ext.as_str()) {
            groups.entry(stem.to_string()).or_default().push(c);
        } else {
            children.push(c.clone());
        }
    }
    for (stem, parts) in groups {
        if parts.len() == 1 {
            children.push(parts[0].clone());
            continue;
        }
        let mut ap: Vec<AssetPart> = parts
            .iter()
            .map(|p| AssetPart {
                ext: split_stem_ext(&p.name).1,
                compressed: p.compressed,
                uncompressed: p.uncompressed,
            })
            .collect();
        ap.sort_by_key(|p| std::cmp::Reverse(p.compressed));
        children.push(Node {
            name: stem,
            compressed: ap.iter().map(|p| p.compressed).fold(0u64, u64::saturating_add),
            uncompressed: ap.iter().map(|p| p.uncompressed).fold(0u64, u64::saturating_add),
            is_dir: false,
            children: Vec::new(),
            parts: ap,
        });
    }
    children.sort_by_key(|c| std::cmp::Reverse(c.compressed));
    Node {
        name: node.name.clone(),
        compressed: node.compressed,
        uncompressed: node.uncompressed,
        is_dir: node.is_dir,
        children,
        parts: node.parts.clone(),
    }
}

/// Flatten the grouped tree back into a file list (asset stems with summed sizes), so a
/// grouped build can be fed into the diff.
pub fn group_files(root_name: &str, files: &[FileEntry]) -> Vec<FileEntry> {
    fn walk(node: &Node, prefix: &str, out: &mut Vec<FileEntry>) {
        for c in &node.children {
            let path = if prefix.is_empty() { c.name.clone() } else { format!("{prefix}/{}", c.name) };
            if c.is_dir {
                walk(c, &path, out);
            } else {
                out.push(FileEntry { path, compressed: c.compressed, uncompressed: c.uncompressed });
            }
        }
    }
    let grouped = group_assets(&build_tree(root_name, files));
    let mut out = Vec::new();
    walk(&grouped, "", &mut out);
    out
}

/// Legend category key for a file extension (matches `treemap::legend` labels).
pub fn category_for_ext(ext: &str) -> &'static str {
    match ext {
        "uexp" => "uexp",
        "ubulk" | "uptnl" => "ubulk",
        "uasset" | "umap" => "uasset/umap",
        "ushaderbytecode" => "shader",
        "mp4" | "bk2" | "webm" => "video",
        "wem" | "bnk" | "ogg" | "wav" => "audio",
        "bin" => "data",
        "ini" | "json" | "uplugin" | "uproject" | "txt" => "config",
        _ => "other",
    }
}

/// Legend category for a node (a grouped asset uses its dominant part).
pub fn node_category(node: &Node) -> &'static str {
    match node.parts.first() {
        Some(p) => category_for_ext(&p.ext),
        None => category_for_ext(&node.name.rsplit('.').next().unwrap_or("").to_ascii_lowercase()),
    }
}

/// Prune a tree to leaves passing the filters; directories keep only surviving
/// children and are re-summed. Returns None when nothing survives.
pub fn filter_tree(node: &Node, hidden: &std::collections::HashSet<String>, min_size: u64) -> Option<Node> {
    if node.is_dir {
        let mut children = Vec::new();
        let (mut tc, mut tu) = (0u64, 0u64);
        for c in &node.children {
            if let Some(k) = filter_tree(c, hidden, min_size) {
                tc = tc.saturating_add(k.compressed);
                tu = tu.saturating_add(k.uncompressed);
                children.push(k);
            }
        }
        if children.is_empty() {
            return None;
        }
        Some(Node { name: node.name.clone(), compressed: tc, uncompressed: tu, is_dir: true, children, parts: Vec::new() })
    } else if node.compressed < min_size || hidden.contains(node_category(node)) {
        None
    } else {
        Some(node.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fe(path: &str, c: u64, u: u64) -> FileEntry {
        FileEntry {
            path: path.into(),
            compressed: c,
            uncompressed: u,
        }
    }

    #[test]
    fn build_tree_sums_children() {
        let files = vec![fe("a/b/x.uexp", 10, 30), fe("a/b/y.ubulk", 5, 5), fe("a/z.bin", 20, 40)];
        let root = build_tree("root", &files);
        assert_eq!(root.compressed, 35);
        assert_eq!(root.uncompressed, 75);
        let a = root.children.iter().find(|n| n.name == "a").unwrap();
        assert_eq!(a.compressed, 35);
        let b = a.children.iter().find(|n| n.name == "b").unwrap();
        assert_eq!(b.compressed, 15);
        assert_eq!(b.uncompressed, 35);
    }

    #[test]
    fn initial_nav_skips_single_dir_chain() {
        let files = vec![fe("wrap/x/f1", 1, 1), fe("wrap/y/f2", 1, 1)];
        let root = build_tree("root", &files);
        let nav = initial_nav(&root);
        assert_eq!(nav.len(), 1);
        assert_eq!(root.children[nav[0]].name, "wrap");
    }

    #[test]
    fn initial_nav_keeps_loose_siblings_visible() {
        // A folder with one subdir AND a loose file must NOT be auto-skipped, or the file vanishes.
        let files = vec![fe("wrap/sub/f", 1, 1), fe("wrap/big.bin", 100, 100)];
        let root = build_tree("root", &files);
        let nav = initial_nav(&root);
        assert_eq!(nav, vec![0]); // descends into the single wrapper "wrap"...
        let wrap = &root.children[nav[0]];
        assert_eq!(wrap.name, "wrap");
        assert_eq!(wrap.children.len(), 2); // ...but stops there, so "big.bin" stays visible
    }

    #[test]
    fn initial_nav_stops_at_branching_root() {
        let files = vec![fe("a/f", 1, 1), fe("b/f", 1, 1)];
        let root = build_tree("root", &files);
        assert!(initial_nav(&root).is_empty());
    }

    #[test]
    fn group_assets_merges_sibling_parts() {
        let files = vec![
            fe("G/Content/car.uasset", 2, 4),
            fe("G/Content/car.uexp", 10, 30),
            fe("G/Content/car.ubulk", 100, 100),
            fe("G/Content/note.txt", 5, 5),
            fe("G/Content/lonely.uasset", 7, 9),
        ];
        let grouped = group_assets(&build_tree("OBB", &files));
        let g = grouped.children.iter().find(|n| n.name == "G").unwrap();
        let content = g.children.iter().find(|n| n.name == "Content").unwrap();
        // car (merged 3 parts) + note.txt + lonely.uasset (single part, left as-is) = 3
        assert_eq!(content.children.len(), 3);
        let car = content.children.iter().find(|n| n.name == "car").unwrap();
        assert!(!car.is_dir);
        assert_eq!(car.compressed, 112);
        assert_eq!(car.uncompressed, 134);
        assert_eq!(car.parts.len(), 3);
        assert_eq!(car.parts[0].ext, "ubulk"); // largest part first
        assert!(content.children.iter().any(|n| n.name == "note.txt" && n.parts.is_empty()));
        assert!(content.children.iter().any(|n| n.name == "lonely.uasset" && n.parts.is_empty()));
    }
}
