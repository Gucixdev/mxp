//! external: the small operations around the model that are not about one program: token savers
//! (`lean`, `terse`) and session checkpoints (`checkpoint`). One server for now; it may split later.
//! Everything is local and rule based. State: `$MXP_EXTERNAL_DIR` (default `~/.local/share/mxp/external`).

mod checkpoint;
mod lean;
mod sys;

use std::path::PathBuf;

use rmcp::{ServerHandler, ServiceExt, handler::server::wrapper::Parameters, model::{CallToolResult, ContentBlock}, tool, tool_handler, tool_router, transport::stdio};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize, JsonSchema)]
struct LeanArgs {
    /// Text to shrink (tool output, a log, JSON). Give this or `path`.
    text: Option<String>,
    /// A file to shrink instead of passing its text.
    path: Option<String>,
    /// `auto` (default: JSON when it parses, else text), `json`, `text`.
    mode: Option<String>,
    /// Size of what comes back, in bytes (default 4000). Longer output keeps head and tail and the whole is saved to a file.
    max: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
struct TerseArgs {
    /// Prose to cut: filler openers and closers, padding words and phrases (English and Polish).
    text: String,
}

#[derive(Deserialize, JsonSchema)]
struct CheckpointArgs {
    /// save | list | show | restore
    action: String,
    /// Name of the checkpoint (save), or the name or full folder name (show, restore).
    name: Option<String>,
    /// For save: one line about why.
    note: Option<String>,
    /// For save: files or folders to copy (`target`, `.git`, `node_modules` are skipped, files over 20 MB too).
    paths: Option<Vec<String>>,
    /// For save: also copy the newest Claude session transcript. For restore: copy it back too.
    session: Option<bool>,
    /// For restore: the folder to copy into (required). Existing files are never overwritten.
    to: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct CleanArgs {
    /// plan (default, dry run) | apply (delete what plan shows, needs confirm=true) | where (what holds the space) | check (one line: disk free and what could be reclaimed)
    action: Option<String>,
    /// plan/apply: how much to free, e.g. "5G". Default: bring the disk of the cache to 15% free.
    free: Option<String>,
    /// Days after which a thing is probably not needed again (default 30).
    tau: Option<f64>,
    /// Bytes per second to get a deleted thing back, e.g. "5M" (default 5M; a slow rebuild raises the loss).
    bw: Option<String>,
    /// Extra folders to treat as rebuildable cache. Without a CACHEDIR.TAG they stay protected.
    roots: Option<Vec<String>>,
    /// apply only: must be true, or nothing is deleted.
    confirm: Option<bool>,
    /// apply only: refuse a plan that frees more than this (default "5G").
    max: Option<String>,
    /// where: folder to measure (default home).
    dir: Option<String>,
    /// where: list only things bigger than this (default "1G").
    min: Option<String>,
    /// check: percent free below which the answer says so (default "15%").
    below: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct SysArgs {
    /// mem | state | ports | audit | backup | logs | crashes
    action: String,
    /// audit: days back a login-script change counts as recent (default 7). logs: days back to read (default: this boot). crashes: days back (default 14).
    days: Option<f64>,
}

struct External {
    dir: PathBuf,
}

fn text(s: impl ToString) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(s.to_string())])
}
fn fail(s: impl ToString) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(s.to_string())])
}

#[tool_router]
impl External {
    #[tool(description = "Shrink output before it costs tokens: strips colour codes, folds repeated lines (also lines that differ only in digits) into one with a count, prunes null/empty fields from JSON, and if it is still over `max` keeps head and tail and saves the whole to a file. Reports bytes and rough tokens saved.")]
    async fn lean(&self, Parameters(a): Parameters<LeanArgs>) -> CallToolResult {
        let input = match (a.text, a.path) {
            (Some(t), _) => t,
            (None, Some(p)) => match std::fs::read_to_string(&p) {
                Ok(t) => t,
                Err(e) => return fail(format!("{p}: {e}")),
            },
            _ => return fail("give text or path"),
        };
        let r = lean::lean(&input, a.mode.as_deref().unwrap_or("auto"), a.max.unwrap_or(4000).max(200), &self.dir.join("lean"));
        text(format!("{}\n-- {} -> {} bytes, ~{} tokens saved", r.text, r.before, r.after, lean::tokens(r.before.saturating_sub(r.after))))
    }

