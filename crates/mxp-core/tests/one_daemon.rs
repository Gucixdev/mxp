//! Two `mxp --serve` processes on one state folder: the second must leave at once and say who holds the folder.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Proc(Child);
impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port()
}

fn serve(dir: &Path, name: &str, port: u16) -> Child {
    let cfg = dir.join(name);
    std::fs::write(&cfg, format!("[rest]\nlisten = \"127.0.0.1:{port}\"\n")).unwrap();
    Command::new(env!("CARGO_BIN_EXE_mxp")).arg("--serve").arg(&cfg).env("MXP_STATE", dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap()
}

fn rest_port(dir: &Path) -> Option<u64> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("rest.json")).ok()?).ok()?;
    v["port"].as_u64()
}

#[test]
fn a_second_daemon_on_the_same_state_folder_refuses_and_names_the_first() {
    let dir = std::env::temp_dir().join(format!("mxp-onedaemon-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (p1, p2) = (free_port(), free_port());
    let _first = Proc(serve(&dir, "one.toml", p1));
    let t = Instant::now();
    while rest_port(&dir) != Some(u64::from(p1)) {
        assert!(t.elapsed() < Duration::from_secs(20), "the first daemon did not come up");
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut second = serve(&dir, "two.toml", p2);
    let t = Instant::now();
    let status = loop {
        if let Some(s) = second.try_wait().unwrap() {
            break s;
        }
        if t.elapsed() > Duration::from_secs(10) {
            let _ = second.kill();
            panic!("the second daemon is still running: two memories on one state folder");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let mut err = String::new();
    std::io::Read::read_to_string(&mut second.stderr.take().unwrap(), &mut err).unwrap();
    assert!(!status.success(), "a refused start is not a success: {status:?}");
    assert!(err.contains("already runs") && err.contains(&p1.to_string()), "the message names the daemon that holds the folder: {err:?}");
    assert!(std::net::TcpStream::connect(("127.0.0.1", p2)).is_err(), "the second daemon must not listen on {p2}");
    assert_eq!(rest_port(&dir), Some(u64::from(p1)), "rest.json still names the first");
}
