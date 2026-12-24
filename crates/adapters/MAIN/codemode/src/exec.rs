//! Run code in bubblewrap. Disk read-only, only `cwd` writable, no network unless asked,
//! the environment cleared, folders that hold secrets hidden.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

pub const MAX_OUT: usize = 16 * 1024;

pub struct Spec {
    pub lang: String,
    pub code: String,
    pub args: Value,
    pub timeout: Duration,
    pub net: bool,
    /// ts only: the hosts Deno may reach (`--allow-net=a,b`); the sandbox gets a network when this is not empty.
    pub hosts: Vec<String>,
    pub cwd: PathBuf,
    /// Folder with the bridge socket `s`; the sandbox gets it, and `tools.x.y()` / `mx x.y` reach the gateway through it.
    pub bridge: Option<PathBuf>,
    /// `declare const tools` for `check`: Deno type-checks the code against it before running it.
    pub dts: Option<String>,
}

pub struct Outcome {
    pub exit: Option<i32>,
    pub timed_out: bool,
    pub ms: u64,
    pub stdout: String,
    pub stderr: String,
    pub out_total: usize,
    pub err_total: usize,
}

/// Folders and files under $HOME that are hidden inside the sandbox. Extra ones: MXP_MASK=a:b (relative to $HOME).
const MASK: &[&str] = &[".ssh", ".gnupg", ".aws", ".config/gcloud", ".config/gh", ".docker", ".netrc", ".claude/.credentials.json", ".local/share/keyrings", ".password-store", ".config/rclone", ".local/state/mxp/rest.json", ".secrets", ".config/openapi"];

fn which(cmd: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(cmd)).find(|f| f.is_file()))
}

/// Read everything, keep the first MAX_OUT bytes, count the rest (the child never blocks on a full pipe).
async fn read_capped<R: AsyncRead + Unpin>(mut r: R) -> (Vec<u8>, usize) {
    let (mut keep, mut total, mut buf) = (Vec::new(), 0usize, [0u8; 8192]);
    loop {
        match r.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                total += n;
                if keep.len() < MAX_OUT {
                    keep.extend_from_slice(&buf[..n.min(MAX_OUT - keep.len())]);
                }
            }
        }
    }
    (keep, total)
}

fn shown(v: Vec<u8>, total: usize) -> String {
    let mut s = String::from_utf8_lossy(&v).into_owned();
    if total > v.len() {
        s.push_str(&format!("\n[cut: {} of {total} bytes shown]", v.len()));
    }
    s
}

/// Runs first, on the first line of the user's code, so that line numbers in errors stay right.
/// `tools.server.tool(args)` is one call through the bridge: the text of the result, or its structured content.
const TS_PRELUDE: &str = r#"const __mx=async(o:unknown)=>{const c=await Deno.connect({transport:"unix",path:Deno.env.get("MX_SOCK")??""});await c.write(new TextEncoder().encode(JSON.stringify(o)+"\n"));let s="";const b=new Uint8Array(65536),d=new TextDecoder();for(;;){const n=await c.read(b);if(n===null)break;s+=d.decode(b.subarray(0,n),{stream:true});if(s.includes("\n"))break}c.close();const r=JSON.parse(s);if(!r.ok)throw new Error(r.error);return r.value};(globalThis as any).tools=new Proxy({},{get:(_,s:string)=>new Proxy({},{get:(_,t:string)=>(a:unknown={})=>__mx({op:"call",tool:s+"."+t,args:a})})});(globalThis as any).__mx=__mx;(globalThis as any).args=JSON.parse(Deno.env.get("ARGS")??"null"); "#;

/// `omni` is the omniapi library (`omni.llm.ask(...)`); the files were written next to main.ts just before.
const OMNI_PRELUDE: &str = r#"(globalThis as any).omni=await import("./omniapi/mod.ts"); "#;

/// `adapters` is the adapter library (`adapters.gmail.search(...)`): a namespace of the adapters this run names; any other
/// name is an error that says so instead of `undefined is not a function`.
/// `__OFF__` becomes the JSON list of the adapters switched off in the dashboard (src/switch.rs): naming one says so.
const ADAPTERS_PRELUDE: &str = r#"(globalThis as any).adapters=new Proxy(await import("./adapters/mod.ts"),{get:(t:any,k:any)=>{if(typeof k==="string"&&__OFF__.includes(k))throw new Error("adapter "+k+" is switched off in the dashboard");if(typeof k==="string"&&!(k in t)&&k!=="then")throw new Error("no adapter "+k+" in this run: write it as adapters."+k+" (a literal name) or it does not exist; adapters.list() names them");return t[k]}}); "#;

/// `mx server.tool '{"json":"args"}'`: prints the result (text, or JSON); fails with the tool's error.
const BASH_PRELUDE: &str = r#"mx(){ local a=${2:-'{}'}; printf '{"op":"call","tool":"%s","args":%s}\n' "$1" "$a" | socat - "UNIX-CONNECT:$MX_SOCK" | jq -er 'if .ok then (.value|if type=="string" then . else tojson end) else (.error|halt_error(1)) end'; }; "#;

