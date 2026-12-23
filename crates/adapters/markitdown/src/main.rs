//! markitdown for MXP: files, web pages and videos to Markdown. `convert` uses Microsoft's Python `markitdown`, `video` uses `yt-dlp`.
//! It runs `markitdown` when that is on PATH, else `uvx --from markitdown[EXTRAS] markitdown` (downloaded
//! once into uv's cache). `MXP_MARKITDOWN` overrides the command, `MXP_MARKITDOWN_EXTRAS` the extras.
//! Long results are cut to head and tail and the whole is saved to a file, so a 300-page PDF costs a few KB.

mod video;

use std::path::{Path, PathBuf};
use std::time::Duration;

use rmcp::{ServerHandler, ServiceExt, handler::server::wrapper::Parameters, model::{CallToolResult, ContentBlock}, tool, tool_handler, tool_router, transport::stdio};
use schemars::JsonSchema;
use serde::Deserialize;
use tokio::process::Command;

const EXTRAS: &str = "pdf,docx,pptx,xlsx,xls,outlook,youtube-transcription";

#[derive(Deserialize, JsonSchema)]
struct ConvertArgs {
    /// A file path, or an http(s) URL (web page, YouTube link). PDF, Word, PowerPoint, Excel, HTML, CSV, JSON, XML, ZIP, EPub, images (metadata), audio (metadata) and more.
    source: String,
    /// Write the Markdown to this file and return only its start. Without it the Markdown comes back in the reply.
    out: Option<String>,
    /// Size limit of the reply in bytes (default 20000): longer text keeps head and tail, the whole goes to a file.
    max: Option<usize>,
    /// File extension hint when the source has none (`pdf`, `docx`).
    ext: Option<String>,
    /// Seconds before the conversion is killed (default 120, max 900).
    timeout_s: Option<u64>,
}

struct Markitdown {
    dir: PathBuf,
}

fn text(s: impl ToString) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(s.to_string())])
}
fn fail(s: impl ToString) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(s.to_string())])
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

/// The command that runs markitdown: program and leading arguments.
fn runner() -> Result<Vec<String>, String> {
    if let Ok(c) = std::env::var("MXP_MARKITDOWN") {
        let v: Vec<String> = c.split_whitespace().map(String::from).collect();
        if !v.is_empty() {
            return Ok(v);
        }
    }
    if on_path("markitdown") {
        return Ok(vec!["markitdown".into()]);
    }
    if on_path("uvx") {
        let ex = std::env::var("MXP_MARKITDOWN_EXTRAS").unwrap_or_else(|_| EXTRAS.into());
        return Ok(vec!["uvx".into(), "--from".into(), format!("markitdown[{ex}]"), "markitdown".into()]);
    }
    Err("markitdown is not installed and uvx is missing: `uv tool install 'markitdown[all]'` or `pipx install 'markitdown[all]'`".into())
}

fn cut(full: &str, max: usize, dir: &Path) -> (String, Option<PathBuf>) {
    if full.len() <= max {
        return (full.to_string(), None);
    }
    let fix = |mut i: usize, up: bool| {
        while !full.is_char_boundary(i) {
            if up { i += 1 } else { i -= 1 }
        }
        i
    };
    let h = fix(max * 6 / 10, false);
    let t = fix(full.len() - (max - max * 6 / 10), true);
    let id = full.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let p = dir.join(format!("{id:016x}.md"));
    let saved = std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&p, full)).is_ok().then_some(p);
    let note = saved.as_ref().map(|p| format!(", all of it in {}", p.display())).unwrap_or_default();
    (format!("{}\n\n... {} bytes cut{note} ...\n\n{}", &full[..h], t - h, &full[t..]), saved)
}

