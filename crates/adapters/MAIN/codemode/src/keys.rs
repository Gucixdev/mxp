//! Keys typed in the dashboard (connectors tab), kept in a file of the codemode host.
//!
//! The file is `keys/keys.env` in the state dir: `NAME=value` lines, the format of `~/.secrets`, in a folder of mode 0700,
//! the file itself 0600, written to a temporary file in the same folder and renamed, so a reader never sees half a file. It is
//! the last source of `omni::Cfg`: the environment, `~/.secrets` and `~/.config/openapi/keys.env` win over it, so a key
//! the user already has there is never replaced behind his back.
//!
//! Write only: a key can be set and cleared; what leaves this module is the names and whether each is set, never a value,
//! not even a prefix. Only names that an adapter manifest lists under its keys can be set (no arbitrary variable, nothing with
//! `PATH` or `LD_` in it). The folder is hidden inside the sandbox of every run (`exec.rs`), as `~/.secrets` is. No error
//! text of this module holds the value or a name that does not look like a variable name.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// A longer value is refused (the longest real tokens, Google and Microsoft access tokens, are about 2,500 characters).
pub const MAX_VALUE: usize = 4096;

static WRITE: Mutex<()> = Mutex::new(());

pub fn folder(state: &Path) -> PathBuf {
    state.join("keys")
}

pub fn file(state: &Path) -> PathBuf {
    folder(state).join("keys.env")
}

/// The folder and an empty file, once at start (0700 and 0600). The empty file and the folder always exist, so the sandbox can
/// hide the folder even for a key that is saved while a run is going.
pub fn init(state: &Path) -> std::io::Result<()> {
    let d = folder(state);
    std::fs::create_dir_all(&d)?;
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700))?;
    match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(file(state)) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// The folder of this process that the sandbox must hide (None before `switch::init`, or when it does not exist).
pub fn mask_dir() -> Option<PathBuf> {
    crate::switch::dir().map(folder).filter(|d| d.is_dir())
}

/// Looks like a variable name that may be stored: upper case, digits and `_`, 3 to 64 characters, nothing with `PATH` or `LD_`.
pub fn name_ok(n: &str) -> bool {
    (3..=64).contains(&n.len()) && n.starts_with(|c: char| c.is_ascii_uppercase()) && n.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_') && !n.contains("PATH") && !n.contains("LD_")
}

/// The names the dashboard may set: the key names of every adapter manifest.
pub fn allowed() -> BTreeSet<String> {
    crate::adapters::all().iter().flat_map(|a| crate::adapters::key_names(&a.manifest)).filter(|n| name_ok(n)).collect()
}

/// A name for an error text: itself when it looks like a variable name, else nothing (a secret pasted into the wrong field must not come back).
fn shown(n: &str) -> String {
    if name_ok(n) { format!("{n:?}") } else { "that name".into() }
}

/// What is stored (a missing file is empty; one that group or others can access is refused by `load_keyfile`, and so reads as empty).
fn read_in(state: &Path) -> BTreeMap<String, String> {
    crate::omni::load_keyfile(&file(state)).map(|m| m.into_iter().collect()).unwrap_or_default()
}

/// Is `name` stored in the file of this process?
pub fn here(name: &str) -> bool {
    crate::switch::dir().is_some_and(|d| read_in(d).contains_key(name))
}

/// The stored value, for `omni::Cfg` (the only reader of values).
pub fn lookup(name: &str) -> Option<String> {
    crate::switch::dir().and_then(|d| read_in(d).remove(name))
}

/// A value to store: surrounding blanks (a pasted newline) are dropped; the rest is printable ASCII without blanks or quotes,
/// the form `load_keyfile` reads back unchanged.
fn clean(v: &str) -> Result<&str, String> {
    let v = v.trim();
    if v.is_empty() {
        return Err("the value is empty".into());
    }
    if v.len() > MAX_VALUE {
        return Err(format!("the value is longer than {MAX_VALUE} characters"));
    }
    if !v.bytes().all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\'') {
        return Err("the value must be printable ASCII without spaces or quotes".into());
    }
    Ok(v)
}

fn write_in(state: &Path, m: &BTreeMap<String, String>) -> Result<(), String> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let f = file(state);
    let tmp = folder(state).join(format!("keys.env.tmp-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let body: String = m.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    let put = || -> std::io::Result<()> {
        let mut o = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp)?;
        o.write_all(body.as_bytes())?;
        o.sync_all()?;
        std::fs::rename(&tmp, &f)
    };
    put().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("could not write the key file: {}", e.kind())
    })
}

