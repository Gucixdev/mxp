//! Hunks of the working tree or the index with stable ids, for `repo hunks` and `change stage` / `unstage`.
//! An id is the file plus a hash of the hunk's own lines (`src/a.rs@1f3a9c02`), not its line numbers, so staging one
//! hunk does not rename the others. The write is `git apply --cached --recount` of a patch made from that one hunk.

use std::path::Path;

use crate::git;
use crate::text::cut_chars;

pub struct Hunk {
    pub id: String,
    pub file: String,
    /// `diff --git` .. `+++` lines of the file, each ending in a newline
    pub head: String,
    /// `@@ -a,b +c,d @@ ...`
    pub at: String,
    /// the body lines, with their leading ` `, `+` or `-`
    pub body: Vec<String>,
    /// line of the new side where the hunk starts
    pub new_start: usize,
}

impl Hunk {
    pub fn added(&self) -> usize {
        self.body.iter().filter(|l| l.starts_with('+')).count()
    }

    pub fn removed(&self) -> usize {
        self.body.iter().filter(|l| l.starts_with('-')).count()
    }

    /// `-first removed +first added`, the one-line look at a hunk.
    pub fn preview(&self) -> String {
        let rem = self.body.iter().find(|l| l.starts_with('-')).map(|l| cut_chars(l, 50));
        let add = self.body.iter().find(|l| l.starts_with('+')).map(|l| cut_chars(l, 50));
        [rem, add].into_iter().flatten().collect::<Vec<_>>().join(" ")
    }

    /// A patch holding only this hunk.
    pub fn patch(&self) -> String {
        let mut p = self.head.clone();
        p.push_str(&self.at);
        p.push('\n');
        for l in &self.body {
            p.push_str(l);
            p.push('\n');
        }
        p
    }

    /// The added lines with their line number in the new file.
    pub fn added_lines(&self) -> Vec<(usize, &str)> {
        let mut n = self.new_start;
        let mut v = Vec::new();
        for l in &self.body {
            if let Some(t) = l.strip_prefix('+') {
                v.push((n, t));
                n += 1;
            } else if l.starts_with(' ') {
                n += 1;
            }
        }
        v
    }
}

/// FNV-1a, 64 bit: the same on every machine and run, unlike the std hasher.
fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn new_start(at: &str) -> usize {
    at.split(' ').find(|x| x.starts_with('+')).and_then(|x| x[1..].split(',').next()).and_then(|x| x.parse().ok()).unwrap_or(1)
}

/// Parses `git diff` output into hunks. Binary files and mode-only changes have no hunk and are skipped.
pub fn parse(raw: &str) -> Vec<Hunk> {
    let mut out: Vec<Hunk> = Vec::new();
    let mut head = String::new();
    let mut file = String::new();
    let mut cur: Option<Hunk> = None;
    let mut in_head = false;
    let finish = |cur: &mut Option<Hunk>, out: &mut Vec<Hunk>| {
        if let Some(mut h) = cur.take() {
            let key = format!("{}\n{}", h.file, h.body.join("\n"));
            let base = format!("{}@{:08x}", h.file, fnv(&key) & 0xffff_ffff);
            let dup = out.iter().filter(|o| o.id == base || o.id.starts_with(&format!("{base}~"))).count();
            h.id = if dup == 0 { base } else { format!("{base}~{}", dup + 1) };
            out.push(h);
        }
    };
    for l in raw.lines() {
        if l.starts_with("diff --git ") {
            finish(&mut cur, &mut out);
            head = format!("{l}\n");
            file.clear();
            in_head = true;
            continue;
        }
        if in_head {
            if let Some(f) = l.strip_prefix("+++ b/") {
                file = f.split('\t').next().unwrap_or(f).to_string();
            } else if let Some(f) = l.strip_prefix("--- a/") {
                if file.is_empty() {
                    file = f.split('\t').next().unwrap_or(f).to_string();
                }
            }
            if l.starts_with("@@ ") {
                in_head = false;
            } else {
                head.push_str(l);
                head.push('\n');
                continue;
            }
        }
        if l.starts_with("@@ ") {
            finish(&mut cur, &mut out);
            cur = Some(Hunk { id: String::new(), file: file.clone(), head: head.clone(), at: l.to_string(), body: Vec::new(), new_start: new_start(l) });
        } else if let Some(h) = cur.as_mut() {
            if l.starts_with(['+', '-', ' ']) || l.starts_with('\\') {
                if !l.starts_with('\\') {
                    h.body.push(l.to_string());
                }
            }
        }
    }
    finish(&mut cur, &mut out);
    out.into_iter().filter(|h| !h.file.is_empty()).collect()
}

/// The hunks not yet staged, or (`staged`) the ones in the index.
pub fn list(dir: &Path, staged: bool) -> Result<Vec<Hunk>, String> {
    let mut args = vec!["diff", "--no-color", "--no-ext-diff", "--no-textconv", "-U3", "--no-renames"];
    if staged {
        args.push("--cached");
    }
    Ok(parse(&git::ok(dir, &args)?))
}

pub fn find(dir: &Path, staged: bool, id: &str) -> Result<Hunk, String> {
    let all = list(dir, staged)?;
    let n = all.len();
    all.into_iter().find(|h| h.id == id).ok_or_else(|| {
        format!("no hunk {id:?} among the {n} {} hunks; list them with repo action=hunks{}", if staged { "staged" } else { "unstaged" }, if staged { " ref=staged" } else { "" })
    })
}

/// Applies the hunk to the index (`reverse`: takes it out of the index). The working tree is never touched.
pub fn apply_cached(dir: &Path, h: &Hunk, reverse: bool) -> Result<(), String> {
    let mut args = vec!["apply", "--cached", "--recount", "--whitespace=nowarn"];
    if reverse {
        args.push("--reverse");
    }
    args.push("-");
    let o = git::run_with(dir, &args, &h.patch())?;
    if o.ok {
        Ok(())
    } else {
        Err(format!("git apply: {}", o.err.trim().lines().take(3).collect::<Vec<_>>().join(" / ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: &str = "diff --git a/x.txt b/x.txt\nindex 1..2 100644\n--- a/x.txt\n+++ b/x.txt\n@@ -1,3 +1,3 @@\n-a\n+A\n b\n c\n@@ -9,3 +9,4 @@\n i\n+new\n j\n k\n";

    #[test]
    fn ids_depend_on_the_hunk_lines_not_on_their_position() {
        let a = parse(D);
        assert_eq!(a.len(), 2);
        assert!(a[0].id.starts_with("x.txt@") && a[0].id != a[1].id);
        let shifted = parse(&D.replace("@@ -9,3 +9,4 @@", "@@ -20,3 +21,4 @@"));
        assert_eq!(a[1].id, shifted[1].id);
        assert_eq!((a[0].added(), a[0].removed(), a[0].preview().as_str()), (1, 1, "-a +A"));
        assert_eq!(a[1].added_lines(), vec![(10, "new")]);
        assert!(a[1].patch().starts_with("diff --git a/x.txt b/x.txt\nindex 1..2 100644\n--- a/x.txt\n+++ b/x.txt\n@@ -9,3 +9,4 @@\n i\n"));
    }

    #[test]
    fn two_identical_hunks_get_distinct_ids() {
        let one = "diff --git a/y b/y\n--- a/y\n+++ b/y\n@@ -1,1 +1,1 @@\n-p\n+q\n@@ -5,1 +5,1 @@\n-p\n+q\n";
        let h = parse(one);
        assert_eq!(h.len(), 2);
        assert!(h[1].id.ends_with("~2"), "{}", h[1].id);
    }
}
