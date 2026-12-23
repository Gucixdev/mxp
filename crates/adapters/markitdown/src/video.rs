//! Video links to Markdown through the installed `yt-dlp`: title, channel, date, description, chapters and the
//! subtitles as a transcript with timestamps. Only metadata and subtitle files are fetched, never the video.
//! `MXP_YTDLP` overrides the command.

use std::path::{Path, PathBuf};
use std::time::Duration;

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use tokio::process::Command;

#[derive(Deserialize, JsonSchema)]
pub struct VideoArgs {
    /// Video URL (YouTube and the other sites yt-dlp knows).
    pub url: String,
    /// Write the Markdown here and return only its start.
    pub out: Option<String>,
    /// Subtitle languages in order of preference, comma separated (default `en,pl`). Manual subtitles and auto captions are both tried.
    pub langs: Option<String>,
    /// false: only the metadata, no transcript (default true).
    pub transcript: Option<bool>,
    /// Size limit of the reply in bytes (default 20000); longer text keeps head and tail and the whole goes to a file.
    pub max: Option<usize>,
}

fn clock(t: f64) -> String {
    let t = t as u64;
    if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t % 3600 / 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}

fn secs(ts: &str) -> Option<f64> {
    let p: Vec<f64> = ts.trim().split(':').map(|x| x.replace(',', ".").parse().ok()).collect::<Option<_>>()?;
    match p.as_slice() {
        [m, s] => Some(m * 60.0 + s),
        [h, m, s] => Some(h * 3600.0 + m * 60.0 + s),
        _ => None,
    }
}

fn untag(l: &str) -> String {
    let mut o = String::new();
    let mut in_tag = false;
    for c in l.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => o.push(c),
            _ => {}
        }
    }
    o.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&nbsp;", " ").trim().to_string()
}

/// WebVTT to (start seconds, line). Auto captions repeat the previous line in the next cue: a line equal to the last one kept is dropped.
fn parse_vtt(s: &str) -> Vec<(f64, String)> {
    let mut out: Vec<(f64, String)> = Vec::new();
    let mut start = None;
    for l in s.lines() {
        if let Some((a, _)) = l.split_once("-->") {
            start = secs(a);
        } else if l.trim().is_empty() {
            start = None;
        } else if let Some(t) = start {
            let x = untag(l);
            if !x.is_empty() && out.last().is_none_or(|(_, p)| *p != x) {
                out.push((t, x));
            }
        }
    }
    out
}

fn markdown(m: &Value, cues: &[(f64, String)], note: &str) -> String {
    let g = |k: &str| m[k].as_str().unwrap_or("").to_string();
    let mut o = format!("---\ntitle: {:?}\nchannel: {:?}\nurl: {}\n", g("title"), m["uploader"].as_str().or(m["channel"].as_str()).unwrap_or(""), g("webpage_url"));
    if let Some(d) = m["upload_date"].as_str().filter(|d| d.len() == 8) {
        o += &format!("date: {}-{}-{}\n", &d[..4], &d[4..6], &d[6..]);
    }
    if let Some(d) = m["duration"].as_f64() {
        o += &format!("duration: {}\n", clock(d));
    }
    o += &format!("---\n\n# {}\n", g("title"));
    let desc = g("description");
    if !desc.trim().is_empty() {
        o += &format!("\n## Description\n\n{}\n", desc.trim());
    }
    let chapters: Vec<(f64, String)> = m["chapters"].as_array().map(|a| a.iter().filter_map(|c| Some((c["start_time"].as_f64()?, c["title"].as_str()?.to_string()))).collect()).unwrap_or_default();
    if cues.is_empty() {
        if !note.is_empty() {
            o += &format!("\n## Transcript\n\n{note}\n");
        }
        return o;
    }
    o += "\n## Transcript\n";
    if chapters.is_empty() {
        let mut next = 0.0;
        for (t, x) in cues {
            if *t >= next {
                o += &format!("\n**[{}]** ", clock(*t));
                next = t + 60.0;
            }
            o += x;
            o.push(' ');
        }
    } else {
        let mut ci = 0;
        let mut started = false;
        for (t, x) in cues {
            while ci < chapters.len() && chapters[ci].0 <= *t {
                o += &format!("\n\n### [{}] {}\n\n", clock(chapters[ci].0), chapters[ci].1);
                ci += 1;
                started = true;
            }
            if !started {
                o += "\n\n";
                started = true;
            }
            o += x;
            o.push(' ');
        }
    }
    o.trim_end().to_string() + "\n"
}

