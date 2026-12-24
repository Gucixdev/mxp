//! What a repository is in the middle of (rebase, merge, cherry-pick, revert, bisect), read from the files git keeps,
//! and the conflict report every stopped operation returns: the files, their marker lines and the next steps.

use std::path::{Path, PathBuf};

use crate::git;

pub struct Progress {
    pub op: &'static str,
    pub detail: String,
}

/// A path inside the git folder of this work tree (`rebase-merge`, `MERGE_HEAD`, ...), absolute.
pub fn git_path(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let o = git::ok(dir, &["rev-parse", "--path-format=absolute", "--git-path", name])?;
    Ok(PathBuf::from(o.trim()))
}

fn read(dir: &Path, name: &str) -> Option<String> {
    std::fs::read_to_string(git_path(dir, name).ok()?).ok().map(|s| s.trim().to_string())
}

fn exists(dir: &Path, name: &str) -> bool {
    git_path(dir, name).map(|p| p.exists()).unwrap_or(false)
}

/// The operation in progress, if any. A rebase says how far it is (`2 of 5`).
pub fn in_progress(dir: &Path) -> Option<Progress> {
    if exists(dir, "rebase-merge") || exists(dir, "rebase-apply") {
        let detail = match (read(dir, "rebase-merge/msgnum"), read(dir, "rebase-merge/end")) {
            (Some(n), Some(e)) => format!("{n} of {e}"),
            _ => String::new(),
        };
        return Some(Progress { op: "rebase", detail });
    }
    for (file, op) in [("CHERRY_PICK_HEAD", "cherry-pick"), ("REVERT_HEAD", "revert"), ("MERGE_HEAD", "merge"), ("BISECT_LOG", "bisect")] {
        if exists(dir, file) {
            return Some(Progress { op, detail: String::new() });
        }
    }
    None
}

/// `Err` with the reason when something is in progress: the writes that move HEAD must not start in the middle of another.
pub fn require_idle(dir: &Path) -> Result<(), String> {
    match in_progress(dir) {
        None => Ok(()),
        Some(p) => {
            let how = match p.op {
                "bisect" => "action=bisect step=reset".to_string(),
                "merge" => "`git merge --continue` or `--abort` by hand".to_string(),
                op => format!("action={op} step=continue or step=abort"),
            };
            Err(format!("a {} is in progress{}: finish it first ({how})", p.op, if p.detail.is_empty() { String::new() } else { format!(", {}", p.detail) }))
        }
    }
}

/// The conflicted files of a stopped operation, in the form of `repo conflicts`, plus what to call next.
pub fn stopped(dir: &Path, what: &str) -> Result<String, String> {
    let c = crate::views::conflicts(dir, false)?;
    let mut o = vec![format!("STOPPED: {what}")];
    if c == "no conflicts" {
        o.push("no conflicted files; the operation waits for you (an `edit` stop, or an empty commit)".into());
    } else {
        o.push(c);
        o.push("resolve each file with action=resolve file=<path> take=ours|theirs|both (id=<hunk number> for one hunk), then call the same action with step=continue".into());
    }
    o.push("or give up with step=abort".into());
    Ok(o.join("\n"))
}
