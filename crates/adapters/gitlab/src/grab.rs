//! Tool `grab`: fetch one file, a folder, or a release asset of a remote repository without cloning it.
//! Archives are checked before anything is written: only regular files and folders, no `..`, no absolute names, no
//! links, bounded count and size. Extraction uses the system GNU `tar` with fixed arguments. Nothing is overwritten.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::forge::{self, Provider, Target, js, st};
use crate::net;
use crate::text::{enc, line, ok_ref, ok_rel, sanitize, state_dir};

const ACTIONS: &str = "file, dir, asset";
const MAX_FILE: usize = 20_000_000;
const MAX_ARCHIVE: usize = 64_000_000;
const MAX_ASSET: u64 = 300_000_000;
const MAX_MEMBERS: usize = 20_000;
const MAX_UNPACKED: u64 = 500_000_000;

pub fn run(a: &crate::Args) -> Result<String, String> {
    let act = a.s("action").ok_or_else(|| format!("`action` is required: {ACTIONS}"))?;
    if !ACTIONS.split(", ").any(|x| x == act) {
        return Err(format!("unknown action {act:?}; use {ACTIONS}"));
    }
    let t = forge::target(a)?;
    let rf = a.s("ref").map(ok_ref).transpose()?;
    let file = a.s("file").map(|f| f.trim_matches('/')).map(ok_rel).transpose()?;
    let to = a.s("to").map(expand);
    match act {
        "file" => get_file(&t, file.ok_or("`file` is required: the path inside the repository")?, rf, to.as_deref()),
        "dir" => get_dir(&t, file.unwrap_or(""), rf, to),
        _ => get_asset(&t, rf, a.s("name"), to),
    }
}

fn expand(p: &str) -> PathBuf {
    match p.strip_prefix("~/") {
        Some(r) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(r),
        None => PathBuf::from(p),
    }
}

fn enc_path(p: &str) -> String {
    p.split('/').map(enc).collect::<Vec<_>>().join("/")
}

fn base_name(t: &Target) -> String {
    t.project.rsplit('/').next().unwrap_or("repo").to_string()
}

fn safe_name(n: &str) -> Result<String, String> {
    let b = n.rsplit(['/', '\\']).next().unwrap_or("");
    if b.is_empty() || b == "." || b == ".." || b.contains('\0') {
        return Err(format!("bad file name {n:?}"));
    }
    Ok(b.to_string())
}

fn is_text(b: &[u8]) -> bool {
    !b.contains(&0) && std::str::from_utf8(b).is_ok()
}

/// Writes a new file; an existing one is an error, never overwritten.
fn write_new(dir: &Path, name: &str, data: &[u8]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let p = dir.join(name);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&p).map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { format!("{} already exists; I never overwrite: pick another `to`", p.display()) } else { format!("{}: {e}", p.display()) })?;
    f.write_all(data).map_err(|e| e.to_string())?;
    Ok(p)
}

fn get_file(t: &Target, file: &str, rf: Option<&str>, to: Option<&Path>) -> Result<String, String> {
    let q = rf.map(|r| format!("?ref={}", enc(r))).unwrap_or_default();
    let body = if t.provider == Provider::GitHub {
        t.get_raw(&format!("{}/contents/{}{q}", t.repo_path(), enc_path(file)), "application/vnd.github.raw+json", MAX_FILE)?
    } else {
        t.get_raw(&format!("{}/repository/files/{}/raw{q}", t.repo_path(), enc(file)), "*/*", MAX_FILE)?
    };
    if body.first() == Some(&b'[') && serde_json::from_slice::<serde_json::Value>(&body).map(|v| v.is_array()).unwrap_or(false) {
        return Err(format!("{file} is a folder: use action dir"));
    }
    let head = format!("{} {}:{file}{} {} bytes, untrusted content", t.provider.name(), t.project, rf.map(|r| format!("@{r}")).unwrap_or_default(), body.len());
    match to {
        Some(dir) => {
            let p = write_new(dir, &safe_name(file)?, &body)?;
            Ok(format!("saved {} ({} bytes) from {}:{file}", p.display(), body.len(), t.project))
        }
        None if is_text(&body) => Ok(format!("{head}\n{}", sanitize(&String::from_utf8_lossy(&body)))),
        None => Err(format!("{file} is binary ({} bytes): pass `to`, a folder to save it in", body.len())),
    }
}