/// PATH inside the sandbox: the host PATH, then the toolbox folder (release binaries kept out of the
/// system: ast-grep, difft, mlr, hyperfine, uutils as `uu-NAME`). Last, so it never shadows a system tool.
/// `over` is `MXP_TOOLBOX`; a folder that does not exist changes nothing.
fn with_toolbox(path: &str, home: &str, over: Option<&str>) -> String {
    let dir = match over {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => Path::new(home).join(".local/share/mxp/toolbox/bin"),
    };
    if dir.is_dir() && !path.split(':').any(|p| Path::new(p) == dir) {
        format!("{path}:{}", dir.display())
    } else {
        path.to_string()
    }
}

fn sandbox(cwd: &Path, net: bool, bridge: Option<&Path>) -> Command {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut c = Command::new("bwrap");
    c.args(["--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp"]);
    c.args(["--unshare-pid", "--unshare-ipc", "--unshare-uts", "--die-with-parent", "--new-session", "--clearenv"]);
    if !net {
        c.arg("--unshare-net");
    }
    c.arg("--bind").arg(cwd).arg(cwd).arg("--chdir").arg(cwd);
    if let Some(b) = bridge {
        c.arg("--bind").arg(b).arg(b).arg("--setenv").arg("MX_SOCK").arg(b.join("s"));
    }
    // The masks come after the binds of cwd and the bridge: a cwd above a masked folder ($HOME, the state dir) would uncover it again.
    let extra = std::env::var("MXP_MASK").unwrap_or_default();
    for m in MASK.iter().copied().chain(extra.split(':').filter(|s| !s.is_empty())) {
        let p = Path::new(&home).join(m);
        if p.is_dir() {
            c.arg("--tmpfs").arg(&p);
        } else if p.is_file() {
            c.args(["--ro-bind", "/dev/null"]).arg(&p);
        }
    }
    // the keys typed in the dashboard (keys.rs): a folder of the state dir, which may be anywhere (MXP_STATE), so not in MASK.
    if let Some(d) = crate::keys::mask_dir() {
        c.arg("--tmpfs").arg(d);
    }
    let path = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
    let path = with_toolbox(&path, &home, std::env::var("MXP_TOOLBOX").ok().as_deref());
    c.args(["--setenv", "PATH", &path, "--setenv", "HOME", &home, "--setenv", "LANG", "C.UTF-8", "--setenv", "TERM", "dumb"]);
    c
}

