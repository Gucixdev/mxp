//! Checkpoints: copy files (and the newest Claude session transcript) to a named folder with a manifest,
//! list them, and copy them back somewhere without overwriting anything.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

const SKIP: &[&str] = &["target", ".git", "node_modules", "__pycache__", ".venv"];
const MAX_FILE: u64 = 20 * 1024 * 1024;

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `YYYYMMDD-HHMMSS` in UTC, from epoch seconds.
pub fn stamp(t: i64) -> String {
    let (d, s) = (t.div_euclid(86400), t.rem_euclid(86400));
    let z = d + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}{m:02}{day:02}-{:02}{:02}{:02}", s / 3600, s % 3600 / 60, s % 60)
}

fn safe(name: &str) -> String {
    let n: String = name.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '-' }).collect();
    n.trim_matches('-').chars().take(60).collect()
}

fn walk(p: &Path, out: &mut Vec<PathBuf>) {
    let Ok(md) = fs::symlink_metadata(p) else { return };
    if md.is_file() {
        if md.len() <= MAX_FILE {
            out.push(p.to_path_buf());
        }
    } else if md.is_dir() {
        let Ok(rd) = fs::read_dir(p) else { return };
        let mut v: Vec<_> = rd.filter_map(Result::ok).collect();
        v.sort_by_key(|e| e.file_name());
        for e in v {
            if !SKIP.iter().any(|s| e.file_name() == *s) {
                walk(&e.path(), out);
            }
        }
    }
}

fn newest_session() -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("HOME")?).join(".claude/projects");
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for proj in fs::read_dir(root).ok()?.filter_map(Result::ok) {
        for f in fs::read_dir(proj.path()).ok()?.filter_map(Result::ok) {
            let p = f.path();
            if p.extension().is_some_and(|e| e == "jsonl") {
                if let Ok(t) = f.metadata().and_then(|m| m.modified()) {
                    if best.as_ref().is_none_or(|b| t > b.0) {
                        best = Some((t, p));
                    }
                }
            }
        }
    }
    best.map(|b| b.1)
}

pub fn save(root: &Path, name: &str, note: &str, paths: &[String], session: bool) -> Result<Value, String> {
    let name = safe(name);
    if name.is_empty() {
        return Err("give a name".into());
    }
    let t = now();
    let dir = root.join(format!("{}-{name}", stamp(t)));
    fs::create_dir_all(dir.join("files")).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for p in paths {
        let abs = fs::canonicalize(p).map_err(|e| format!("{p}: {e}"))?;
        let mut list = Vec::new();
        walk(&abs, &mut list);
        for f in list {
            let rel = f.strip_prefix("/").unwrap_or(&f);
            let to = dir.join("files").join(rel);
            if let Some(d) = to.parent() {
                fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            fs::copy(&f, &to).map_err(|e| format!("{}: {e}", f.display()))?;
            files.push(json!({"path": f.to_string_lossy(), "size": fs::metadata(&to).map(|m| m.len()).unwrap_or(0)}));
        }
    }
    let mut sess = Value::Null;
    if session {
        match newest_session() {
            Some(s) => {
                fs::copy(&s, dir.join("session.jsonl")).map_err(|e| e.to_string())?;
                sess = json!(s.file_name().map(|n| n.to_string_lossy().to_string()));
            }
            None => return Err("no session transcript found under ~/.claude/projects".into()),
        }
    }
    let m = json!({"name": name, "note": note, "created": t, "folder": dir.to_string_lossy(), "files": files, "session": sess});
    fs::write(dir.join("manifest.json"), serde_json::to_vec_pretty(&m).unwrap_or_default()).map_err(|e| e.to_string())?;
    Ok(json!({"checkpoint": dir.file_name().map(|n| n.to_string_lossy().to_string()), "files": files.len(), "session": sess}))
}

fn dirs(root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(root).map(|r| r.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.join("manifest.json").exists()).collect()).unwrap_or_default();
    v.sort();
    v
}

pub fn list(root: &Path) -> Value {
    json!(dirs(root).iter().filter_map(|d| {
        let m: Value = serde_json::from_slice(&fs::read(d.join("manifest.json")).ok()?).ok()?;
        Some(json!({"checkpoint": d.file_name()?.to_string_lossy(), "note": m["note"], "files": m["files"].as_array().map_or(0, Vec::len), "session": !m["session"].is_null()}))
    }).collect::<Vec<_>>())
}

/// A checkpoint by its full folder name, or by name when only one has it (the newest wins).
fn find(root: &Path, q: &str) -> Result<PathBuf, String> {
    let all = dirs(root);
    all.iter().rev().find(|d| d.file_name().is_some_and(|n| n.to_string_lossy() == q)).or_else(|| all.iter().rev().find(|d| d.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&format!("-{}", safe(q)))))).cloned().ok_or(format!("no checkpoint {q:?}"))
}

pub fn show(root: &Path, q: &str) -> Result<Value, String> {
    let d = find(root, q)?;
    serde_json::from_slice(&fs::read(d.join("manifest.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// Copies the files of a checkpoint into `to`, under their original paths; a file that already exists there is left alone and named.
pub fn restore(root: &Path, q: &str, to: &str, session_too: bool) -> Result<Value, String> {
    let d = find(root, q)?;
    let to = PathBuf::from(to);
    let mut list = Vec::new();
    walk(&d.join("files"), &mut list);
    let (mut done, mut kept) = (0, Vec::new());
    for f in list {
        let rel = f.strip_prefix(d.join("files")).map_err(|e| e.to_string())?;
        let dst = to.join(rel);
        if dst.exists() {
            kept.push(dst.to_string_lossy().to_string());
            continue;
        }
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        fs::copy(&f, &dst).map_err(|e| e.to_string())?;
        done += 1;
    }
    let mut sess = Value::Null;
    if session_too && d.join("session.jsonl").exists() {
        let dst = to.join("session.jsonl");
        if !dst.exists() {
            fs::create_dir_all(&to).map_err(|e| e.to_string())?;
            fs::copy(d.join("session.jsonl"), &dst).map_err(|e| e.to_string())?;
            sess = json!(dst.to_string_lossy());
        }
    }
    Ok(json!({"restored": done, "left_alone_because_they_exist": kept, "session": sess}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_is_utc_civil_time() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(1_766_448_000), "20251223-000000");
    }

    #[test]
    fn save_list_restore_never_overwrites() {
        let base = std::env::temp_dir().join(format!("mxp-cp-{}", now()));
        let (src, root, out) = (base.join("src"), base.join("cp"), base.join("out"));
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::create_dir_all(src.join("target")).unwrap();
        fs::write(src.join("a.txt"), "one").unwrap();
        fs::write(src.join("sub/b.txt"), "two").unwrap();
        fs::write(src.join("target/junk"), "x").unwrap();
        let r = save(&root, "my checkpoint!", "before refactor", &[src.to_string_lossy().to_string()], false).unwrap();
        assert_eq!(r["files"], 2, "target is skipped");
        assert_eq!(list(&root).as_array().unwrap().len(), 1);
        assert_eq!(show(&root, "my-checkpoint").unwrap()["note"], "before refactor");
        let a = restore(&root, "my-checkpoint", &out.to_string_lossy(), false).unwrap();
        assert_eq!(a["restored"], 2);
        let b = restore(&root, "my-checkpoint", &out.to_string_lossy(), false).unwrap();
        assert_eq!(b["restored"], 0);
        assert_eq!(b["left_alone_because_they_exist"].as_array().unwrap().len(), 2);
    }
}