/// One entry of `tar -tv` (GNU format).
#[derive(Debug, PartialEq)]
pub struct Member {
    pub kind: char,
    pub size: u64,
    pub name: String,
}

pub fn parse_tar_list(raw: &str) -> Result<Vec<Member>, String> {
    let mut v = Vec::new();
    for l in raw.lines() {
        let mut idx = 0;
        let mut toks = Vec::new();
        let b = l.as_bytes();
        for _ in 0..5 {
            while idx < b.len() && b[idx] == b' ' {
                idx += 1;
            }
            let s = idx;
            while idx < b.len() && b[idx] != b' ' {
                idx += 1;
            }
            toks.push(&l[s..idx]);
        }
        while idx < b.len() && b[idx] == b' ' {
            idx += 1;
        }
        if toks.len() < 5 || toks[0].len() < 10 {
            return Err(format!("cannot read the archive listing: {}", line(l, 80)));
        }
        let kind = toks[0].chars().next().unwrap_or('?');
        v.push(Member { kind, size: toks[2].parse().unwrap_or(0), name: l[idx..].to_string() });
    }
    Ok(v)
}

/// Refuses anything but regular files and folders with plain relative names. Returns the common top folder.
pub fn check_members(m: &[Member]) -> Result<String, String> {
    if m.is_empty() {
        return Err("the archive is empty".into());
    }
    if m.len() > MAX_MEMBERS {
        return Err(format!("the archive has {} entries (limit {MAX_MEMBERS})", m.len()));
    }
    let mut total = 0u64;
    let mut top: Option<&str> = None;
    for x in m {
        if x.kind == 'g' || x.kind == 'x' {
            continue;
        }
        if x.kind != '-' && x.kind != 'd' {
            return Err(format!("the archive has a link or special file ({:?} {}); refusing it", x.kind, line(&x.name, 60)));
        }
        let n = x.name.as_str();
        if n.is_empty() || n.starts_with('/') || n.contains('\\') || n.split('/').any(|c| c == "..") || n.chars().any(|c| c.is_control()) {
            return Err(format!("unsafe name in the archive: {}", line(n, 60)));
        }
        total += x.size;
        let first = n.split('/').next().unwrap_or("");
        match top {
            None => top = Some(first),
            Some(t) if t != first => return Err("the archive has more than one top folder".into()),
            _ => {}
        }
    }
    if total > MAX_UNPACKED {
        return Err(format!("the archive unpacks to {} MB (limit {})", total / 1_000_000, MAX_UNPACKED / 1_000_000));
    }
    let t = top.ok_or("the archive has no files")?;
    if t.chars().any(|c| "*?[]".contains(c)) {
        return Err("the archive's top folder has wildcard characters".into());
    }
    Ok(t.to_string())
}

fn tar(args: &[&str], input: &[u8], dir: Option<&Path>) -> Result<(String, String, bool), String> {
    let mut c = Command::new("tar");
    c.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(d) = dir {
        c.current_dir(d);
    }
    let mut ch = c.spawn().map_err(|e| format!("cannot start tar: {e}"))?;
    let mut si = ch.stdin.take().ok_or("no stdin")?;
    let data = input.to_vec();
    let w = std::thread::spawn(move || {
        let _ = si.write_all(&data);
    });
    let mut so = ch.stdout.take().ok_or("no stdout")?;
    let mut se = ch.stderr.take().ok_or("no stderr")?;
    let ro = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = so.by_ref().take(16 << 20).read_to_end(&mut b);
        b
    });
    let re = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = se.by_ref().take(1 << 16).read_to_end(&mut b);
        b
    });
    let start = Instant::now();
    let st = loop {
        match ch.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() > Duration::from_secs(180) => {
                let _ = ch.kill();
                let _ = ch.wait();
                return Err("tar timed out".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(e) => return Err(e.to_string()),
        }
    };
    let _ = w.join();
    Ok((String::from_utf8_lossy(&ro.join().unwrap_or_default()).into_owned(), String::from_utf8_lossy(&re.join().unwrap_or_default()).into_owned(), st.success()))
}

