//! The on/off switch of each adapter and of each own tool, set in the dashboard and kept in `adapters-off.json` of the
//! state dir (`{"off": ["brave", "tool:myjob"]}`: an adapter by its id, an own tool as `tool:NAME`; written to a
//! temporary file and renamed, so a reader never sees half a file). `last-use.json` next to it keeps when each one was
//! last named by a run (same keys), for the dashboard list.
//!
//! A switched-off adapter is not written into a run, `adapters.NAME` says "adapter NAME is switched off in the dashboard",
//! `adapters.list()` shows `enabled: false` and `keyed: false`, and the host refuses its HTTP calls. `core` and `list` are
//! part of every run and cannot be switched off. A file that cannot be read or parsed counts as "all on".

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};

/// Parts of every run, not adapters.
pub const CORE: &[&str] = &["core", "list"];

static DIR: OnceLock<PathBuf> = OnceLock::new();
static WRITE: Mutex<()> = Mutex::new(());

/// The state dir, once, at start.
pub fn init(dir: &Path) {
    let _ = DIR.set(dir.to_path_buf());
}

/// The state dir of this process (None before `init`, as in unit tests).
pub fn dir() -> Option<&'static Path> {
    DIR.get().map(PathBuf::as_path)
}

fn file(dir: &Path) -> PathBuf {
    dir.join("adapters-off.json")
}

/// The ids that are off in this folder.
pub fn read(dir: &Path) -> BTreeSet<String> {
    let Ok(t) = std::fs::read_to_string(file(dir)) else { return BTreeSet::new() };
    serde_json::from_str::<Value>(&t).ok().and_then(|v| v["off"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(String::from).collect())).unwrap_or_default()
}

/// The ids that are off now (empty before `init`, as in unit tests).
pub fn off() -> BTreeSet<String> {
    DIR.get().map(|d| read(d)).unwrap_or_default()
}

/// The list of off ids as a JSON array, for the TypeScript prelude of a run.
pub fn off_json() -> String {
    json!(off()).to_string()
}

/// Switch `id` on or off in `dir`; `known` are the ids of the registry. Returns the new set.
pub fn set_in(dir: &Path, known: &[&str], id: &str, enabled: bool) -> Result<BTreeSet<String>, String> {
    if CORE.contains(&id) {
        return Err(format!("{id} is part of every run and cannot be switched off"));
    }
    if !known.contains(&id) {
        return Err(format!("unknown adapter or own tool {id:?}"));
    }
    let _g = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut s = read(dir);
    if enabled {
        s.remove(id);
    } else {
        s.insert(id.to_string());
    }
    let tmp = dir.join(format!("adapters-off.json.tmp-{}", std::process::id()));
    std::fs::write(&tmp, format!("{}\n", json!({"off": s}))).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, file(dir)).map_err(|e| e.to_string())?;
    Ok(s)
}

/// The key of an own tool in the off list and in `last-use.json`.
pub fn tool_key(name: &str) -> String {
    format!("tool:{name}")
}

/// Is this own tool switched off now?
pub fn tool_off(name: &str) -> bool {
    off().contains(&tool_key(name))
}

/// Seconds of the last run that named each adapter or own tool.
pub fn last_use() -> BTreeMap<String, i64> {
    DIR.get().map(|d| read_use(d)).unwrap_or_default()
}

fn read_use(dir: &Path) -> BTreeMap<String, i64> {
    let Ok(t) = std::fs::read_to_string(dir.join("last-use.json")) else { return BTreeMap::new() };
    serde_json::from_str::<BTreeMap<String, i64>>(&t).unwrap_or_default()
}

/// Remember that a run named `keys` at `ts`. Best effort: a failed write loses a time stamp, nothing else.
pub fn touch_in(dir: &Path, keys: &[String], ts: i64) {
    if keys.is_empty() {
        return;
    }
    let _g = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut m = read_use(dir);
    for k in keys {
        m.insert(k.clone(), ts);
    }
    let tmp = dir.join(format!("last-use.json.tmp-{}", std::process::id()));
    if std::fs::write(&tmp, format!("{}\n", json!(m))).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join("last-use.json"));
    }
}

pub fn touch(keys: &[String], ts: i64) {
    if let Some(d) = DIR.get() {
        touch_in(d, keys, ts);
    }
}

/// `set_in` on the state dir of this process.
pub fn set(known: &[&str], id: &str, enabled: bool) -> Result<BTreeSet<String>, String> {
    match DIR.get() {
        Some(d) => set_in(d, known, id, enabled),
        None => Err("no state dir".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(n: &str) -> PathBuf {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let d = std::env::temp_dir().join(format!("codemode-switch-{n}-{}-{t}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn switching_is_kept_in_a_file_and_core_stays_on() {
        let d = tmp("a");
        let known = ["brave", "gmail", "ddg"];
        assert!(read(&d).is_empty(), "no file: all on");
        assert_eq!(set_in(&d, &known, "gmail", false).unwrap().into_iter().collect::<Vec<_>>(), ["gmail"]);
        assert_eq!(set_in(&d, &known, "brave", false).unwrap().len(), 2);
        assert_eq!(read(&d).into_iter().collect::<Vec<_>>(), ["brave", "gmail"]);
        assert_eq!(set_in(&d, &known, "gmail", true).unwrap().into_iter().collect::<Vec<_>>(), ["brave"]);
        assert_eq!(set_in(&d, &known, "brave", false).unwrap().len(), 1, "twice is the same");
        assert!(set_in(&d, &known, "core", false).unwrap_err().contains("cannot be switched off"));
        assert!(set_in(&d, &known, "list", false).is_err());
        assert!(set_in(&d, &known, "nope", false).unwrap_err().contains("unknown adapter or own tool"));
        let names: Vec<String> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["adapters-off.json"], "no temporary file is left: {names:?}");
    }

    #[test]
    fn own_tools_have_their_own_keys_and_last_use_is_kept() {
        let d = tmp("c");
        let known = ["brave", "tool:job"];
        assert_eq!(tool_key("job"), "tool:job");
        assert!(set_in(&d, &known, "tool:job", false).unwrap().contains("tool:job"));
        assert!(set_in(&d, &known, "tool:other", false).is_err(), "not a known tool");
        assert!(set_in(&d, &known, "job", false).is_err(), "a tool is not an adapter id");
        touch_in(&d, &["brave".into(), "tool:job".into()], 1000);
        touch_in(&d, &["brave".into()], 2000);
        touch_in(&d, &[], 3000);
        let m = read_use(&d);
        assert_eq!((m["brave"], m["tool:job"], m.len()), (2000, 1000, 2));
        let names: Vec<String> = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.contains("tmp")), "{names:?}");
    }

    #[test]
    fn a_broken_file_means_all_on() {
        let d = tmp("b");
        std::fs::write(file(&d), "{not json").unwrap();
        assert!(read(&d).is_empty());
        std::fs::write(file(&d), r#"{"off": ["x", 3, "y"]}"#).unwrap();
        assert_eq!(read(&d).len(), 2);
    }
}
