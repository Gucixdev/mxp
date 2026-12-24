//! Test support: a tiny HTTP server on 127.0.0.1 that plays a forge. Nothing here touches the network.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct Rq {
    pub method: String,
    /// path and query as sent
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Rq {
    pub fn header(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|(h, _)| h.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
    }
}

pub struct Rs {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

pub fn ok(body: &str) -> Rs {
    Rs { status: 200, headers: vec![("Content-Type".into(), "application/json".into())], body: body.as_bytes().to_vec() }
}

pub fn bytes(body: Vec<u8>) -> Rs {
    Rs { status: 200, headers: vec![("Content-Type".into(), "application/octet-stream".into())], body }
}

pub fn status(code: u16, body: &str) -> Rs {
    Rs { status: code, headers: vec![("Content-Type".into(), "application/json".into())], body: body.as_bytes().to_vec() }
}

pub fn redirect(to: &str) -> Rs {
    Rs { status: 302, headers: vec![("Location".into(), to.into())], body: Vec::new() }
}

pub struct Fake {
    pub url: String,
    log: Arc<Mutex<Vec<Rq>>>,
}

impl Fake {
    pub fn start(handler: impl Fn(&Rq) -> Rs + Send + Sync + 'static) -> Fake {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let (log2, h) = (log.clone(), Arc::new(handler));
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let (log, h) = (log2.clone(), h.clone());
                std::thread::spawn(move || {
                    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(10)));
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let head_end = loop {
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break p;
                        }
                        match s.read(&mut chunk) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
                    let mut lines = head.lines();
                    let first = lines.next().unwrap_or("");
                    let mut parts = first.split(' ');
                    let method = parts.next().unwrap_or("").to_string();
                    let path = parts.next().unwrap_or("").to_string();
                    let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).collect();
                    let want: usize = headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
                    let mut body = buf[head_end + 4..].to_vec();
                    while body.len() < want {
                        match s.read(&mut chunk) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => body.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let rq = Rq { method, path, headers, body };
                    log.lock().unwrap().push(rq.clone());
                    let rs = h(&rq);
                    let mut out = format!("HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n", rs.status, rs.body.len());
                    for (k, v) in &rs.headers {
                        out.push_str(&format!("{k}: {v}\r\n"));
                    }
                    out.push_str("\r\n");
                    let _ = s.write_all(out.as_bytes());
                    let _ = s.write_all(&rs.body);
                });
            }
        });
        Fake { url, log }
    }

    pub fn requests(&self) -> Vec<Rq> {
        self.log.lock().unwrap().clone()
    }

    pub fn paths(&self) -> Vec<String> {
        self.requests().into_iter().map(|r| format!("{} {}", r.method, r.path)).collect()
    }
}

/// Environment for a test that talks to fake forges: fixed fake tokens, no `gh`/`glab`, a throwaway HOME.
/// The tokens are assembled here so no source line looks like a real credential.
pub const GH_TOKEN: &str = concat!("ghp_", "FAKEFAKEFAKEFAKEFAKE0123456789abcdef");
pub const GL_TOKEN: &str = concat!("glpat-", "FAKEFAKEFAKEFAKE0123");

pub fn env(github_api: &str, gitlab_api: &str) {
    let home = std::env::temp_dir().join(format!("forge-fakehome-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var("XDG_CONFIG_HOME", &home);
        std::env::set_var("FORGE_NO_CLI", "1");
        std::env::set_var("GITHUB_TOKEN", GH_TOKEN);
        std::env::set_var("GITLAB_TOKEN", GL_TOKEN);
        std::env::set_var("FORGE_GITHUB_API", github_api);
        std::env::set_var("FORGE_GITLAB_API", gitlab_api);
        std::env::set_var("MXP_FORGE_DIR", home.join("state"));
        std::env::remove_var("GH_TOKEN");
        std::env::remove_var("FORGE_HOSTS");
    }
}
