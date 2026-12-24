//! Read-only security checks: file modes of the places that hold secrets, kernel settings that matter against
//! snooping, what listens on all interfaces, and what started to run at login recently. It reads modes, mtimes and
//! /proc/sys values only, never the content of a file, and runs no fix: each finding prints the command as text.
use crate::sys::state::{listeners, owners, Scope};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, PartialEq, PartialOrd, Eq, Ord, Clone, Copy)]
pub enum Sev {
    High,
    Medium,
    Low,
    Info,
}

pub struct Finding {
    pub sev: Sev,
    pub what: String,
    pub fix: String,
}

fn f(sev: Sev, what: impl Into<String>, fix: impl Into<String>) -> Finding {
    Finding { sev, what: what.into(), fix: fix.into() }
}

/// Files and folders where group or world access to the owner's secrets is a mistake: (path under home, folder?).
const PRIVATE: &[(&str, bool)] = &[
    (".ssh", true),
    (".gnupg", true),
    (".secrets", false),
    (".netrc", false),
    (".git-credentials", false),
    (".aws/credentials", false),
    (".config/gh/hosts.yml", false),
    (".docker/config.json", false),
    (".local/state/mxp/rest.json", false),
];

fn modes(home: &Path, out: &mut Vec<Finding>) {
    for (rel, dir) in PRIVATE {
        let p = home.join(rel);
        let Ok(m) = fs::symlink_metadata(&p) else { continue };
        let mode = m.mode() & 0o777;
        if mode & 0o077 != 0 {
            out.push(f(Sev::High, format!("~/{rel} is readable by others (mode {mode:o})"), format!("chmod {} ~/{rel}", if *dir { "700" } else { "600" })));
        }
    }
    // private keys by name; the content is never opened
    if let Ok(rd) = fs::read_dir(home.join(".ssh")) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            let key = (n.starts_with("id_") && !n.ends_with(".pub")) || n.ends_with(".pem") || n.ends_with("_key");
            if let (true, Ok(m)) = (key, e.metadata()) {
                if m.mode() & 0o077 != 0 {
                    out.push(f(Sev::High, format!("private key ~/.ssh/{n} is readable by others (mode {:o})", m.mode() & 0o777), format!("chmod 600 ~/.ssh/{n}")));
                }
            }
        }
    }
    for rel in [".local/bin", ".config/autostart", ".config/systemd/user"] {
        if let Ok(rd) = fs::read_dir(home.join(rel)) {
            for e in rd.flatten() {
                if let Ok(m) = fs::symlink_metadata(e.path()) {
                    if !m.file_type().is_symlink() && m.mode() & 0o002 != 0 {
                        out.push(f(Sev::High, format!("~/{rel}/{} is writable by anyone", e.file_name().to_string_lossy()), format!("chmod o-w ~/{rel}/{}", e.file_name().to_string_lossy())));
                    }
                }
            }
        }
    }
}

/// (setting under /proc/sys, lowest good value, why, severity)
const SYSCTL: &[(&str, i64, &str, Sev)] = &[
    ("kernel/yama/ptrace_scope", 1, "0 lets any program of yours read the memory of your other programs (a password in a browser, a key in an agent)", Sev::Medium),
    ("kernel/kptr_restrict", 1, "0 shows kernel addresses to every user, which helps an attacker", Sev::Low),
    ("kernel/dmesg_restrict", 1, "0 lets any user read the kernel log", Sev::Low),
    ("kernel/unprivileged_bpf_disabled", 1, "0 lets any user load eBPF programs", Sev::Medium),
    ("kernel/randomize_va_space", 2, "below 2 weakens address randomisation", Sev::Medium),
    ("fs/protected_symlinks", 1, "0 allows symlink tricks in sticky folders such as /tmp", Sev::Low),
    ("fs/protected_hardlinks", 1, "0 allows hardlink tricks in sticky folders such as /tmp", Sev::Low),
];

fn kernel(sys_root: &Path, out: &mut Vec<Finding>) {
    for (name, min, why, sev) in SYSCTL {
        let Some(v) = fs::read_to_string(sys_root.join(name)).ok().and_then(|s| s.trim().parse::<i64>().ok()) else { continue };
        if v < *min {
            out.push(f(*sev, format!("{} is {v}: {why}", name.replace('/', ".")), format!("sudo sysctl -w {}={min}   (to keep it: a file in /etc/sysctl.d/)", name.replace('/', "."))));
        }
    }
}

fn network(proc_root: &Path, out: &mut Vec<Finding>) {
    let own = owners(proc_root);
    let mut seen = std::collections::HashSet::new();
    for l in listeners(proc_root).iter().filter(|l| l.scope == Scope::Any && seen.insert((l.proto, l.port))) {
        let who = own.get(&l.inode).map(String::as_str).unwrap_or("another user or the system");
        out.push(f(Sev::Medium, format!("{} port {} listens on all interfaces ({who})", l.proto, l.port), "bind it to 127.0.0.1 if only this machine needs it, or close it with the firewall"));
    }
}

