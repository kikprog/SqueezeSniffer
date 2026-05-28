//! Size tree model + builder.

use std::collections::BTreeMap;

#[derive(Clone)]
pub struct FileEntry {
    pub path: String,
    pub compressed: u64,
    pub uncompressed: u64,
}

#[derive(Default)]
pub struct Node {
    pub name: String,
    pub compressed: u64,
    pub uncompressed: u64,
    pub is_dir: bool,
    pub children: Vec<Node>,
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
            tc += n.compressed;
            tu += n.uncompressed;
            children.push(n);
        }
        for (fname, fc, fu) in self.files {
            tc += fc;
            tu += fu;
            children.push(Node {
                name: fname,
                compressed: fc,
                uncompressed: fu,
                is_dir: false,
                children: Vec::new(),
            });
        }
        children.sort_by(|a, b| b.compressed.cmp(&a.compressed));
        Node {
            name,
            compressed: tc,
            uncompressed: tu,
            is_dir: true,
            children,
        }
    }
}

/// Initial view: descend through wrapper folders that contain exactly one
/// subdirectory, stopping at the first folder with more than one subfolder.
pub fn initial_nav(root: &Node) -> Vec<usize> {
    let mut nav = Vec::new();
    let mut node = root;
    loop {
        let dirs: Vec<usize> = node
            .children
            .iter()
            .enumerate()
            .filter(|(_, c)| c.is_dir)
            .map(|(i, _)| i)
            .collect();
        if dirs.len() == 1 {
            nav.push(dirs[0]);
            node = &node.children[dirs[0]];
        } else {
            break;
        }
    }
    nav
}

pub fn build_tree(root_name: &str, files: &[FileEntry]) -> Node {
    let mut b = Builder::default();
    for f in files {
        let parts: Vec<&str> = f.path.split('/').filter(|s| !s.is_empty()).collect();
        if parts.is_empty() {
            continue;
        }
        b.insert(&parts, f.compressed, f.uncompressed);
    }
    b.into_node(root_name.to_string())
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
    fn initial_nav_stops_at_branching_root() {
        let files = vec![fe("a/f", 1, 1), fe("b/f", 1, 1)];
        let root = build_tree("root", &files);
        assert!(initial_nav(&root).is_empty());
    }
}