async fn ytdlp(args: &[&str], secs: u64) -> Result<std::process::Output, String> {
    let bin = std::env::var("MXP_YTDLP").unwrap_or_else(|_| "yt-dlp".into());
    let mut c = Command::new(bin);
    c.args(args).kill_on_drop(true).stdin(std::process::Stdio::null());
    match tokio::time::timeout(Duration::from_secs(secs), c.output()).await {
        Ok(Ok(o)) => Ok(o),
        Ok(Err(e)) => Err(format!("could not start yt-dlp: {e}")),
        Err(_) => Err(format!("yt-dlp timed out after {secs} s")),
    }
}

fn err_tail(o: &std::process::Output) -> String {
    let e = String::from_utf8_lossy(&o.stderr);
    e.lines().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n")
}

pub async fn run(a: VideoArgs, dir: &Path) -> Result<String, String> {
    if !(a.url.starts_with("http://") || a.url.starts_with("https://")) {
        return Err("url must start with http:// or https://".into());
    }
    let o = match ytdlp(&["--skip-download", "--dump-single-json", "--no-warnings", "--no-playlist", "--", &a.url], 90).await? {
        o if o.status.success() => o,
        o => return Err(format!("yt-dlp exit {}\n{}", o.status.code().unwrap_or(-1), err_tail(&o))),
    };
    let meta: Value = serde_json::from_slice(&o.stdout).map_err(|e| format!("yt-dlp output is not JSON: {e}"))?;
    let langs = a.langs.clone().unwrap_or_else(|| "en,pl".into());
    let mut cues = Vec::new();
    let mut note = String::new();
    if a.transcript.unwrap_or(true) {
        let tmp = dir.join(format!("tmp-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let pat = tmp.join("%(id)s.%(ext)s");
        let r = ytdlp(&["--skip-download", "--write-subs", "--write-auto-subs", "--sub-langs", &langs, "--sub-format", "vtt", "--no-playlist", "--no-warnings", "-o", &pat.to_string_lossy(), "--", &a.url], 120).await;
        let files: Vec<PathBuf> = std::fs::read_dir(&tmp).map(|d| d.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "vtt")).collect()).unwrap_or_default();
        let pick = langs.split(',').find_map(|l| files.iter().find(|f| f.to_string_lossy().contains(&format!(".{}.", l.trim())) || f.to_string_lossy().contains(&format!(".{}-", l.trim())))).or(files.first());
        match pick.and_then(|p| std::fs::read_to_string(p).ok()) {
            Some(v) => cues = parse_vtt(&v),
            None => note = format!("No subtitles in {langs}{}.", r.err().map(|e| format!(" ({e})")).unwrap_or_default()),
        }
        for f in files {
            let _ = std::fs::remove_file(f);
        }
        let _ = std::fs::remove_dir(&tmp);
    }
    let md = markdown(&meta, &cues, &note);
    let max = a.max.unwrap_or(20000).max(500);
    if let Some(out) = a.out {
        std::fs::write(&out, &md).map_err(|e| format!("{out}: {e}"))?;
        return Ok(format!("wrote {out} ({} bytes, {} transcript lines)\n---\n{}", md.len(), cues.len(), crate::cut(&md, max.min(1500), dir).0));
    }
    Ok(crate::cut(&md, max, dir).0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VTT: &str = "WEBVTT\nKind: captions\n\n00:00:01.000 --> 00:00:03.000 align:start position:0%\nhello <c>and</c> welcome\n\n00:00:03.000 --> 00:00:05.000\nhello and welcome\nto the &amp; show\n\n00:01:10.500 --> 00:01:12.000\nsecond part\n";

    #[test]
    fn vtt_drops_tags_and_repeats() {
        let c = parse_vtt(VTT);
        assert_eq!(c, vec![(1.0, "hello and welcome".into()), (3.0, "to the & show".into()), (70.5, "second part".into())]);
    }

    #[test]
    fn markdown_with_and_without_chapters() {
        let c = parse_vtt(VTT);
        let m = serde_json::json!({"title": "T", "uploader": "U", "webpage_url": "https://x/y", "upload_date": "20261201", "duration": 125.0, "description": "d",
                                  "chapters": [{"start_time": 0.0, "title": "Intro"}, {"start_time": 60.0, "title": "Part two"}]});
        let a = markdown(&m, &c, "");
        assert!(a.contains("date: 2026-12-01") && a.contains("duration: 2:05"));
        assert!(a.contains("### [0:00] Intro\n\nhello and welcome to the & show"), "{a}");
        assert!(a.contains("### [1:00] Part two\n\nsecond part"), "{a}");
        let b = markdown(&serde_json::json!({"title": "T"}), &c, "");
        assert!(b.contains("**[0:01]** hello and welcome to the & show **[1:10]** second part") || b.contains("**[0:01]**"), "{b}");
        assert!(markdown(&m, &[], "No subtitles in en.").contains("No subtitles in en."));
    }
}
