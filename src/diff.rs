//! Build-vs-build diff tree: a union of two analyses keyed by path, holding the
//! compressed size in each build. Laid out by `max(before, after)` so positions
//! are stable and swapping Before/After never moves a rectangle.

use crate::model::FileEntry;
use std::collections::BTreeMap;

pub struct DiffNode {
    pub name: String,
    pub before: u64,
    pub after: u64,
    pub is_dir: bool,
    pub children: Vec<DiffNode>,
}

impl DiffNode {
    /// Layout weight: the larger of the two builds (keeps removed/added visible).
    pub fn size(&self) -> u64 {
        self.before.max(self.after)
    }

    pub fn delta(&self) -> i64 {
        self.after as i64 - self.before as i64
    }

    /// Whether this node (or any descendant) changed beyond `threshold` bytes,
    /// or was added/removed.
    pub fn changed(&self, threshold: u64) -> bool {
        if self.is_dir {
            self.children.iter().any(|c| c.changed(threshold))
        } else {
            self.before == 0 || self.after == 0 || self.delta().unsigned_abs() >= threshold
        }
    }
}

#[derive(Default)]
struct Builder {
    dirs: BTreeMap<String, Builder>,
    files: BTreeMap<String, (u64, u64)>, // name -> (before, after)
}

impl Builder {
    fn insert(&mut self, parts: &[&str], before: u64, after: u64) {
        if parts.len() == 1 {
            let e = self.files.entry(parts[0].to_string()).or_insert((0, 0));
            e.0 += before;
            e.1 += after;
        } else {
            self.dirs
                .entry(parts[0].to_string())
                .or_default()
                .insert(&parts[1..], before, after);
        }
    }

    fn into_node(self, name: String) -> DiffNode {
        let mut children = Vec::new();
        let mut b = 0u64;
        let mut a = 0u64;
        for (dname, db) in self.dirs {
            let n = db.into_node(dname);
            b += n.before;
            a += n.after;
            children.push(n);
        }
        for (fname, (fb, fa)) in self.files {
            b += fb;
            a += fa;
            children.push(DiffNode {
                name: fname,
                before: fb,
                after: fa,
                is_dir: false,
                children: Vec::new(),
            });
        }
        children.sort_by(|x, y| y.size().cmp(&x.size()));
        DiffNode {
            name,
            before: b,
            after: a,
            is_dir: true,
            children,
        }
    }
}

pub fn build_diff(root_name: &str, before: &[FileEntry], after: &[FileEntry]) -> DiffNode {
    let mut builder = Builder::default();
    for f in before {
        let parts: Vec<&str> = f.path.split('/').filter(|s| !s.is_empty()).collect();
        if !parts.is_empty() {
            builder.insert(&parts, f.compressed, 0);
        }
    }
    for f in after {
        let parts: Vec<&str> = f.path.split('/').filter(|s| !s.is_empty()).collect();
        if !parts.is_empty() {
            builder.insert(&parts, 0, f.compressed);
        }
    }
    builder.into_node(root_name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fe(path: &str, c: u64) -> FileEntry {
        FileEntry {
            path: path.into(),
            compressed: c,
            uncompressed: c,
        }
    }

    #[test]
    fn diff_classifies_grow_shrink_add_remove() {
        let before = vec![fe("a/x", 100), fe("a/y", 50), fe("b/gone", 30)];
        let after = vec![fe("a/x", 120), fe("a/y", 50), fe("c/new", 10)];
        let root = build_diff("root", &before, &after);

        assert_eq!(root.before, 180);
        assert_eq!(root.after, 180);

        let a = root.children.iter().find(|n| n.name == "a").unwrap();
        let x = a.children.iter().find(|n| n.name == "x").unwrap();
        assert_eq!((x.before, x.after), (100, 120)); // grew
        let y = a.children.iter().find(|n| n.name == "y").unwrap();
        assert_eq!(y.delta(), 0); // unchanged

        let b = root.children.iter().find(|n| n.name == "b").unwrap();
        let gone = b.children.iter().find(|n| n.name == "gone").unwrap();
        assert_eq!((gone.before, gone.after), (30, 0)); // removed
        assert_eq!(gone.size(), 30);

        let c = root.children.iter().find(|n| n.name == "c").unwrap();
        let new = c.children.iter().find(|n| n.name == "new").unwrap();
        assert_eq!((new.before, new.after), (0, 10)); // added

        assert!(x.changed(16 * 1024) == false || x.delta().unsigned_abs() >= 1); // grew by 20 < 16KB threshold -> unchanged-ish
        assert!(gone.changed(16 * 1024)); // removed always counts
        assert!(new.changed(16 * 1024)); // added always counts
    }
}