/// Make the file 0600 again if someone widened it (`load_keyfile` would refuse it), then read it.
fn load_for_write(state: &Path) -> Result<BTreeMap<String, String>, String> {
    std::fs::create_dir_all(folder(state)).map_err(|e| format!("key folder: {}", e.kind()))?;
    let _ = std::fs::set_permissions(folder(state), std::fs::Permissions::from_mode(0o700));
    if file(state).is_file() {
        let _ = std::fs::set_permissions(file(state), std::fs::Permissions::from_mode(0o600));
    }
    Ok(read_in(state))
}

/// Store `value` under `name`. `allowed` are the names of the manifests.
pub fn set_in(state: &Path, allowed: &BTreeSet<String>, name: &str, value: &str) -> Result<(), String> {
    if !name_ok(name) || !allowed.contains(name) {
        return Err(format!("{} is not a key name of any adapter (adapters action=keys lists them)", shown(name)));
    }
    let v = clean(value)?;
    let _g = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut m = load_for_write(state)?;
    m.insert(name.to_string(), v.to_string());
    write_in(state, &m)
}

/// Remove `name` from the file; whether it was there.
pub fn clear_in(state: &Path, allowed: &BTreeSet<String>, name: &str) -> Result<bool, String> {
    if !name_ok(name) || !allowed.contains(name) {
        return Err(format!("{} is not a key name of any adapter (adapters action=keys lists them)", shown(name)));
    }
    let _g = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut m = load_for_write(state)?;
    let was = m.remove(name).is_some();
    if was {
        write_in(state, &m)?;
    }
    Ok(was)
}

pub fn set(name: &str, value: &str) -> Result<(), String> {
    match crate::switch::dir() {
        Some(d) => set_in(d, &allowed(), name, value),
        None => Err("no state dir".into()),
    }
}

pub fn clear(name: &str) -> Result<bool, String> {
    match crate::switch::dir() {
        Some(d) => clear_in(d, &allowed(), name),
        None => Err("no state dir".into()),
    }
}

