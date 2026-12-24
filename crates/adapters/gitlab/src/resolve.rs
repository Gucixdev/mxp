//! `resolve file=... take=ours|theirs|both [id=N]`: settles the conflict hunks of one file. Without `id` every hunk
//! takes the same side; with `id` (the 1-based hunk number from `repo conflicts`) only that hunk, the others keep
//! their markers. The markers are only ever removed, never composed. The file is staged (`git add`) once no marker
//! is left. The original is saved under `.git/gitforge/` first. A dry run shows what the settled hunks become.

use std::path::Path;

use serde_json::json;

use crate::backup;
use crate::git;
use crate::text::{cut_chars, line, ok_rel, sanitize};

pub struct Hunk {
    pub ours: Vec<String>,
    pub theirs: Vec<String>,
    pub start: usize,
}

pub enum Seg {
    Text(Vec<String>),
    Hunk(Hunk),
}

/// Splits a file into text and conflict hunks. Lines keep their line endings.
pub fn parse(text: &str) -> Result<Vec<Seg>, String> {
    let mut segs: Vec<Seg> = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    let mut h: Option<(Hunk, u8)> = None; // 0 ours, 1 base, 2 theirs
    for (i, l) in text.split_inclusive('\n').enumerate() {
        match (&mut h, l) {
            (None, l) if l.starts_with("<<<<<<<") => {
                if !cur.is_empty() {
                    segs.push(Seg::Text(std::mem::take(&mut cur)));
                }
                h = Some((Hunk { ours: vec![], theirs: vec![], start: i + 1 }, 0));
            }
            (None, l) if l.starts_with("=======") || l.starts_with(">>>>>>>") || l.starts_with("|||||||") => {
                // a lone marker-shaped line in ordinary text (a heading underline) is text; only a hunk can be broken
                cur.push(l.to_string());
            }
            (None, l) => cur.push(l.to_string()),
            (Some((hh, st)), l) => {
                if l.starts_with("<<<<<<<") {
                    return Err(format!("line {}: a hunk starts inside the hunk of line {}; the markers are nested or broken", i + 1, hh.start));
                } else if l.starts_with("|||||||") && *st == 0 {
                    *st = 1;
                } else if l.starts_with("=======") && *st < 2 {
                    *st = 2;
                } else if l.starts_with(">>>>>>>") && *st == 2 {
                    let (done, _) = h.take().unwrap();
                    segs.push(Seg::Hunk(done));
                } else {
                    match *st {
                        0 => hh.ours.push(l.to_string()),
                        2 => hh.theirs.push(l.to_string()),
                        _ => {}
                    }
                }
            }
        }
    }
    if let Some((hh, _)) = h {
        return Err(format!("the hunk starting at line {} never ends; the markers are broken", hh.start));
    }
    if !cur.is_empty() {
        segs.push(Seg::Text(cur));
    }
    Ok(segs)
}

pub fn hunk_count(text: &str) -> usize {
    text.lines().filter(|l| l.starts_with("<<<<<<<")).count()
}

/// The text with the chosen hunks settled (`only`: 1-based hunk number, else all). Returns the text and the number
/// of hunks left.
pub fn apply(segs: &[Seg], take: &str, only: Option<usize>) -> (String, usize) {
    let mut o = String::new();
    let mut n = 0;
    let mut left = 0;
    for s in segs {
        match s {
            Seg::Text(t) => t.iter().for_each(|l| o.push_str(l)),
            Seg::Hunk(h) => {
                n += 1;
                if only.is_none_or(|k| k == n) {
                    let push = |o: &mut String, v: &[String]| {
                        v.iter().for_each(|l| o.push_str(l));
                        if let Some(l) = v.last() {
                            if !l.ends_with('\n') {
                                o.push('\n');
                            }
                        }
                    };
                    match take {
                        "ours" => push(&mut o, &h.ours),
                        "theirs" => push(&mut o, &h.theirs),
                        _ => {
                            push(&mut o, &h.ours);
                            push(&mut o, &h.theirs);
                        }
                    }
                } else {
                    left += 1;
                    o.push_str(&format!("<<<<<<< hunk {n}\n"));
                    h.ours.iter().for_each(|l| o.push_str(l));
                    o.push_str("=======\n");
                    h.theirs.iter().for_each(|l| o.push_str(l));
                    o.push_str(">>>>>>> hunk\n");
                }
            }
        }
    }
    (o, left)
}

