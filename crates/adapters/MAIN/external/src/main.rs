//! external: the small operations around the model that are not about one program: token savers
//! (`lean`, `terse`) and session checkpoints (`checkpoint`). One server for now; it may split later.
//! Everything is local and rule based. State: `$MXP_EXTERNAL_DIR` (default `~/.local/share/mxp/external`).

mod checkpoint;
mod lean;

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

#[tool_handler(name = "external", version = "0.0.1", instructions = "Token savers (lean, terse) and checkpoints of files and session (checkpoint).")]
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