pub async fn run(s: Spec) -> Outcome {
    let t0 = Instant::now();
    let cwd = std::fs::canonicalize(&s.cwd).unwrap_or(s.cwd.clone());
    let mut c = sandbox(&cwd, s.net || (s.lang == "ts" && !s.hosts.is_empty()), s.bridge.as_deref());
    let args_json = if s.args.is_null() { String::new() } else { s.args.to_string() };
    if !args_json.is_empty() {
        c.args(["--setenv", "ARGS", &args_json]);
    }
    let mut stdin_code: Option<String> = None;
    if s.lang == "ts" {
        let Some(deno) = which("deno") else { return early("deno is not installed (needed for lang=ts)") };
        let mut w = cwd.to_string_lossy().to_string();
        if let Some(b) = &s.bridge {
            w = format!("{w},{}", b.display());
        }
        c.args(["--setenv", "DENO_DIR", "/tmp/deno", "--setenv", "NO_COLOR", "1"]);
        c.arg("--").arg(deno).args(["run", "--no-prompt", "--quiet", "--no-lock", "--allow-env=ARGS,MX_SOCK"]);
        c.arg(format!("--allow-read={w},/tmp")).arg(format!("--allow-write={w},/tmp"));
        if s.net {
            c.arg("--allow-net");
        } else {
            // the bridge socket, and the hosts of an own tool; nothing else
            let mut allow = s.hosts.clone();
            if let Some(b) = &s.bridge {
                allow.push(format!("unix:{}", b.join("s").display()));
            }
            if !allow.is_empty() {
                c.arg(format!("--allow-net={}", allow.join(",")));
            }
        }
        let full = format!("{TS_PRELUDE}{}", s.code);
        match &s.bridge {
            Some(b) => {
                // a file, so that Deno can check it against tools.d.ts
                let (want_omni, want_ad, check) = (crate::omni::wants_omni(&s.code), crate::adapters::mentioned(&s.code), s.dts.is_some());
                // the declarations for `check` import the libraries, so they have to be there then too (all adapters)
                let lib = (want_omni || check) && crate::omni::write_lib(&b.join("omniapi")).is_ok();
                let ads = (want_ad || check) && crate::adapters::write_lib(&b.join("adapters"), &s.code, check).is_ok();
                let ad_prelude = ADAPTERS_PRELUDE.replace("__OFF__", &crate::switch::off_json());
                let full = format!("{TS_PRELUDE}{}{}{}", if want_omni && lib { OMNI_PRELUDE } else { "" }, if want_ad && ads { ad_prelude.as_str() } else { "" }, s.code);
                let _ = std::fs::write(b.join("main.ts"), &full);
                if let Some(d) = &s.dts {
                    let _ = std::fs::write(b.join("tools.d.ts"), d);
                    let _ = std::fs::write(b.join("deno.json"), r#"{"compilerOptions":{"types":["./tools.d.ts"]}}"#);
                    c.arg("--check").arg("--config").arg(b.join("deno.json"));
                }
                c.arg(b.join("main.ts"));
            }
            None => {
                c.arg("-");
                stdin_code = Some(full);
            }
        }
    } else {
        let code = if s.bridge.is_some() { format!("{BASH_PRELUDE}{}", s.code) } else { s.code.clone() };
        c.args(["--", "bash", "-c", &code, "bash"]);
        if let Value::Array(a) = &s.args {
            for x in a {
                c.arg(x.as_str().map(String::from).unwrap_or_else(|| x.to_string()));
            }
        }
    }
    c.stdin(if stdin_code.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut ch = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => return early(&format!("could not start bwrap: {e} (is bubblewrap installed?)")),
    };
    if let (Some(code), Some(mut si)) = (stdin_code, ch.stdin.take()) {
        let _ = si.write_all(code.as_bytes()).await;
    }
    let (so, se) = (ch.stdout.take().unwrap(), ch.stderr.take().unwrap());
    let res = tokio::time::timeout(s.timeout, async {
        let ((o, ot), (e, et)) = tokio::join!(read_capped(so), read_capped(se));
        let st = ch.wait().await;
        (st, o, ot, e, et)
    })
    .await;
    let ms = t0.elapsed().as_millis() as u64;
    match res {
        Ok((st, o, ot, e, et)) => Outcome { exit: st.ok().and_then(|s| s.code()), timed_out: false, ms, stdout: shown(o, ot), stderr: shown(e, et), out_total: ot, err_total: et },
        Err(_) => {
            let _ = ch.kill().await;
            Outcome { exit: None, timed_out: true, ms, stdout: String::new(), stderr: String::new(), out_total: 0, err_total: 0 }
        }
    }
}

fn early(msg: &str) -> Outcome {
    Outcome { exit: Some(127), timed_out: false, ms: 0, stdout: String::new(), stderr: msg.into(), out_total: 0, err_total: msg.len() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolbox_is_added_last_once_and_only_when_it_exists() {
        let here = env!("CARGO_MANIFEST_DIR");
        assert_eq!(with_toolbox("/usr/bin:/bin", "/nope", Some(here)), format!("/usr/bin:/bin:{here}"));
        let again = format!("/usr/bin:{here}");
        assert_eq!(with_toolbox(&again, "/nope", Some(here)), again);
        assert_eq!(with_toolbox("/usr/bin", "/nope", Some("/no/such/dir")), "/usr/bin");
        assert_eq!(with_toolbox("/usr/bin", "/nope", None), "/usr/bin");
    }

    /// The keys folder is empty inside the sandbox, even when cwd is the state dir above it. Skipped where bwrap cannot start.
    #[tokio::test]
    async fn the_keys_folder_is_hidden_in_the_sandbox_even_from_a_cwd_above_it() {
        let works = std::process::Command::new("bwrap").args(["--ro-bind", "/", "/", "true"]).status().is_ok_and(|s| s.success());
        if !works {
            eprintln!("skipped: bwrap cannot start here");
            return;
        }
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let state = std::env::temp_dir().join(format!("codemode-exec-keys-{}-{t}", std::process::id()));
        std::fs::create_dir_all(&state).unwrap();
        crate::switch::init(&state);
        let state = crate::switch::dir().unwrap().to_path_buf();
        crate::keys::init(&state).unwrap();
        let value = ["glpat-", "ab12", "cd34", "ef56"].concat();
        crate::keys::set_in(&state, &["SLACK_TOKEN".to_string()].into_iter().collect(), "SLACK_TOKEN", &value).unwrap();
        assert!(crate::keys::mask_dir().is_some());
        let spec = |cwd: &Path| Spec { lang: "bash".into(), code: format!("cat {k} | wc -c; ls {d} | wc -l; echo hi > {d}/new 2>/dev/null; ls {d} | wc -l", k = crate::keys::file(&state).display(), d = crate::keys::folder(&state).display()), args: Value::Null, timeout: Duration::from_secs(20), net: false, hosts: vec![], cwd: cwd.to_path_buf(), bridge: None, dts: None };
        for cwd in [state.clone(), std::env::temp_dir()] {
            let o = run(spec(&cwd)).await;
            let lines: Vec<&str> = o.stdout.lines().map(str::trim).collect();
            assert_eq!(lines, ["0", "0", "1"], "cwd {}: {}", cwd.display(), o.stdout);
            assert!(!o.stdout.contains(&value) && !o.stderr.contains(&value));
        }
        // what a run wrote into the hidden folder went to a private tmpfs, not to the host
        let on_host: Vec<String> = std::fs::read_dir(crate::keys::folder(&state)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(on_host, ["keys.env"]);
        // the host still has it
        assert_eq!(crate::keys::lookup("SLACK_TOKEN").as_deref(), Some(value.as_str()));
    }
}
