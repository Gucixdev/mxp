//! Reading a remote repository without cloning it: a folder listing at a ref, its commit log, its contributors.
//! The same three calls exist on GitHub and GitLab; each answers in the one shape the `forge` tool uses.

use serde_json::{Value, json};

use crate::Args;
use crate::forge::{Provider, Target, day, js, listing, pick, st};
use crate::text::{cut_chars, enc, line, ok_ref, ok_rel};

fn size_text(b: u64) -> String {
    if b < 10_000 { format!("{b} B") } else if b < 10_000_000 { format!("{} KB", b / 1024) } else { format!("{} MB", b / 1_048_576) }
}

/// A repository path with `/` kept and every segment encoded (GitHub's contents API).
fn enc_path(p: &str) -> String {
    p.split('/').map(enc).collect::<Vec<_>>().join("/")
}

struct Entry {
    path: String,
    kind: &'static str,
    size: Option<u64>,
}

/// `tree`: the folder `file` (default the root) at `ref` (default the default branch). `recursive=true` lists every file below it.
pub fn tree(t: &Target, a: &Args, jm: bool, o: &mut String) -> Result<(), String> {
    let path = a.s("file").map(|p| ok_rel(p.trim_matches('/')).map(str::to_string)).transpose()?.unwrap_or_default();
    let rf = a.s("ref").map(ok_ref).transpose()?;
    let n = a.n("n").unwrap_or(100).clamp(1, 100);
    let page = a.n("page").unwrap_or(1).clamp(1, 1000);
    let recursive = a.b("recursive");
    let rp = t.repo_path();
    let mut entries: Vec<Entry> = Vec::new();
    let mut total: Option<usize> = None;
    let mut note = String::new();
    if t.provider == Provider::GitHub && !recursive {
        let mut p = format!("{rp}/contents/{}", enc_path(&path));
        if let Some(r) = rf {
            p.push_str(&format!("?ref={}", enc(r)));
        }
        let v = t.get(&p)?;
        let items: Vec<Value> = if v.is_array() { v.as_array().cloned().unwrap_or_default() } else { vec![v] };
        for i in &items {
            let kind = match st(i, "type").as_str() {
                "dir" => "dir",
                "submodule" => "submodule",
                "symlink" => "link",
                _ => "file",
            };
            entries.push(Entry { path: st(i, "path"), kind, size: js(i, "size").as_u64() });
        }
        total = Some(entries.len());
    } else if t.provider == Provider::GitHub {
        let r = match rf {
            Some(r) => r.to_string(),
            None => st(&t.get(&rp)?, "default_branch"),
        };
        let v = t.get(&format!("{rp}/git/trees/{}?recursive=1", enc(&r)))?;
        let prefix = if path.is_empty() { String::new() } else { format!("{path}/") };
        for i in js(&v, "tree").as_array().into_iter().flatten() {
            let p = st(i, "path");
            if !prefix.is_empty() && !p.starts_with(&prefix) {
                continue;
            }
            let kind = match st(i, "type").as_str() {
                "tree" => continue,
                "commit" => "submodule",
                _ => "file",
            };
            entries.push(Entry { path: p, kind, size: js(i, "size").as_u64() });
        }
        total = Some(entries.len());
        if st(&v, "truncated") == "true" {
            note = "\n[GitHub truncated this tree: list a subfolder with file=...]".into();
        }
    } else {
        let mut p = format!("{rp}/repository/tree?per_page={n}&page={page}&path={}", enc(&path));
        if let Some(r) = rf {
            p.push_str(&format!("&ref={}", enc(r)));
        }
        if recursive {
            p.push_str("&recursive=true");
        }
        let v = t.get(&p)?;
        for i in v.as_array().into_iter().flatten() {
            let kind = match st(i, "type").as_str() {
                "tree" => "dir",
                "commit" => "submodule",
                _ => "file",
            };
            entries.push(Entry { path: st(i, "path"), kind, size: None });
        }
    }
    if t.provider == Provider::GitHub {
        // GitHub answers everything at once: page it here, folders first
        entries.sort_by(|x, y| (x.kind != "dir", x.path.as_str()).cmp(&(y.kind != "dir", y.path.as_str())));
        entries = entries.into_iter().skip((page - 1) * n).take(n).collect();
    }
    let full = entries.len() >= n;
    let lines: Vec<String> = entries
        .iter()
        .map(|e| match (e.kind, e.size) {
            ("dir", _) => format!("{}/", line(&e.path, 160)),
            ("submodule", _) => format!("{} (submodule)", line(&e.path, 160)),
            (_, Some(s)) => format!("{}  {}", line(&e.path, 160), size_text(s)),
            _ => line(&e.path, 160),
        })
        .collect();
    let rows: Vec<Value> = entries.iter().map(|e| json!({"path": line(&e.path, 300), "type": e.kind, "size": e.size})).collect();
    let at = rf.map(|r| format!(" @{r}")).unwrap_or_default();
    let shown = total.map(|n| format!(" of {n}")).unwrap_or_default();
    let head = format!("{}{at} /{path}: {} entries{shown}", t.project, lines.len());
    let mut text = if lines.is_empty() { format!("{}{at} /{path}: empty or not found", t.project) } else { format!("{head}\n{}", lines.join("\n")) };
    if full {
        text.push_str(&format!("\n[page {page} is full: page={} for more]", page + 1));
    }
    text.push_str(&note);
    *o = pick(jm, text, json!({"view": "tree", "project": t.project, "ref": rf, "path": path, "page": page, "next_page": full.then_some(page + 1), "items": rows}));
    Ok(())
}