fn get_dir(t: &Target, dir: &str, rf: Option<&str>, to: Option<PathBuf>) -> Result<String, String> {
    let body = if t.provider == Provider::GitHub {
        t.get_raw(&format!("{}/tarball{}", t.repo_path(), rf.map(|r| format!("/{}", enc_path(r))).unwrap_or_default()), "*/*", MAX_ARCHIVE)?
    } else {
        let mut q = Vec::new();
        if let Some(r) = rf {
            q.push(format!("sha={}", enc(r)));
        }
        if !dir.is_empty() {
            q.push(format!("path={}", enc(dir)));
        }
        t.get_raw(&format!("{}/repository/archive.tar.gz?{}", t.repo_path(), q.join("&")), "*/*", MAX_ARCHIVE)?
    };
    if !tar(&["--version"], &[], None).map(|o| o.0.contains("GNU tar")).unwrap_or(false) {
        return Err("grab dir needs GNU tar on PATH".into());
    }
    let (listing, err, ok) = tar(&["-tzv", "--quoting-style=escape", "-f", "-"], &body, None)?;
    if !ok {
        return Err(format!("not a tar.gz archive: {}", line(&err, 120)));
    }
    let members = parse_tar_list(&listing)?;
    let top = check_members(&members)?;
    if dir.chars().any(|c| "*?[]\\".contains(c)) {
        return Err("folder name has wildcard characters".into());
    }
    let prefix = if dir.is_empty() { format!("{top}/") } else { format!("{top}/{dir}/") };
    let files: Vec<&Member> = members.iter().filter(|m| m.kind == '-' && m.name.starts_with(&prefix)).collect();
    if files.is_empty() {
        return Err(format!("no files under {}{} in that ref", if dir.is_empty() { "the repository root" } else { dir }, rf.map(|r| format!(" @{r}")).unwrap_or_default()));
    }
    let bytes: u64 = files.iter().map(|m| m.size).sum();
    let (dest, strip, patterns) = if dir.is_empty() {
        (to.unwrap_or_else(|| state_dir().join("grab")).join(base_name(t)), 1, Vec::new())
    } else {
        (to.unwrap_or_else(|| state_dir().join("grab")), dir.split('/').count(), vec![format!("{top}/{dir}")])
    };
    std::fs::create_dir_all(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let strip_s = format!("--strip-components={strip}");
    let mut args: Vec<&str> = vec!["-xz", "-f", "-", "-C", dest.to_str().ok_or("bad destination")?, &strip_s, "--no-same-owner", "--no-same-permissions", "--keep-old-files"];
    if !patterns.is_empty() {
        args.push("--no-wildcards");
        args.extend(patterns.iter().map(String::as_str));
    }
    let (_, err, ok) = tar(&args, &body, None)?;
    if !ok {
        let e = line(&err, 160);
        return Err(if e.contains("File exists") { format!("{} already has some of these files; I never overwrite: pick another `to`", dest.display()) } else { format!("tar failed: {e}") });
    }
    Ok(format!("grabbed {} files, {} KB from {}:{}{} into {}", files.len(), bytes / 1024, t.project, if dir.is_empty() { "." } else { dir }, rf.map(|r| format!("@{r}")).unwrap_or_default(), dest.display()))
}

fn get_asset(t: &Target, tag: Option<&str>, name: Option<&str>, to: Option<PathBuf>) -> Result<String, String> {
    let rp = t.repo_path();
    let rel = match (t.provider, tag) {
        (Provider::GitHub, None | Some("latest")) => t.get(&format!("{rp}/releases/latest"))?,
        (Provider::GitHub, Some(tag)) => t.get(&format!("{rp}/releases/tags/{}", enc(tag)))?,
        (Provider::GitLab, None | Some("latest")) => t.get(&format!("{rp}/releases?per_page=1"))?.get(0).cloned().ok_or("no releases")?,
        (Provider::GitLab, Some(tag)) => t.get(&format!("{rp}/releases/{}", enc(tag)))?,
    };
    let assets: Vec<serde_json::Value> = if t.provider == Provider::GitHub { js(&rel, "assets").as_array().cloned().unwrap_or_default() } else { js(&rel, "assets.links").as_array().cloned().unwrap_or_default() };
    let names: Vec<String> = assets.iter().map(|a| st(a, "name")).collect();
    let listing = || format!("assets of {}: {}", st(&rel, "tag_name"), if names.is_empty() { "none".into() } else { names.iter().take(15).map(|n| line(n, 60)).collect::<Vec<_>>().join(", ") });
    let pick = match name {
        None if assets.len() == 1 => &assets[0],
        None => return Err(format!("pass `name`; {}", listing())),
        Some(n) => {
            let low = n.to_lowercase();
            let exact: Vec<usize> = (0..assets.len()).filter(|i| names[*i] == n).collect();
            let part: Vec<usize> = (0..assets.len()).filter(|i| names[*i].to_lowercase().contains(&low)).collect();
            match (exact.as_slice(), part.as_slice()) {
                ([i], _) | ([], [i]) => &assets[*i],
                ([], []) => return Err(format!("no asset matches {n:?}; {}", listing())),
                _ => return Err(format!("{n:?} matches several assets; {}", listing())),
            }
        }
    };
    let fname = safe_name(&st(pick, "name"))?;
    let size: u64 = st(pick, "size").parse().unwrap_or(0);
    if size > MAX_ASSET {
        return Err(format!("{fname} is {} MB (limit {})", size / 1_000_000, MAX_ASSET / 1_000_000));
    }
    let dest = to.unwrap_or_else(|| state_dir().join("grab").join(base_name(t)));
    std::fs::create_dir_all(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let path = dest.join(&fname);
    let req = if t.provider == Provider::GitHub {
        t.req("GET", &format!("{rp}/releases/assets/{}", st(pick, "id")), "application/octet-stream", None, MAX_ASSET as usize)
    } else {
        let url = if st(pick, "direct_asset_url").is_empty() { st(pick, "url") } else { st(pick, "direct_asset_url") };
        let same = net::split_url(&url).map(|u| u.2 == t.host || u.1 == t.host).unwrap_or(false);
        if !same {
            return Err(format!("the asset link points to another host ({}); I only download from {}", net::split_url(&url).map(|u| u.1.to_string()).unwrap_or_default(), t.host));
        }
        let mut r = t.req("GET", "", "*/*", None, MAX_ASSET as usize);
        r.url = url;
        r
    };
    let (status, n) = net::download(&req, &path)?;
    if status >= 400 {
        return Err(format!("download failed: HTTP {status} from {}", t.host));
    }
    Ok(format!("saved {} ({} KB) from {} {}; not opened or run", path.display(), n / 1024, t.project, st(&rel, "tag_name")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gnu_tar_listing() {
        let raw = "drwxr-xr-x 0/0               0 2026-12-01 10:00 o-r-abc/\n-rw-r--r-- 0/0              12 2026-12-01 10:00 o-r-abc/src/a file.rs\nlrwxrwxrwx 0/0               0 2026-12-01 10:00 o-r-abc/l -> /etc\n";
        let m = parse_tar_list(raw).unwrap();
        assert_eq!(m[1], Member { kind: '-', size: 12, name: "o-r-abc/src/a file.rs".into() });
        assert_eq!(m[2].kind, 'l');
        assert!(check_members(&m).unwrap_err().contains("link or special"));
        assert_eq!(check_members(&m[..2]).unwrap(), "o-r-abc");
    }

    #[test]
    fn refuses_unsafe_members() {
        let mk = |k, n: &str| Member { kind: k, size: 1, name: n.into() };
        assert!(check_members(&[mk('-', "t/../etc/x")]).is_err());
        assert!(check_members(&[mk('-', "/etc/x")]).is_err());
        assert!(check_members(&[mk('-', "t/a\\nb")]).is_err());
        assert!(check_members(&[mk('-', "a/x"), mk('-', "b/y")]).is_err());
        assert!(check_members(&[mk('h', "a/x")]).is_err());
        assert!(check_members(&[Member { kind: '-', size: MAX_UNPACKED + 1, name: "a/x".into() }]).is_err());
        assert!(check_members(&[mk('-', "a[1]/x")]).is_err());
    }

    #[test]
    fn names_are_plain() {
        assert_eq!(safe_name("dir/evil.sh").unwrap(), "evil.sh");
        assert!(safe_name("..").is_err());
        assert_eq!(enc_path("a b/c#d"), "a%20b/c%23d");
    }
}
