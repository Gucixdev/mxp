//! Time on top of the graph (the idea from Graphiti: facts have a validity window). The index describes the working
//! tree; git holds every earlier state, so nothing is stored twice. Three questions, all read from `git`:
//!
//!   history TARGET                  which commits touched it, first seen, last changed
//!   history TARGET from=A           what it looked like at commit A (signature, size) against now
//!   history from=A to=B [TARGET]    which symbols were added, removed or changed between A and B
//!
//! Older revisions are parsed in memory with the same parser the index uses; nothing is written to the shard.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use anyhow::{Result, anyhow, bail};

use crate::extract::{Lang, parse};
use crate::tools::{open, pick, rows};

fn git(root: &Path, args: &[&str]) -> Result<String> {
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| anyhow!("cannot run git: {e}. Install git or run this on a machine that has it"))?;
    if !o.status.success() {
        let err = String::from_utf8_lossy(&o.stderr);
        let first = err.lines().next().unwrap_or("").trim();
        if first.contains("not a git repository") {
            bail!("{} is not a git repository: run `git init` there, or pass a project that is one", root.display());
        }
        bail!("git {}: {first}", args.first().copied().unwrap_or(""));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// the file at a revision, or None when it did not exist there
fn show(root: &Path, rev: &str, file: &str) -> Option<Vec<u8>> {
    let o = Command::new("git").arg("-C").arg(root).args(["show", &format!("{rev}:{file}")]).output().ok()?;
    o.status.success().then_some(o.stdout)
}

/// qualified name -> (kind, first line, line count, hash of the text) for every symbol of one file revision
fn symbols(file: &str, bytes: &[u8]) -> BTreeMap<String, (String, u32, u32, String)> {
    let mut m = BTreeMap::new();
    let Some(lang) = Lang::from_path(file) else { return m };
    let p = parse(lang, bytes, file);
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().collect();
    let mut q: Vec<String> = Vec::with_capacity(p.syms.len());
    for s in &p.syms {
        let name = match s.parent {
            Some(i) => format!("{}::{}", q[i], s.name),
            None => s.name.clone(),
        };
        q.push(name.clone());
        if matches!(s.kind, "note" | "cite") {
            continue;
        }
        let (a, b) = (s.line.saturating_sub(1) as usize, (s.end as usize).min(lines.len()));
        let body = lines.get(a..b.max(a)).map(|x| x.join("\n")).unwrap_or_default();
        m.insert(name, (s.kind.to_string(), s.line, s.end.saturating_sub(s.line) + 1, blake3::hash(body.as_bytes()).to_hex()[..12].to_string()));
    }
    m
}

fn is_file_target(c: &rusqlite::Connection, t: &str) -> Result<Option<String>> {
    let r = rows(c, "SELECT path FROM files WHERE path=?1 OR path LIKE '%/'||?1 ORDER BY length(path) LIMIT 1", &[&t])?;
    Ok(r.into_iter().next().map(|x| x[0].clone()))
}

pub fn t_history(project: Option<&str>, target: Option<&str>, from: Option<&str>, to: Option<&str>) -> Result<String> {
    let sh = open(project)?;
    let root = sh.root.clone();
    git(&root, &["rev-parse", "--git-dir"])?;
    let target = target.map(str::trim).filter(|t| !t.is_empty());
    // what is the target: a file, or a symbol (name, Type::method, id)
    let (file, sym): (Option<String>, Option<(String, i64, i64)>) = match target {
        None => (None, None),
        Some(t) => {
            if let Some(f) = is_file_target(&sh.c, t)? {
                (Some(f), None)
            } else {
                let hits = pick(&sh.c, t)?;
                match hits.len() {
                    0 => bail!("no file or symbol '{t}': try find q={t}"),
                    1 => {
                        let end: i64 = sh.c.query_row("SELECT end_line FROM nodes WHERE id=?", [hits[0].0], |r| r.get(0))?;
                        (Some(hits[0].2.clone()), Some((hits[0].1.clone(), hits[0].3, end)))
                    }
                    _ => bail!("'{t}' is {} symbols, pass the id or Type::name: {}", hits.len(), hits.iter().map(|h| format!("{} {}", h.0, h.1)).collect::<Vec<_>>().join(" | ")),
                }
            }
        }
    };
    match (from, to) {
        (Some(a), Some(b)) => changed(&root, a, b, file.as_deref()),
        (Some(a), None) => {
            let Some(file) = file else { bail!("history from=<commit> needs a target (a file or symbol), or both from and to") };
            at(&root, &file, sym.as_ref(), a)
        }
        (None, Some(_)) => bail!("`to` needs `from` too: history from=<older commit> to=<newer commit>"),
        (None, None) => {
            let Some(file) = file else { bail!("history needs a target (a symbol or file), or from and to") };
            log(&root, &file, sym.as_ref())
        }
    }
}

fn log(root: &Path, file: &str, sym: Option<&(String, i64, i64)>) -> Result<String> {
    let fmt = "--format=%h%x09%as%x09%an%x09%s";
    let out = match sym {
        Some((_, a, b)) => git(root, &["log", &format!("-L{a},{b}:{file}"), "-s", fmt, "-n", "40"])?,
        None => git(root, &["log", "--follow", fmt, "-n", "40", "--", file])?,
    };
    let lines: Vec<&str> = out.lines().filter(|l| !l.is_empty()).collect();
    if lines.is_empty() {
        return Ok(format!("{file}: no commit touches it (untracked or not committed yet)\n"));
    }
    let col = |l: &str, i: usize| l.split('\t').nth(i).unwrap_or("").to_string();
    let (new, old) = (lines[0], lines[lines.len() - 1]);
    let label = sym.map(|s| s.0.as_str()).unwrap_or(file);
    let mut s = format!("{label}: {} commits{}, first seen {} ({}), last changed {} ({})\n", lines.len(), if lines.len() == 40 { " or more" } else { "" }, col(old, 1), col(old, 0), col(new, 1), col(new, 0));
    for l in lines.iter().take(12) {
        s += &format!("{}\t{}\t{}\t{}\n", col(l, 0), col(l, 1), col(l, 2), col(l, 3).chars().take(80).collect::<String>());
    }
    if lines.len() > 12 {
        s += &format!("({} older not shown)\n", lines.len() - 12);
    }
    Ok(s)
}

fn at(root: &Path, file: &str, sym: Option<&(String, i64, i64)>, rev: &str) -> Result<String> {
    git(root, &["rev-parse", "--verify", &format!("{rev}^{{commit}}")]).map_err(|_| anyhow!("'{rev}' is not a commit here: use a hash, a tag or a name like HEAD~5"))?;
    let Some(old) = show(root, rev, file) else {
        return Ok(format!("{file} did not exist at {rev}\n"));
    };
    let then = symbols(file, &old);
    let now = std::fs::read(root.join(file)).map(|b| symbols(file, &b)).unwrap_or_default();
    let mut s = String::new();
    match sym {
        Some((q, _, _)) => {
            let here = |m: &BTreeMap<String, (String, u32, u32, String)>| m.get(q).map(|x| format!("{} line {} ({} lines, body {})", x.0, x.1, x.2, x.3));
            s += &format!("{q} at {rev}: {}\n", here(&then).unwrap_or_else(|| "absent (added later, or renamed)".into()));
            s += &format!("{q} now: {}\n", here(&now).unwrap_or_else(|| "absent".into()));
            if let (Some(a), Some(b)) = (then.get(q), now.get(q)) {
                s += if a.3 == b.3 { "same body\n" } else { "body changed\n" };
            }
        }
        None => {
            s += &format!("{file} at {rev}: {} symbols, now {}\n", then.len(), now.len());
            let gone: Vec<&String> = then.keys().filter(|k| !now.contains_key(*k)).collect();
            let new: Vec<&String> = now.keys().filter(|k| !then.contains_key(*k)).collect();
            if !gone.is_empty() {
                s += &format!("removed since: {}\n", gone.iter().take(30).map(|x| x.as_str()).collect::<Vec<_>>().join(", "));
            }
            if !new.is_empty() {
                s += &format!("added since: {}\n", new.iter().take(30).map(|x| x.as_str()).collect::<Vec<_>>().join(", "));
            }
        }
    }
    Ok(s)
}

fn changed(root: &Path, a: &str, b: &str, only: Option<&str>) -> Result<String> {
    for r in [a, b] {
        git(root, &["rev-parse", "--verify", &format!("{r}^{{commit}}")]).map_err(|_| anyhow!("'{r}' is not a commit here: use a hash, a tag or a name like HEAD~5"))?;
    }
    let mut args = vec!["diff", "--name-status", "--no-renames", a, b];
    if let Some(f) = only {
        args.push("--");
        args.push(f);
    }
    let names = git(root, &args)?;
    let mut added: Vec<String> = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    let mut modified: Vec<String> = Vec::new();
    let mut files = 0;
    let mut other: Vec<String> = Vec::new();
    for l in names.lines() {
        let Some((st, f)) = l.split_once('\t') else { continue };
        files += 1;
        if Lang::from_path(f).is_none() {
            other.push(format!("{st} {f}"));
            continue;
        }
        if files > 300 {
            continue;
        }
        let (old, new) = (show(root, a, f), show(root, b, f));
        let (ms, ns) = (old.as_deref().map(|x| symbols(f, x)).unwrap_or_default(), new.as_deref().map(|x| symbols(f, x)).unwrap_or_default());
        for (k, v) in &ns {
            match ms.get(k) {
                None => added.push(format!("{f}:{}\t{} {k}", v.1, v.0)),
                Some(o) if o.3 != v.3 => modified.push(format!("{f}:{}\t{} {k}\t{} -> {} lines", v.1, v.0, o.2, v.2)),
                _ => {}
            }
        }
        for (k, v) in &ms {
            if !ns.contains_key(k) {
                removed.push(format!("{f}:{}\t{} {k}", v.1, v.0));
            }
        }
    }
    let mut s = format!("{a}..{b}: {files} files, +{} symbols, -{} symbols, ~{} changed\n", added.len(), removed.len(), modified.len());
    for (label, list) in [("added", &added), ("removed", &removed), ("changed", &modified)] {
        for l in list.iter().take(40) {
            s += &format!("{label}\t{l}\n");
        }
        if list.len() > 40 {
            s += &format!("({} more {label}, pass a file as target to narrow)\n", list.len() - 40);
        }
    }
    if !other.is_empty() {
        s += &format!("other files: {}{}\n", other.iter().take(15).cloned().collect::<Vec<_>>().join(", "), if other.len() > 15 { ", ..." } else { "" });
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{project, scratch};

    fn run(root: &Path, args: &[&str]) {
        let ok = Command::new("git").arg("-C").arg(root).args(["-c", "user.email=alice@example.com", "-c", "user.name=alice"]).args(args).status().unwrap().success();
        assert!(ok, "git {args:?}");
    }

    /// a repo with three commits: a() and b() at first, a() edited, c() added
    fn repo() -> std::path::PathBuf {
        static R: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
        R.get_or_init(build).clone()
    }

    fn build() -> std::path::PathBuf {
        let name = "hist";
        let root = scratch().join(name);
        let _ = std::fs::create_dir_all(&root);
        run(&root, &["init", "-q"]);
        std::fs::write(root.join("f.py"), "def a():\n    return 1\n\ndef b():\n    return 2\n").unwrap();
        run(&root, &["add", "."]);
        run(&root, &["commit", "-qm", "one"]);
        std::fs::write(root.join("f.py"), "def a():\n    return 11\n\ndef b():\n    return 2\n").unwrap();
        run(&root, &["commit", "-qam", "edit a"]);
        std::fs::write(root.join("f.py"), "def a():\n    return 11\n\ndef b():\n    return 2\n\ndef c():\n    pass\n").unwrap();
        run(&root, &["commit", "-qam", "add c"]);
        project(name, &[("f.py", "def a():\n    return 11\n\ndef b():\n    return 2\n\ndef c():\n    pass\n")])
    }

    #[test]
    fn history_lists_the_commits_that_touched_a_symbol() {
        let root = repo();
        let s = t_history(Some(root.to_str().unwrap()), Some("a"), None, None).unwrap();
        assert!(s.contains("2 commits"), "{s}");
        assert!(s.contains("edit a") && s.contains("one"), "{s}");
        assert!(!s.contains("add c"), "c was added after a was last touched: {s}");
    }

    #[test]
    fn history_between_two_commits_names_the_symbols_that_changed() {
        let root = repo();
        let s = t_history(Some(root.to_str().unwrap()), None, Some("HEAD~2"), Some("HEAD")).unwrap();
        assert!(s.contains("changed") && s.contains("fn a"), "{s}");
        assert!(s.contains("added") && s.contains("fn c"), "{s}");
        assert!(!s.contains("fn b"), "b did not change: {s}");
    }

    #[test]
    fn history_at_a_commit_shows_the_old_shape() {
        let root = repo();
        let s = t_history(Some(root.to_str().unwrap()), Some("c"), Some("HEAD~2"), None).unwrap();
        assert!(s.contains("absent"), "c did not exist at HEAD~2: {s}");
        let s = t_history(Some(root.to_str().unwrap()), Some("a"), Some("HEAD~2"), None).unwrap();
        assert!(s.contains("body changed"), "{s}");
    }

    #[test]
    fn every_relation_says_which_commit_it_was_seen_in() {
        let root = repo();
        let head = git(&root, &["rev-parse", "--short=12", "HEAD"]).unwrap().trim().to_string();
        let r = crate::tests::rows(&root, "SELECT DISTINCT seen_in FROM relations");
        assert_eq!(r, vec![vec![head]]);
    }

    #[test]
    fn history_outside_git_says_how_to_fix_it() {
        let root = project("nogit", &[("x.py", "def x():\n    pass\n")]);
        let e = t_history(Some(root.to_str().unwrap()), Some("x"), None, None).unwrap_err().to_string();
        assert!(e.contains("git init"), "{e}");
    }
}