    #[tool(description = "Cut the rambling out of prose: filler openers and closers (\"Sure!\", \"Let me know if...\"), padding words and phrases, in English and Polish. Rules only, content stays. Use it on text you are about to write to a file, a commit or a report.")]
    async fn terse(&self, Parameters(a): Parameters<TerseArgs>) -> CallToolResult {
        let (t, saved) = lean::terse(&a.text);
        text(format!("{t}\n-- {saved} bytes, ~{} tokens saved", lean::tokens(saved)))
    }

    #[tool(description = "Free disk space at the least expected loss (smart-optimizer). Only rebuildable things are ever candidates: cache roots, trash, folders with CACHEDIR.TAG; profile data, anything a process has open and anything that cannot be removed is skipped. plan is a dry run and the default; apply deletes exactly the plan, only with confirm=true and under `max`; where shows what holds the space; check is one line.")]
    async fn clean(&self, Parameters(a): Parameters<CleanArgs>) -> CallToolResult {
        let c = sys::Clean { action: a.action.unwrap_or_else(|| "plan".into()), free: a.free, tau: a.tau, bw: a.bw, roots: a.roots.unwrap_or_default(), confirm: a.confirm.unwrap_or(false), max: a.max, dir: a.dir, min: a.min, below: a.below };
        match tokio::task::spawn_blocking(move || sys::clean(&c)).await {
            Ok(Ok(s)) => text(s),
            Ok(Err(e)) => fail(e),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "System reports, read only; nothing is changed, run or opened beyond metadata. mem: RAM, swap, zram, VRAM and what could be switched off. state: disk, load, processes (names, states, memory, CPU time; zombies and stuck ones). ports: what listens and on which interfaces. audit: security findings, each with its fix as text (file modes of secrets, kernel settings, ports open to all, recent login-script changes). backup: btrfs health (error counters, use), snapshot stores and their age, backup tools and timers. logs: journal errors folded into counted lines, failed units. crashes: core dumps grouped by program. It never reads command lines, environments, file contents, snapshots, input, screen or clipboard; logs, crashes run only journalctl, systemctl --failed and coredumpctl list with fixed arguments.")]
    async fn sys(&self, Parameters(a): Parameters<SysArgs>) -> CallToolResult {
        match tokio::task::spawn_blocking(move || sys::report(&a.action, a.days)).await {
            Ok(Ok(s)) => text(s),
            Ok(Err(e)) => fail(e),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "Checkpoints of work and session: save (copy files or folders and optionally the newest session transcript to a named folder with a manifest), list, show, restore (copy back into a folder you name, never overwriting). A backup before a risky change.")]
    async fn checkpoint(&self, Parameters(a): Parameters<CheckpointArgs>) -> CallToolResult {
        let root = self.dir.join("checkpoints");
        let name = a.name.clone().unwrap_or_default();
        let r = match a.action.as_str() {
            "save" => checkpoint::save(&root, &name, a.note.as_deref().unwrap_or(""), &a.paths.unwrap_or_default(), a.session.unwrap_or(false)),
            "list" => Ok(checkpoint::list(&root)),
            "show" => checkpoint::show(&root, &name),
            "restore" => match a.to.as_deref() {
                Some(to) => checkpoint::restore(&root, &name, to, a.session.unwrap_or(false)),
                None => Err("restore needs `to`, the folder to copy into".into()),
            },
            x => Err(format!("unknown action {x:?}")),
        };
        match r {
            Ok(v) => text(serde_json::to_string_pretty(&v).unwrap_or_else(|_| json!(null).to_string())),
            Err(e) => fail(e),
        }
    }
}

#[tool_handler(name = "external", version = "0.0.1", instructions = "Token savers (lean, terse), checkpoints of files and session (checkpoint), disk cleaning at the least loss (clean) and read-only system reports (sys).")]
impl ServerHandler for External {}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let dir = std::env::var_os("MXP_EXTERNAL_DIR").map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))).unwrap_or_default().join("mxp/external")
    });
    std::fs::create_dir_all(&dir)?;
    External { dir }.serve(stdio()).await?.waiting().await?;
    Ok(())
}