/// `log`: commits of a remote repository, newest first, one page at a time.
pub fn log(t: &Target, a: &Args, jm: bool, n: usize, page: usize, o: &mut String) -> Result<(), String> {
    let rf = a.s("ref").map(ok_ref).transpose()?;
    let path = a.s("file").map(ok_rel).transpose()?;
    let rp = t.repo_path();
    let v = if t.provider == Provider::GitHub {
        let mut p = format!("{rp}/commits?per_page={n}&page={page}");
        if let Some(r) = rf {
            p.push_str(&format!("&sha={}", enc(r)));
        }
        if let Some(f) = path {
            p.push_str(&format!("&path={}", enc(f)));
        }
        t.get(&p)?
    } else {
        let mut p = format!("{rp}/repository/commits?per_page={n}&page={page}");
        if let Some(r) = rf {
            p.push_str(&format!("&ref_name={}", enc(r)));
        }
        if let Some(f) = path {
            p.push_str(&format!("&path={}", enc(f)));
        }
        t.get(&p)?
    };
    let mut lines = Vec::new();
    let mut rows = Vec::new();
    for c in v.as_array().into_iter().flatten() {
        let (sha, who, when, msg) = if t.provider == Provider::GitHub {
            (st(c, "sha"), st(c, "commit.author.name"), day(c, "commit.author.date"), st(c, "commit.message"))
        } else {
            (st(c, "id"), st(c, "author_name"), day(c, "authored_date"), st(c, "title"))
        };
        let short: String = sha.chars().take(7).collect();
        lines.push(format!("{short} {when} {}  {}", line(&who, 30), line(&msg, 100)));
        rows.push(json!({"sha": sha, "short": short, "author": line(&who, 60), "date": when, "subject": line(&msg, 200)}));
    }
    let what = format!("{}{}{}", rf.map(|r| format!(" on {r}")).unwrap_or_default(), path.map(|f| format!(" touching {f}")).unwrap_or_default(), if page > 1 { format!(", page {page}") } else { String::new() });
    *o = listing(jm, "log", "", page, n, &lines, rows, format!("no commits{what}"), format!("{} commits{what}", lines.len()));
    Ok(())
}

/// `contributors`: who has the most commits, from the forge's own count.
pub fn contributors(t: &Target, jm: bool, n: usize, page: usize, o: &mut String) -> Result<(), String> {
    let rp = t.repo_path();
    let v = if t.provider == Provider::GitHub { t.get(&format!("{rp}/contributors?per_page={n}&page={page}"))? } else { t.get(&format!("{rp}/repository/contributors?order_by=commits&sort=desc&per_page={n}&page={page}"))? };
    let mut lines = Vec::new();
    let mut rows = Vec::new();
    for c in v.as_array().into_iter().flatten() {
        let (name, k) = if t.provider == Provider::GitHub { (st(c, "login"), js(c, "contributions").as_u64().unwrap_or(0)) } else { (st(c, "name"), js(c, "commits").as_u64().unwrap_or(0)) };
        lines.push(format!("{} {k}", cut_chars(&line(&name, 40), 40)));
        rows.push(json!({"name": line(&name, 60), "commits": k}));
    }
    *o = listing(jm, "contributors", "", page, n, &lines, rows, "no contributors".into(), format!("{} contributors by commits", lines.len()));
    Ok(())
}