/// `here` (a value is in this file; one set by the host still wins, and `here` stays so that it can be cleared), `host` (set by the environment or a key file of the host) or `no`. `any` says whether the
/// host's merged lookup finds a value.
pub fn state_of(name: &str, any: bool) -> &'static str {
    if here(name) { "here" } else if any { "host" } else { "no" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmp(n: &str) -> PathBuf {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let d = std::env::temp_dir().join(format!("codemode-keys-{n}-{}-{t}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        init(&d).unwrap();
        d
    }

    fn walk(d: &Path) -> Vec<PathBuf> {
        let mut o = Vec::new();
        for e in std::fs::read_dir(d).unwrap().flatten() {
            if e.path().is_dir() { o.extend(walk(&e.path())) } else { o.push(e.path()) }
        }
        o
    }

    fn names(s: &[&str]) -> BTreeSet<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    // a token built at run time, so that no secret-shaped literal is in the source
    fn token() -> String {
        ["glpat-", "x7Q2", "k9Zp", "A1b2C3d4"].concat()
    }

    #[test]
    fn the_names_that_may_be_set_are_the_manifest_keys_and_nothing_else() {
        let a = allowed();
        for n in ["SLACK_TOKEN", "NOTION_API_KEY", "GOOGLE_REFRESH_TOKEN", "SEARXNG_URL", "CODERABBIT_API_KEY"] {
            assert!(a.contains(n), "{n}");
        }
        assert!(a.len() >= 15, "{}", a.len());
        for n in ["PATH", "LD_PRELOAD", "HOME", "OMNIAPI_KEYS", "OMNIAPI_FAKE", "MXP_STATE", "SLACK_TOKEN_X", "slack_token", "", "A"] {
            assert!(!a.contains(n), "{n} must not be settable");
        }
        // none of the names has PATH or LD_ in it, so the rule costs nothing today
        assert!(a.iter().all(|n| !n.contains("PATH") && !n.contains("LD_")));
        assert!(!name_ok("MY_PATH_KEY") && !name_ok("LD_LIBRARY_X") && !name_ok("BUILD_KEY") && name_ok("MY_KEY"));
    }

    #[test]
    fn a_key_is_stored_0600_in_one_file_read_back_by_the_host_and_cleared() {
        let d = tmp("a");
        let ok = names(&["SLACK_TOKEN", "NOTION_API_KEY"]);
        let t = token();
        set_in(&d, &ok, "SLACK_TOKEN", &format!("  {t}\n")).unwrap();
        set_in(&d, &ok, "NOTION_API_KEY", "other-value-1").unwrap();
        let m = crate::omni::load_keyfile(&file(&d)).unwrap();
        assert_eq!(m["SLACK_TOKEN"], t, "blanks around the paste are dropped");
        assert_eq!(m.len(), 2);
        assert_eq!(std::fs::metadata(file(&d)).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(folder(&d)).unwrap().permissions().mode() & 0o777, 0o700);
        set_in(&d, &ok, "SLACK_TOKEN", "replaced-value-2").unwrap();
        assert_eq!(crate::omni::load_keyfile(&file(&d)).unwrap()["SLACK_TOKEN"], "replaced-value-2");
        assert!(clear_in(&d, &ok, "SLACK_TOKEN").unwrap());
        assert!(!clear_in(&d, &ok, "SLACK_TOKEN").unwrap(), "twice: it was not there");
        assert_eq!(crate::omni::load_keyfile(&file(&d)).unwrap().keys().collect::<Vec<_>>(), ["NOTION_API_KEY"]);
        let left: Vec<String> = walk(&d).iter().map(|p| p.strip_prefix(&d).unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(left, ["keys/keys.env"], "no temporary file is left");
    }

    #[test]
    fn the_value_is_in_no_file_but_the_key_file_and_in_no_error_text() {
        let d = tmp("b");
        let ok = names(&["SLACK_TOKEN"]);
        let t = token();
        set_in(&d, &ok, "SLACK_TOKEN", &t).unwrap();
        let mut errs = vec![
            set_in(&d, &ok, "NOPE_KEY", &t).unwrap_err(),
            set_in(&d, &ok, &t, "x").unwrap_err(),
            set_in(&d, &ok, "SLACK_TOKEN", &format!("{t} {t}")).unwrap_err(),
            set_in(&d, &ok, "SLACK_TOKEN", &format!("{t}\"")).unwrap_err(),
            set_in(&d, &ok, "SLACK_TOKEN", &format!("{t}\nB=c")).unwrap_err(),
            set_in(&d, &ok, "SLACK_TOKEN", &"x".repeat(MAX_VALUE + 1)).unwrap_err(),
            set_in(&d, &ok, "SLACK_TOKEN", "  ").unwrap_err(),
            clear_in(&d, &ok, &t).unwrap_err(),
        ];
        errs.push(shown(&t));
        errs.push(shown("SLACK_TOKEN"));
        for e in &errs {
            assert!(!e.contains(&t) && !e.contains("x7Q2"), "a value is in an error: {e}");
        }
        assert_eq!(shown("SLACK_TOKEN"), "\"SLACK_TOKEN\"");
        assert_eq!(shown(&t), "that name");
        // the refused calls changed nothing
        assert_eq!(crate::omni::load_keyfile(&file(&d)).unwrap()["SLACK_TOKEN"], t);
        // the value is in the key file and in no other file of the state dir
        for p in walk(&d) {
            let has = std::fs::read_to_string(&p).unwrap().contains(&t);
            assert_eq!(has, p == file(&d), "{}", p.display());
        }
    }

    #[test]
    fn a_widened_file_is_made_private_again_by_the_next_write_and_a_broken_one_reads_as_empty() {
        let d = tmp("c");
        let ok = names(&["SLACK_TOKEN"]);
        set_in(&d, &ok, "SLACK_TOKEN", "value-one-1").unwrap();
        std::fs::set_permissions(file(&d), std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(read_in(&d).is_empty(), "others can read it: refused, as for ~/.secrets");
        set_in(&d, &ok, "NOTION_API_KEY_X", "v").unwrap_err();
        set_in(&d, &names(&["SLACK_TOKEN", "NOTION_API_KEY"]), "NOTION_API_KEY", "value-two-2").unwrap();
        assert_eq!(std::fs::metadata(file(&d)).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(read_in(&d).len(), 2, "the old value came back with the mode");
    }

    #[test]
    fn init_is_idempotent_and_keeps_what_is_there() {
        let d = tmp("d");
        set_in(&d, &names(&["SLACK_TOKEN"]), "SLACK_TOKEN", "value-one-1").unwrap();
        init(&d).unwrap();
        assert_eq!(read_in(&d)["SLACK_TOKEN"], "value-one-1");
    }

    /// The state dir of this process for the tests that go through the globals (`here`, `lookup`, `adapters::info`): the first test
    /// to ask makes it, the others use the same one, so each test keeps to key names of its own.
    fn global() -> PathBuf {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let d = std::env::temp_dir().join(format!("codemode-keys-global-{}-{t}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        crate::switch::init(&d);
        let d = crate::switch::dir().unwrap().to_path_buf();
        init(&d).unwrap();
        d
    }

    #[test]
    fn the_order_is_environment_then_key_files_then_the_dashboard_file() {
        let g = global();
        let t = token();
        set_in(&g, &allowed(), "VULTR_API_KEY", &t).unwrap();
        let files = tmp("files");
        let secrets = files.join("secrets");
        std::fs::write(&secrets, ["export VULTR_API_KEY=", "'from-secrets-1'\n", "LINODE_TOKEN=", "from-secrets-2\n"].concat()).unwrap();
        std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o600)).unwrap();
        let none = |_: &str| None;
        let env = |k: &str| (k == "VULTR_API_KEY").then(|| "from-env-0".to_string());
        let list = [secrets.clone()];
        assert_eq!(crate::omni::find_key(&env, &list, "VULTR_API_KEY").as_deref(), Some("from-env-0"), "the environment wins");
        assert_eq!(crate::omni::find_key(&none, &list, "VULTR_API_KEY").as_deref(), Some("from-secrets-1"), "then the key files");
        assert_eq!(crate::omni::find_key(&none, &[], "VULTR_API_KEY").as_deref(), Some(t.as_str()), "the dashboard file only when they have none");
        assert_eq!(crate::omni::find_key(&none, &list, "LINODE_TOKEN").as_deref(), Some("from-secrets-2"));
        assert_eq!(crate::omni::find_key(&none, &list, "DIGITALOCEAN_TOKEN"), None);
        assert!(clear_in(&g, &allowed(), "VULTR_API_KEY").unwrap());
        assert_eq!(crate::omni::find_key(&none, &[], "VULTR_API_KEY"), None, "cleared: gone for the host too");
    }

    #[test]
    fn the_adapter_list_says_where_a_key_is_set_and_never_the_value_and_a_no_key_adapter_turns_ready() {
        let g = global();
        let t = token();
        let cfg = crate::omni::Cfg { fake: None, key: Box::new(|k| crate::omni::find_key(&|n| (n == "NOTION_API_KEY").then(|| "host-value-9".to_string()), &[], k)) };
        let row = |id: &str| crate::adapters::info_with(&cfg, &Default::default()).as_array().unwrap().iter().find(|r| r["id"] == id).unwrap().clone();
        assert_eq!((row("brave")["state"].clone(), row("brave")["key_state"].clone()), (json!("no key"), json!({"BRAVE_API_KEY": "no"})));
        set_in(&g, &allowed(), "BRAVE_API_KEY", &t).unwrap();
        let r = row("brave");
        assert_eq!((r["state"].clone(), r["key_set"].clone(), r["keyed"].clone(), r["key_state"].clone()), (json!("ready"), json!(true), json!(true), json!({"BRAVE_API_KEY": "here"})), "on at the next run, no restart");
        assert_eq!(row("notion")["key_state"], json!({"NOTION_API_KEY": "host"}));
        assert!(!crate::adapters::info_with(&cfg, &Default::default()).to_string().contains(&t), "no value in the list");
        clear_in(&g, &allowed(), "BRAVE_API_KEY").unwrap();
        assert_eq!(row("brave")["state"], "no key");
    }

    #[test]
    fn the_call_that_carries_a_value_is_masked_in_the_bash_history_and_the_runs_table() {
        let d = tmp("hist");
        let t = token();
        // the argument is called `secret`: the history masks by name, the gateway audit hides it by the same word (mxp-core/src/activity.rs)
        let cmds = [
            format!("mx codemode.adapters '{{\"action\":\"key\",\"name\":\"SLACK_TOKEN\",\"secret\":\"{t}\"}}'"),
            format!("mx codemode.adapters '{{\"action\":\"key\",\"name\":\"SLACK_TOKEN\",\"secret\":\"plain-value-123\"}}'"),
            format!("SLACK_TOKEN={t} true"),
        ];
        let h = crate::history::History::new(&d);
        for (i, c) in cmds.iter().enumerate() {
            h.add(&crate::history::Run { ts: i as i64, cwd: "/w", exit: Some(0), ms: 1, snippet: None, timed_out: false, lang: "bash", cmd: c });
        }
        let raw = std::fs::read_to_string(d.join("history.jsonl")).unwrap();
        assert!(!raw.contains(&t) && !raw.contains("plain-value-123") && raw.matches("***").count() >= 3, "{raw}");
    }
}
