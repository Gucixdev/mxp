//! `env`: what runtime and environment a project assumes, and how its declared dependencies are really used.
//! Reads the manifests and env files from disk and the `imports` table and sources of the shard; values of env
//! files are never read into the output, only the names.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use anyhow::Result;

use crate::arch::find_manifests;
use crate::index::SKIP_DIRS;
use crate::tools::{open, rows};

const SYSTEM: &[&str] = &["PATH", "HOME", "USER", "LOGNAME", "SHELL", "PWD", "OLDPWD", "TERM", "LANG", "TMPDIR", "TMP", "TEMP", "EDITOR", "VISUAL", "TZ", "HOSTNAME", "DISPLAY", "WAYLAND_DISPLAY", "COLORTERM", "NO_COLOR", "CI", "NODE_ENV", "RUST_LOG", "RUST_BACKTRACE", "DEBUG"];
const NODE_BUILTIN: &[&str] = &["fs", "path", "os", "http", "https", "crypto", "url", "util", "stream", "events", "child_process", "buffer", "zlib", "assert", "readline", "net", "tls", "dns", "process", "module", "worker_threads", "perf_hooks", "timers", "querystring", "tty", "vm", "cluster", "dgram", "http2"];
/// Text before the variable name in the usual env reads of each language.
const READS: &[&str] = &[
    "env::var(\"", "env::var_os(\"", "env!(\"", "option_env!(\"", "process.env.", "process.env[\"", "process.env['", "import.meta.env.", "Deno.env.get(\"",
    "os.environ[\"", "os.environ['", "os.environ.get(\"", "os.environ.get('", "os.getenv(\"", "os.getenv('", "os.Getenv(\"", "getenv(\"", "ENV[\"", "ENV['",
    "ENV.fetch(\"", "ENV.fetch('", "$_ENV[\"", "$_ENV['", "System.getenv(\"", "GetEnvironmentVariable(\"",
];
/// Python distribution name (lower case) -> import name, where they differ.
const PY_ALIAS: &[(&str, &str)] = &[("pillow", "pil"), ("pyyaml", "yaml"), ("opencv_python", "cv2"), ("scikit_learn", "sklearn"), ("beautifulsoup4", "bs4"), ("python_dateutil", "dateutil"), ("pyjwt", "jwt"), ("protobuf", "google"), ("attrs", "attr"), ("python_dotenv", "dotenv"), ("pymupdf", "fitz")];

fn skip(name: &str) -> bool {
    SKIP_DIRS.contains(&name) || name.starts_with('.')
}

/// Files of interest up to four levels down: (relative path, name).
fn walk(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if depth < 4 && !skip(&name) {
                    stack.push((p, depth + 1));
                }
            } else {
                out.push((p.strip_prefix(root).unwrap_or(&p).to_string_lossy().into_owned(), name));
            }
        }
    }
    out.sort();
    out
}

fn first_line(t: &str) -> String {
    t.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("").chars().take(80).collect()
}

fn toml_value(t: &str, key: &str) -> Option<String> {
    t.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
    })
}

fn runtimes(root: &Path, files: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (rel, name) in files {
        let Ok(t) = std::fs::read_to_string(root.join(rel)) else { continue };
        if t.len() > 400_000 {
            continue;
        }
        let what = match name.as_str() {
            "rust-toolchain" | "rust-toolchain.toml" => toml_value(&t, "channel").unwrap_or_else(|| first_line(&t)),
            ".nvmrc" | ".node-version" | ".python-version" | ".ruby-version" | ".java-version" | ".sdkmanrc" => first_line(&t),
            ".tool-versions" => t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect::<Vec<_>>().join(", "),
            "go.mod" => t.lines().find_map(|l| l.strip_prefix("go ")).map(|v| format!("go {}", v.trim())).unwrap_or_default(),
            "Cargo.toml" => [("edition", "edition"), ("rust-version", "rust")].iter().filter_map(|(k, l)| toml_value(&t, k).map(|v| format!("{l} {v}"))).collect::<Vec<_>>().join(", "),
            "pyproject.toml" => toml_value(&t, "requires-python").map(|v| format!("python {v}")).unwrap_or_default(),
            "package.json" => serde_json::from_str::<serde_json::Value>(&t).ok().and_then(|v| v.get("engines").map(|e| format!("engines {e}"))).unwrap_or_default(),
            n if n == "Dockerfile" || n.starts_with("Dockerfile.") || n.ends_with(".Dockerfile") => t.lines().map(str::trim).filter(|l| l.to_ascii_uppercase().starts_with("FROM ")).map(|l| l[5..].trim().to_string()).collect::<Vec<_>>().join(", "),
            n if n.starts_with("docker-compose") || n.starts_with("compose.") => t.lines().map(str::trim).filter_map(|l| l.strip_prefix("image:")).map(|s| s.trim().trim_matches('"').to_string()).collect::<Vec<_>>().join(", "),
            _ => continue,
        };
        if !what.is_empty() {
            out.push(format!("  {rel}: {what}"));
        }
    }
    out
}

