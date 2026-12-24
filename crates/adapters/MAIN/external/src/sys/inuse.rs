//! In-use guard: an item is protected while a process has it as its working directory or holds a file inside it
//! open. Read from /proc, so it does not depend on program names. Only processes we may look at (our own user's)
//! are seen; this process is skipped.
use crate::sys::scan::Item;
use std::fs;
use std::path::PathBuf;

pub const IN_USE: &str = "in use (a process has it open or as its working directory)";

/// The working directory and the open files of every process we may look at.
pub fn paths() -> Vec<PathBuf> {
    let me = std::process::id().to_string();
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir("/proc") else { return out };
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(pid) = name.to_str() else { continue };
        if pid == me || pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let dir = e.path();
        if let Ok(p) = fs::read_link(dir.join("cwd")) {
            out.push(p);
        }
        if let Ok(fds) = fs::read_dir(dir.join("fd")) {
            out.extend(fds.flatten().filter_map(|f| fs::read_link(f.path()).ok()));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Protect every item that has one of `used` at or below its path (whole path components, so `/a/bc` is not in `/a/b`).
pub fn mark(items: &mut [Item], used: &[PathBuf]) {
    for it in items.iter_mut() {
        if !it.protected && used.iter().any(|u| u.starts_with(&it.path)) {
            it.protected = true;
            it.reason = IN_USE.into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    fn item(p: &str) -> Item {
        Item { path: PathBuf::from(p), size: 1.0, loss: 1.0, protected: false, reason: String::new(), also: vec![] }
    }

    #[test]
    fn matches_whole_components_only() {
        let mut items = vec![item("/a/b"), item("/a/bc"), item("/x")];
        mark(&mut items, &[PathBuf::from("/a/b/deep/file"), PathBuf::from("/a/other")]);
        let p: Vec<bool> = items.iter().map(|i| i.protected).collect();
        assert_eq!(p, vec![true, false, false]);
        assert_eq!(items[0].reason, IN_USE);
    }

    #[test]
    fn a_process_with_its_cwd_in_a_folder_protects_it_and_only_it() {
        let base = std::env::temp_dir().join(format!("so-inuse-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("busy")).unwrap();
        fs::create_dir_all(base.join("idle")).unwrap();
        let mut child = Command::new("sleep").arg("30").current_dir(base.join("busy")).spawn().unwrap();
        let busy = fs::canonicalize(base.join("busy")).unwrap();
        let idle = fs::canonicalize(base.join("idle")).unwrap();
        let used = paths();
        let _ = child.kill();
        let _ = child.wait();
        let mut items = vec![item(busy.to_str().unwrap()), item(idle.to_str().unwrap())];
        mark(&mut items, &used);
        assert!(items[0].protected, "the folder a process runs in");
        assert!(!items[1].protected);
        assert!(!used.iter().any(|u| Path::new(u).starts_with(&idle)));
        let _ = fs::remove_dir_all(&base);
    }
}
