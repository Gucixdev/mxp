//! Scanning: the on-disk size and newest time of a tree, the loss of an item, the cache-root children.
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// One thing that could be freed: a top-level entry of a cache root, or a browser cache directory.
#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub size: f64,
    pub loss: f64,
    pub protected: bool,
    pub reason: String, // why it is protected, when it is
    pub also: Vec<PathBuf>, // removed together with the item (the .trashinfo of a trashed file)
}

pub const NOT_CACHE: &str = "not a cache (no cache root, no CACHEDIR.TAG)";
/// Starts with "needs root", so the sums of `check` count it with the other needs-root items.
/// A folder with something inside we cannot remove is cut into its children only above this size; smaller ones stay whole.
const CUT_BLOCKED_ABOVE: f64 = 16.0 * 1024.0 * 1024.0;
pub const BLOCKED: &str = "needs root (a folder inside cannot be emptied by you; run again with sudo)";

/// True when the user running us may write into and search `dir` (what removing an entry of it needs).
fn can_write(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return false };
    unsafe { libc::access(c.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

/// True when the user running us may remove `path`: write and search permission on its parent directory.
pub fn removable(path: &Path) -> bool {
    path.parent().is_some_and(can_write)
}

/// An item the user cannot remove is protected, with the reason, so the plan says what running as root would add.
pub fn needs_root(it: &mut Item) {
    if !it.protected && !removable(&it.path) {
        it.protected = true;
        it.reason = "needs root (run again with sudo)".into();
    }
}

pub struct Measure {
    pub size: f64,
    pub newest: f64, // unix seconds
    pub tagged: bool,
    pub blocked: bool, // a folder inside that we cannot list, or cannot write into: removing the tree would fail halfway
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// On-disk size (blocks*512, hard links counted once), newest mtime/atime, whether the tree carries a
/// CACHEDIR.TAG. Stays on one filesystem, never follows symlinks.
pub fn measure(root: &Path) -> Measure {
    let mut m = Measure { size: 0.0, newest: 0.0, tagged: false, blocked: false };
    let Ok(st) = fs::symlink_metadata(root) else { return m };
    let mut seen = HashSet::new();
    walk(root, &st, st.dev(), &mut seen, &mut m);
    m
}

fn walk(path: &Path, st: &fs::Metadata, dev: u64, seen: &mut HashSet<(u64, u64)>, m: &mut Measure) {
    let is_dir = st.is_dir();
    if !is_dir && st.nlink() > 1 && !seen.insert((st.dev(), st.ino())) {
        return;
    }
    m.size += st.blocks() as f64 * 512.0;
    for t in [st.mtime() as f64 + st.mtime_nsec() as f64 / 1e9, st.atime() as f64 + st.atime_nsec() as f64 / 1e9] {
        if t > m.newest {
            m.newest = t;
        }
    }
    if path.file_name().is_some_and(|n| n == "CACHEDIR.TAG") {
        m.tagged = true;
    }
    if !is_dir {
        return;
    }
    let Ok(rd) = fs::read_dir(path) else {
        m.blocked = true; // cannot list it, so cannot empty it
        return;
    };
    let mut any = false;
    for e in rd.flatten() {
        any = true;
        let p = e.path();
        let Ok(cst) = fs::symlink_metadata(&p) else { continue };
        if cst.dev() != dev {
            continue; // another filesystem: neither the entry nor what is below it
        }
        walk(&p, &cst, dev, seen, m);
    }
    if any && !can_write(path) {
        m.blocked = true; // its entries cannot be unlinked
    }
}

/// loss = exp(-age/tau) * (1 + size/bw): the chance it is needed again times the time to get it back.
pub fn loss(size: f64, newest: f64, tau_days: f64, bw: f64) -> f64 {
    let age = ((now() - newest) / 86400.0).max(0.0);
    (-age / tau_days).exp() * (1.0 + size / bw)
}

/// Measure one path and append it. rebuildable = lives in a cache root or carries a CACHEDIR.TAG.
pub fn add_item(items: &mut Vec<Item>, path: &Path, rebuildable: bool, tau: f64, bw: f64) {
    let m = measure(path);
    if m.size <= 0.0 {
        return;
    }
    let protected = !(rebuildable || m.tagged);
    let mut it = Item {
        path: path.to_path_buf(),
        size: m.size,
        loss: loss(m.size, m.newest, tau, bw),
        protected,
        reason: if protected { NOT_CACHE.into() } else { String::new() },
        also: vec![],
    };
    needs_root(&mut it);
    if m.blocked && !it.protected {
        it.protected = true;
        it.reason = BLOCKED.into();
    }
    items.push(it);
}

/// Like `add_item`, but an item bigger than `split_above` is replaced by its children (down to `depth` levels),
/// so the planner can free part of a huge folder instead of all of it or nothing. A tagged folder makes its
/// children rebuildable too. A folder with something inside that we cannot remove is cut the same way, so only
/// that part is protected and not the whole folder.
pub fn add_split(items: &mut Vec<Item>, path: &Path, rebuildable: bool, tau: f64, bw: f64, split_above: f64, depth: u32) {
    if depth > 0 && fs::symlink_metadata(path).map(|s| s.is_dir()).unwrap_or(false) {
        let m = measure(path);
        if m.size > split_above || (m.blocked && m.size > CUT_BLOCKED_ABOVE) {
            if let Ok(rd) = fs::read_dir(path) {
                let mut kids: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
                if !kids.is_empty() {
                    kids.sort();
                    for k in kids {
                        add_split(items, &k, rebuildable || m.tagged, tau, bw, split_above, depth - 1);
                    }
                    return;
                }
            }
        }
    }
    add_item(items, path, rebuildable, tau, bw);
}

/// Every direct child of root, split when bigger than `split_above`.
pub fn scan_root(items: &mut Vec<Item>, root: &Path, rebuildable: bool, tau: f64, bw: f64, split_above: f64) {
    let Ok(rd) = fs::read_dir(root) else { return };
    let mut kids: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    kids.sort();
    for k in kids {
        add_split(items, &k, rebuildable, tau, bw, split_above, 3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_folder_is_cut_into_children_small_one_is_not() {
        let base = std::env::temp_dir().join(format!("so-split-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("pkg")).unwrap();
        for n in ["a", "b", "c"] {
            fs::write(base.join("pkg").join(n), vec![1u8; 64 * 1024]).unwrap();
        }
        fs::create_dir_all(base.join("tiny")).unwrap();
        fs::write(base.join("tiny/x"), "x").unwrap();
        let mut items = Vec::new();
        scan_root(&mut items, &base, true, 30.0, 5e6, 100.0 * 1024.0);
        let names: Vec<String> = items.iter().map(|i| i.path.strip_prefix(&base).unwrap().display().to_string()).collect();
        assert_eq!(names, vec!["pkg/a", "pkg/b", "pkg/c", "tiny"]);
        assert!(items.iter().all(|i| !i.protected));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_folder_inside_that_is_not_writable_protects_the_item() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("so-blocked-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        for n in ["bad", "hidden", "ok"] {
            fs::create_dir_all(base.join(n).join("sub")).unwrap();
            fs::write(base.join(n).join("sub/f"), vec![1u8; 4096]).unwrap();
            fs::write(base.join(n).join("seen"), vec![1u8; 4096]).unwrap(); // some size that stays visible
        }
        fs::set_permissions(base.join("bad/sub"), fs::Permissions::from_mode(0o555)).unwrap(); // entries cannot be unlinked
        fs::set_permissions(base.join("hidden/sub"), fs::Permissions::from_mode(0o000)).unwrap(); // cannot even be listed
        let root = unsafe { libc::geteuid() } == 0;
        let blocked: Vec<bool> = ["bad", "hidden", "ok"].iter().map(|n| measure(&base.join(n)).blocked).collect();
        let mut items = Vec::new();
        scan_root(&mut items, &base, true, 30.0, 5e6, f64::INFINITY);
        fs::set_permissions(base.join("bad/sub"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(base.join("hidden/sub"), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(blocked, vec![!root, !root, false]);
        let by = |n: &str| items.iter().find(|i| i.path.ends_with(n)).unwrap_or_else(|| panic!("no item {n}"));
        assert!(!by("ok").protected);
        for n in ["bad", "hidden"] {
            assert_eq!(by(n).protected, !root, "{n}");
            if !root {
                assert_eq!(by(n).reason, BLOCKED);
            }
        }
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn a_blocked_folder_is_cut_so_that_only_the_blocked_part_is_protected() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("so-cut-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("pkg/ok")).unwrap();
        fs::write(base.join("pkg/ok/f"), vec![1u8; 17 << 20]).unwrap();
        fs::create_dir_all(base.join("pkg/bad/sub")).unwrap();
        fs::write(base.join("pkg/bad/sub/f"), vec![1u8; 17 << 20]).unwrap();
        fs::set_permissions(base.join("pkg/bad/sub"), fs::Permissions::from_mode(0o555)).unwrap();
        let mut items = Vec::new();
        scan_root(&mut items, &base, true, 30.0, 5e6, f64::INFINITY); // no split by size
        fs::set_permissions(base.join("pkg/bad/sub"), fs::Permissions::from_mode(0o755)).unwrap();
        let names: Vec<(String, bool)> = items.iter().map(|i| (i.path.strip_prefix(&base).unwrap().display().to_string(), i.protected)).collect();
        let root = unsafe { libc::geteuid() } == 0;
        assert_eq!(names, vec![("pkg/bad/sub/f".to_string(), !root), ("pkg/ok".to_string(), false)]);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn unwritable_parent_means_needs_root() {
        let mut it = Item { path: PathBuf::from("/usr/bin/true"), size: 1.0, loss: 1.0, protected: false, reason: String::new(), also: vec![] };
        needs_root(&mut it);
        assert_eq!(it.protected, unsafe { libc::geteuid() } != 0);
    }
}