/// Variable names in `.env`-style files: `KEY=...` or `export KEY=...`. Values stay unread.
fn env_keys(t: &str) -> Vec<String> {
    t.lines().filter_map(|l| {
        let l = l.trim().trim_start_matches("export ").trim();
        let (k, _) = l.split_once('=')?;
        let k = k.trim();
        (!k.is_empty() && !l.starts_with('#') && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then(|| k.to_string())
    }).collect()
}

fn env_reads(line: &str, out: &mut Vec<String>) {
    for pre in READS {
        let mut rest = line;
        while let Some(i) = rest.find(pre) {
            rest = &rest[i + pre.len()..];
            let n: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if n.len() >= 2 && !n.starts_with(|c: char| c.is_ascii_digit()) {
                out.push(n);
            }
        }
    }
}

/// The name an import is matched against a dependency by.
fn root_name(lang: &str, target: &str) -> Option<String> {
    let t = target.trim();
    if t.starts_with("mod:") {
        return None;
    }
    match lang {
        "rust" => {
            let f = t.split("::").next()?.trim_start_matches("pub ").trim();
            (!matches!(f, "crate" | "self" | "super" | "std" | "core" | "alloc" | "") && !f.starts_with('{')).then(|| f.replace('-', "_"))
        }
        "python" => (!t.starts_with('.')).then(|| t.split('.').next().unwrap_or("").to_lowercase()).filter(|s| !s.is_empty()),
        "js" | "javascript" | "typescript" | "ts" | "tsx" | "jsx" => {
            if t.starts_with('.') || t.starts_with('/') {
                return None;
            }
            let t = t.strip_prefix("node:").unwrap_or(t);
            let mut it = t.split('/');
            let a = it.next()?;
            Some(if a.starts_with('@') { format!("{a}/{}", it.next().unwrap_or("")) } else { a.to_string() })
        }
        "go" => t.contains('.').then(|| t.to_string()),
        _ => None,
    }
}

fn dep_key(kind: &str, dep: &str) -> String {
    match kind {
        "cargo" => dep.replace('-', "_"),
        "python" | "pip" => {
            let d = dep.to_lowercase().replace(['-', '.'], "_");
            PY_ALIAS.iter().find(|(a, _)| *a == d).map(|(_, b)| b.to_string()).unwrap_or(d)
        }
        _ => dep.to_string(),
    }
}

pub fn t_env(project: Option<&str>) -> Result<String> {
    let sh = open(project)?;
    let files = walk(&sh.root);
    let mut s = format!("{}\n", sh.root.display());

    let rt = runtimes(&sh.root, &files);
    s += &format!("\nruntime and toolchain ({}):\n", rt.len());
    s += &if rt.is_empty() { "  none declared\n".to_string() } else { rt.join("\n") + "\n" };

    // env variables: declared in env files, read in the sources
    let mut declared: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (rel, name) in &files {
        if name == ".env" || name.starts_with(".env.") || name.ends_with(".env") {
            if let Ok(t) = std::fs::read_to_string(sh.root.join(rel)) {
                for k in env_keys(&t) {
                    declared.entry(k).or_default().push(rel.clone());
                }
            }
        }
    }
    let src = rows(&sh.c, "SELECT path, lang FROM files WHERE lang NOT IN ('md','markdown','json','toml','yaml','html','css')", &[])?;
    let mut used: BTreeMap<String, (BTreeSet<String>, String)> = BTreeMap::new();
    for r in &src {
        let Ok(t) = std::fs::read_to_string(sh.root.join(&r[0])) else { continue };
        if t.len() > 1_000_000 {
            continue;
        }
        for (n, line) in t.lines().enumerate() {
            let mut v = Vec::new();
            env_reads(line, &mut v);
            for name in v {
                let e = used.entry(name).or_insert_with(|| (BTreeSet::new(), format!("{}:{}", r[0], n + 1)));
                e.0.insert(r[0].clone());
            }
        }
    }
    let sys = |n: &str| SYSTEM.contains(&n) || n.starts_with("XDG_") || n.starts_with("LC_");
    let mut u: Vec<_> = used.iter().collect();
    u.sort_by(|a, b| b.1.0.len().cmp(&a.1.0.len()).then(a.0.cmp(b.0)));
    s += &format!("\nenvironment variables read by the code ({}; env files hold {} names, values never shown):\n", u.len(), declared.len());
    for (n, (f, first)) in u.iter().take(40) {
        let tag = if declared.contains_key(*n) { "declared".to_string() } else if sys(n) { "system".to_string() } else { "NOT declared in any env file".to_string() };
        s += &format!("  {n}  {} file{}, first {first}  [{tag}]\n", f.len(), if f.len() == 1 { "" } else { "s" });
    }
    if u.len() > 40 {
        s += &format!("  ... {} more\n", u.len() - 40);
    }
    let unread: Vec<&String> = declared.keys().filter(|k| !used.contains_key(*k)).collect();
    if !unread.is_empty() {
        s += &format!("declared in env files, read nowhere in the indexed code ({}): {}\n", unread.len(), unread.iter().take(30).map(|x| x.as_str()).collect::<Vec<_>>().join(", "));
    }

    // dependencies: which declared ones the code imports, and which imports no manifest declares
    let mans = find_manifests(&sh.root);
    let mut by_key: HashMap<String, Vec<String>> = HashMap::new(); // key -> manifests
    let mut local: BTreeSet<String> = BTreeSet::new();
    for m in &mans {
        for d in &m.deps {
            if m.local.contains(d) {
                local.insert(dep_key(m.kind, d));
            } else {
                by_key.entry(dep_key(m.kind, d)).or_default().push(m.path.clone());
            }
        }
        if !m.name.is_empty() {
            local.insert(dep_key(m.kind, &m.name));
        }
    }
    let imps = rows(&sh.c, "SELECT f.path, f.lang, i.target FROM imports i JOIN files f ON f.id=i.file_id", &[])?;
    let stems: BTreeSet<String> = rows(&sh.c, "SELECT path FROM files", &[])?.iter().flat_map(|r| r[0].split(['/', '.']).map(String::from).collect::<Vec<_>>()).collect();
    let go_deps: Vec<&String> = by_key.keys().filter(|k| k.contains('/') || k.contains('.')).collect();
    let mut users: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut loose: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for r in &imps {
        let Some(n) = root_name(&r[1], &r[2]) else { continue };
        let key = if r[1] == "go" { go_deps.iter().find(|d| n == ***d || n.starts_with(&format!("{d}/"))).map(|d| (**d).clone()) } else { by_key.contains_key(&n).then(|| n.clone()) };
        match key {
            Some(k) => {
                users.entry(k).or_default().insert(r[0].clone());
            }
            None => {
                let builtin = r[1].starts_with(|c| matches!(c, 'j' | 't')) && NODE_BUILTIN.contains(&n.as_str());
                // only languages where a bare import name must be declared and the stdlib cannot be mistaken for it
                if (r[1] == "rust" || r[1].starts_with(|c| matches!(c, 'j' | 't')) || r[1] == "go") && !builtin && !local.contains(&n) && !stems.contains(&n) {
                    loose.entry(n).or_default().insert(r[0].clone());
                }
            }
        }
    }
    // a Rust crate can be used by path (`tree_sitter_rust::LANGUAGE`) with no `use` line
    for r in src.iter().filter(|r| r[1] == "rust") {
        let Ok(t) = std::fs::read_to_string(sh.root.join(&r[0])) else { continue };
        for k in by_key.keys().filter(|k| !users.contains_key(*k) && !k.contains(['/', '.']) && t.contains(&format!("{k}::"))).cloned().collect::<Vec<_>>() {
            users.entry(k).or_default().insert(r[0].clone());
        }
    }
    let ext: usize = by_key.len();
    s += &format!("\ndependencies: {} external declared in {} manifests, {} imported by indexed code\n", ext, mans.len(), users.len());
    let mut top: Vec<_> = users.iter().collect();
    top.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
    s += &format!("  most used: {}\n", top.iter().take(15).map(|(k, f)| format!("{k} ({})", f.len())).collect::<Vec<_>>().join(", "));
    let idle: Vec<&String> = by_key.keys().filter(|k| !users.contains_key(*k)).collect();
    if !idle.is_empty() {
        s += &format!("  declared, imported by no indexed file ({}; may be a build tool, a macro, a plugin or used from a file type not indexed): {}\n", idle.len(), idle.iter().take(30).map(|x| x.as_str()).collect::<Vec<_>>().join(", "));
    }
    if !loose.is_empty() {
        let mut l: Vec<_> = loose.iter().collect();
        l.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
        s += &format!("  imported, declared in no manifest and not a file or package of the project ({}): {}\n", l.len(), l.iter().take(20).map(|(k, f)| format!("{k} ({})", f.len())).collect::<Vec<_>>().join(", "));
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_reads_and_roots() {
        assert_eq!(env_keys("# c\nA_B=1\nexport C=\"x y\"\nnot a key=1\n"), ["A_B", "C"]);
        let mut v = vec![];
        env_reads("let a = std::env::var(\"HOME_X\"); process.env.API_KEY; os.environ.get('PY_V', 1); env::var(\"\")", &mut v);
        v.sort();
        assert_eq!(v, ["API_KEY", "HOME_X", "PY_V"]);
        assert_eq!(root_name("rust", "serde_json::{Value, json}").as_deref(), Some("serde_json"));
        assert_eq!(root_name("rust", "std::fs"), None);
        assert_eq!(root_name("rust", "mod:store"), None);
        assert_eq!(root_name("python", "fontTools.ttLib").as_deref(), Some("fonttools"));
        assert_eq!(root_name("typescript", "@scope/pkg/deep").as_deref(), Some("@scope/pkg"));
        assert_eq!(root_name("typescript", "./x"), None);
        assert_eq!(dep_key("python", "Pillow"), "pil");
        assert_eq!(dep_key("cargo", "serde-json"), "serde_json");
        assert_eq!(toml_value("edition = \"2024\"\n", "edition").as_deref(), Some("2024"));
    }
}