#[tool_router]
impl Markitdown {
    #[tool(description = "Convert a document or web page to Markdown with Microsoft's markitdown: PDF, Word, PowerPoint, Excel, HTML, CSV/JSON/XML, EPub, ZIP, images and audio (metadata), YouTube links (transcript), http(s) URLs. Long output is cut to head and tail with the whole saved to a file; `out` writes the file and returns only its start. For videos with chapters and subtitles use the ytdlp server.")]
    async fn convert(&self, Parameters(a): Parameters<ConvertArgs>) -> CallToolResult {
        let is_url = a.source.starts_with("http://") || a.source.starts_with("https://");
        if !is_url && !Path::new(&a.source).is_file() {
            return fail(format!("{}: not a file and not an http(s) URL", a.source));
        }
        let mut cmd = match runner() {
            Ok(r) => r,
            Err(e) => return fail(e),
        };
        let prog = cmd.remove(0);
        let mut c = Command::new(prog);
        c.args(&cmd).arg(&a.source);
        if let Some(e) = a.ext.as_deref() {
            c.arg("-x").arg(e.trim_start_matches('.'));
        }
        c.kill_on_drop(true).stdin(std::process::Stdio::null());
        let limit = Duration::from_secs(a.timeout_s.unwrap_or(120).clamp(5, 900));
        let o = match tokio::time::timeout(limit, c.output()).await {
            Ok(Ok(o)) => o,
            Ok(Err(e)) => return fail(format!("could not start markitdown: {e}")),
            Err(_) => return fail(format!("markitdown timed out after {} s (the first run through uvx downloads the package)", limit.as_secs())),
        };
        if !o.status.success() {
            let err = String::from_utf8_lossy(&o.stderr);
            let tail: String = err.lines().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
            return fail(format!("markitdown exit {}\n{tail}", o.status.code().unwrap_or(-1)));
        }
        let md = String::from_utf8_lossy(&o.stdout).to_string();
        if md.trim().is_empty() {
            return fail("markitdown returned nothing (a scanned PDF or an image without text has no layer to read)");
        }
        let max = a.max.unwrap_or(20000).max(500);
        if let Some(out) = a.out {
            if let Err(e) = std::fs::write(&out, &md) {
                return fail(format!("{out}: {e}"));
            }
            let (head, _) = cut(&md, max.min(1500), &self.dir);
            return text(format!("wrote {} ({} bytes, {} lines)\n---\n{head}", out, md.len(), md.lines().count()));
        }
        let (t, _) = cut(&md, max, &self.dir);
        text(t)
    }

    #[tool(description = "A video link as one Markdown file (through yt-dlp): title, channel, date, duration, description, and the subtitles (manual or auto captions) as a transcript with timestamps, split by the video's chapters when it has them. Only metadata and subtitle files are fetched, never the video. Long results keep head and tail with the whole saved to a file; `out` writes the file and returns its start.")]
    async fn video(&self, Parameters(a): Parameters<video::VideoArgs>) -> CallToolResult {
        match video::run(a, &self.dir).await {
            Ok(s) => text(s),
            Err(e) => fail(e),
        }
    }

    #[tool(description = "Which markitdown this server runs: the command, and its version when it can be read.")]
    async fn info(&self) -> CallToolResult {
        let mut cmd = match runner() {
            Ok(r) => r,
            Err(e) => return fail(e),
        };
        let shown = cmd.join(" ");
        let prog = cmd.remove(0);
        let v = Command::new(prog).args(&cmd).arg("--version").kill_on_drop(true).output();
        match tokio::time::timeout(Duration::from_secs(60), v).await {
            Ok(Ok(o)) => text(format!("{shown}\n{}", String::from_utf8_lossy(&o.stdout).trim())),
            _ => text(format!("{shown}\n(version not read)")),
        }
    }
}

#[tool_handler(name = "markitdown", version = "0.0.1", instructions = "Convert documents, web pages and YouTube links to Markdown (convert).")]
impl ServerHandler for Markitdown {}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let dir = std::env::var_os("MXP_MARKITDOWN_DIR").map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))).unwrap_or_default().join("mxp/markitdown")
    });
    Markitdown { dir }.serve(stdio()).await?.waiting().await?;
    Ok(())
}