fn recent(home: &Path, now: f64, days: f64, out: &mut Vec<Finding>) {
    let age = |m: &fs::Metadata| (now - m.mtime() as f64) / 86400.0;
    for rel in [".config/autostart", ".config/systemd/user", ".config/environment.d"] {
        if let Ok(rd) = fs::read_dir(home.join(rel)) {
            for e in rd.flatten() {
                if let Ok(m) = fs::symlink_metadata(e.path()) {
                    if age(&m) < days {
                        out.push(f(Sev::Info, format!("~/{rel}/{} changed {:.1} days ago: it runs at login", e.file_name().to_string_lossy(), age(&m).max(0.0)), "check that you made it"));
                    }
                }
            }
        }
    }
    for rc in [".bashrc", ".bash_profile", ".profile", ".zshrc", ".zprofile"] {
        if let Ok(m) = fs::symlink_metadata(home.join(rc)) {
            if age(&m) < days {
                out.push(f(Sev::Info, format!("~/{rc} changed {:.1} days ago: it runs in every shell", age(&m).max(0.0)), "look at the diff if you did not edit it"));
            }
        }
    }
}

pub fn run(home: &Path, proc_root: &Path, sys_root: &Path, days: f64) -> Vec<Finding> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0);
    let mut v = Vec::new();
    modes(home, &mut v);
    kernel(sys_root, &mut v);
    network(proc_root, &mut v);
    recent(home, now, days, &mut v);
    v.sort_by_key(|x| x.sev);
    v
}

pub fn report(home: &Path, proc_root: &Path, sys_root: &Path, days: f64) -> String {
    let v = run(home, proc_root, sys_root, days);
    let mut s = String::new();
    for x in &v {
        s += &format!("{:<6} {}\n       fix: {}\n", format!("{:?}", x.sev).to_uppercase(), x.what, x.fix);
    }
    s += &format!("{} findings. Read only: modes, kernel settings and ports were looked at, no file was opened and nothing was changed.", v.len());
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mxp-audit-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn chmod(p: &Path, m: u32) {
        fs::set_permissions(p, fs::Permissions::from_mode(m)).unwrap();
    }

    #[test]
    fn loose_secrets_and_keys_are_found_tight_ones_are_not() {
        let h = tmp("modes");
        fs::create_dir_all(h.join(".ssh")).unwrap();
        fs::write(h.join(".ssh/id_ed25519"), "x").unwrap();
        fs::write(h.join(".ssh/id_ed25519.pub"), "x").unwrap();
        fs::write(h.join(".secrets"), "x").unwrap();
        chmod(&h.join(".ssh"), 0o700);
        chmod(&h.join(".ssh/id_ed25519"), 0o644);
        chmod(&h.join(".ssh/id_ed25519.pub"), 0o644);
        chmod(&h.join(".secrets"), 0o600);
        let mut v = Vec::new();
        modes(&h, &mut v);
        let w: Vec<&str> = v.iter().map(|x| x.what.as_str()).collect();
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].contains("id_ed25519") && w[0].contains("644"));
        assert_eq!(v[0].fix, "chmod 600 ~/.ssh/id_ed25519");
        chmod(&h.join(".secrets"), 0o644);
        let mut v = Vec::new();
        modes(&h, &mut v);
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn kernel_values_below_the_floor_are_findings() {
        let s = tmp("sys");
        fs::create_dir_all(s.join("kernel/yama")).unwrap();
        fs::write(s.join("kernel/yama/ptrace_scope"), "0\n").unwrap();
        fs::write(s.join("kernel/kptr_restrict"), "2\n").unwrap();
        let mut v = Vec::new();
        kernel(&s, &mut v);
        assert_eq!(v.len(), 1);
        assert!(v[0].what.starts_with("kernel.yama.ptrace_scope is 0") && v[0].fix.starts_with("sudo sysctl -w kernel.yama.ptrace_scope=1"));
    }

    #[test]
    fn only_recent_logins_changes_are_listed() {
        let h = tmp("recent");
        fs::create_dir_all(h.join(".config/autostart")).unwrap();
        fs::write(h.join(".config/autostart/new.desktop"), "x").unwrap();
        fs::write(h.join(".bashrc"), "x").unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
        let mut v = Vec::new();
        recent(&h, now, 7.0, &mut v);
        assert_eq!(v.len(), 2);
        let mut old = Vec::new();
        recent(&h, now + 30.0 * 86400.0, 7.0, &mut old);
        assert!(old.is_empty());
    }

    #[test]
    fn world_writable_login_script_is_high() {
        let h = tmp("ww");
        fs::create_dir_all(h.join(".local/bin")).unwrap();
        fs::write(h.join(".local/bin/tool"), "x").unwrap();
        chmod(&h.join(".local/bin/tool"), 0o777);
        let mut v = Vec::new();
        modes(&h, &mut v);
        assert_eq!((v.len(), v[0].sev), (1, Sev::High));
    }

    /// One service on IPv4 and IPv6, or one socket per worker, is one finding, not four.
    #[test]
    fn the_same_port_is_reported_once() {
        let h = tmp("dupport");
        let proc = h.join("proc");
        fs::create_dir_all(proc.join("net")).unwrap();
        let head = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
        let row = |ip: &str, inode: u32| format!("   0: {ip}:14E9 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 {inode} 1 0 100 0 0 10 0\n");
        fs::write(proc.join("net/tcp"), format!("{head}{}{}", row("00000000", 11), row("00000000", 12))).unwrap();
        fs::write(proc.join("net/tcp6"), format!("{head}{}", row("00000000000000000000000000000000", 13))).unwrap();
        let s = report(&h, &proc, &h.join("nosys"), 7.0);
        assert_eq!(s.lines().filter(|l| l.contains("port 5353")).count(), 1, "{s}");
    }

    #[test]
    fn never_reads_file_contents() {
        let src = include_str!("audit.rs");
        let code = src.split("#[cfg(test)]").next().unwrap();
        assert!(!code.contains("read_to_string(p") && !code.contains("fs::read("), "audit reads modes, not content");
    }
}