/// Resolves keep the original markers of the hunks left: re-render them from the source lines, not recomposed.
fn apply_keep(text: &str, take: &str, only: Option<usize>) -> Result<(String, usize), String> {
    let Some(k) = only else {
        let segs = parse(text)?;
        return Ok(apply(&segs, take, None));
    };
    // line-wise: copy the lines of every other hunk verbatim, so base sections and marker labels survive
    let mut out = String::new();
    let mut n = 0;
    let mut st: Option<u8> = None; // inside the chosen hunk: 0 ours, 1 base, 2 theirs
    let mut inside_other = false;
    let mut left = 0;
    for l in text.split_inclusive('\n') {
        if st.is_none() && !inside_other && l.starts_with("<<<<<<<") {
            n += 1;
            if n == k {
                st = Some(0);
            } else {
                inside_other = true;
                left += 1;
                out.push_str(l);
            }
            continue;
        }
        if inside_other {
            out.push_str(l);
            if l.starts_with(">>>>>>>") {
                inside_other = false;
            }
            continue;
        }
        match st {
            None => out.push_str(l),
            Some(s) => {
                if l.starts_with("|||||||") && s == 0 {
                    st = Some(1);
                } else if l.starts_with("=======") && s < 2 {
                    st = Some(2);
                } else if l.starts_with(">>>>>>>") && s == 2 {
                    st = None;
                } else {
                    let keep = match (take, s) {
                        ("ours", 0) | ("theirs", 2) => true,
                        ("both", 0) | ("both", 2) => true,
                        _ => false,
                    };
                    if keep {
                        out.push_str(l);
                        if !l.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                }
            }
        }
    }
    if n < k {
        return Err(format!("`id` {k}: the file has only {n} conflict hunk{}", if n == 1 { "" } else { "s" }));
    }
    Ok((out, left))
}

pub fn run(a: &crate::Args, go: bool) -> Result<String, String> {
    let dir = git::repo_dir(a.s("path"))?;
    let file = a.s("file").ok_or("`file` is required: a conflicted file, relative to the repository (see `repo conflicts`)")?;
    ok_rel(file)?;
    let take = a.s("take").ok_or("`take` is required: ours, theirs or both")?;
    if !["ours", "theirs", "both"].contains(&take) {
        return Err(format!("`take` is ours, theirs or both, not {take:?}"));
    }
    let only = match a.s("id") {
        None => None,
        Some(s) => Some(s.parse::<usize>().ok().filter(|n| *n >= 1).ok_or("`id` is the hunk number, 1 for the first (see `repo conflicts`)")?),
    };
    let unmerged = git::ok(&dir, &["diff", "--name-only", "--diff-filter=U", "-z", "--no-ext-diff"])?;
    if !unmerged.split('\0').any(|f| f == file) {
        return Err(format!("{file} is not a conflicted file here (see `repo conflicts`)"));
    }
    let p: &Path = &dir.join(file);
    let meta = std::fs::symlink_metadata(p).map_err(|_| format!("{file} is not in the working tree: a delete conflict is settled with git by hand"))?;
    if !meta.is_file() || meta.len() > 5_000_000 {
        return Err(format!("{file} is not a regular text file under 5 MB; resolve it by hand"));
    }
    let bytes = std::fs::read(p).map_err(|e| format!("cannot read {file}: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| format!("{file} is not UTF-8 text (binary conflict): resolve it by hand"))?;
    let total = hunk_count(&text);
    if total == 0 {
        return Err(format!("{file} has no conflict markers: nothing to settle (stage it with action=stage when it is right)"));
    }
    parse(&text)?; // refuse broken markers before touching anything
    let (result, left) = apply_keep(&text, take, only)?;
    let settled = total - left;
    let mut l = vec![format!("{file}: {settled} of {total} hunk{} settled with {take}{}; {left} left", if total == 1 { "" } else { "s" }, only.map(|k| format!(" (hunk {k})")).unwrap_or_default())];
    // the result of the settled hunks, taken from the diff of old and new text
    let shown: Vec<String> = diff_lines(&text, &result).into_iter().take(14).map(|s| cut_chars(&sanitize(&s), 100)).collect();
    if !shown.is_empty() {
        l.push("the file changes like this:".into());
        l.extend(shown);
    }
    if left == 0 {
        l.push(format!("{file} is staged afterwards (git add), no marker is left"));
    } else {
        l.push(format!("{left} hunk(s) keep their markers; the file is not staged"));
    }
    if !go {
        return Ok(format!("DRY RUN, nothing was changed.\n{}\nTo do it, call again with confirm=true.", l.join("\n")));
    }
    let folder = backup::state_folder(&dir)?;
    let stem = format!("resolve-{}-{}", backup::stamp(crate::text::now()), file.replace('/', "_"));
    let mut saved = folder.join(format!("{stem}.orig"));
    for n in 2..100 {
        if !saved.exists() {
            break;
        }
        saved = folder.join(format!("{stem}-{n}.orig"));
    }
    std::fs::write(&saved, &text).map_err(|e| format!("cannot save the original to {}: {e}", saved.display()))?;
    std::fs::write(p, &result).map_err(|e| format!("cannot write {file}: {e}"))?;
    if left == 0 {
        git::ok(&dir, &["add", "--", file])?;
    }
    crate::gate::audit("resolve", &dir, false, json!({"file": file, "take": take, "hunk": only, "left": left}));
    let mut r = format!("{file}: {settled} hunk{} settled with {take}, {left} left{}\noriginal with the markers saved to {}", if settled == 1 { "" } else { "s" }, if left == 0 { "; staged" } else { "" }, line(&saved.display().to_string(), 200));
    if left == 0 {
        let rest = git::ok(&dir, &["diff", "--name-only", "--diff-filter=U", "-z", "--no-ext-diff"])?;
        let rest: Vec<&str> = rest.split('\0').filter(|s| !s.is_empty()).collect();
        if rest.is_empty() {
            r.push_str("\nno conflicted file is left: continue with step=continue (or commit)");
        } else {
            r.push_str(&format!("\n{} conflicted file(s) left: {}", rest.len(), rest.iter().take(8).cloned().collect::<Vec<_>>().join(", ")));
        }
    }
    Ok(r)
}

/// Lines that differ between the two texts, as `- old` and `+ new`, by a common prefix and suffix cut; enough to show
/// a settled hunk without a diff library.
fn diff_lines(old: &str, new: &str) -> Vec<String> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let mut pre = 0;
    while pre < a.len() && pre < b.len() && a[pre] == b[pre] {
        pre += 1;
    }
    let mut suf = 0;
    while suf < a.len() - pre && suf < b.len() - pre && a[a.len() - 1 - suf] == b[b.len() - 1 - suf] {
        suf += 1;
    }
    let mut o: Vec<String> = a[pre..a.len() - suf].iter().map(|l| format!("- {l}")).collect();
    o.extend(b[pre..b.len() - suf].iter().map(|l| format!("+ {l}")));
    o
}
