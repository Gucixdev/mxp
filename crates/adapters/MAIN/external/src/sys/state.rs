//! What the machine is doing, from /proc metadata only: process names (`comm`), states, memory and CPU time,
//! and which sockets listen. It never reads a command line, an environment, a memory map, a file's content or
//! anything typed or shown: no input devices, no screen, no clipboard, no window titles. That is the line between
//! a state report and a keylogger, and the tests below fail if a function here starts opening those files.
use crate::sys::{human, mem};
use std::collections::HashMap;
use std::fs;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::Path;

#[derive(Debug, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub comm: String,
    pub state: char,
    pub rss: f64,
    pub cpu_s: f64,
}

/// One line of /proc/PID/stat. The name sits in parentheses and may hold spaces and parentheses, so it is cut
/// at the first `(` and the last `)`.
pub fn parse_stat(line: &str, page: f64, hz: f64) -> Option<Proc> {
    let a = line.find('(')?;
    let b = line.rfind(')')?;
    let pid = line[..a].trim().parse().ok()?;
    let f: Vec<&str> = line.get(b + 1..)?.split_whitespace().collect();
    // f[0] is field 3 (state); utime and stime are fields 14 and 15, rss is field 24
    let n = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok());
    Some(Proc { pid, comm: line[a + 1..b].to_string(), state: f.first()?.chars().next()?, rss: n(21)?.max(0.0) * page, cpu_s: (n(11)? + n(12)?) / hz })
}

pub fn procs(proc_root: &Path) -> Vec<Proc> {
    let (page, hz) = unsafe { (libc::sysconf(libc::_SC_PAGESIZE) as f64, libc::sysconf(libc::_SC_CLK_TCK) as f64) };
    let mut v = Vec::new();
    let Ok(rd) = fs::read_dir(proc_root) else { return v };
    for e in rd.flatten() {
        if !e.file_name().to_string_lossy().bytes().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if let Ok(s) = fs::read_to_string(e.path().join("stat")) {
            v.extend(parse_stat(&s, page, hz.max(1.0)));
        }
    }
    v
}

pub fn report(proc_root: &Path) -> String {
    let mut out = Vec::new();
    if let Some((t, a)) = crate::sys::reclaim::disk(Path::new("/")) {
        out.extend(format!("disk /   {} free of {} ({:.0}%)\n", human(a), human(t), 100.0 * a / t.max(1.0)).into_bytes());
    }
    if let Ok(l) = fs::read_to_string(proc_root.join("loadavg")) {
        let w: Vec<&str> = l.split_whitespace().take(3).collect();
        let up = fs::read_to_string(proc_root.join("uptime")).ok().and_then(|u| u.split_whitespace().next().and_then(|x| x.parse::<f64>().ok())).unwrap_or(0.0);
        out.extend(format!("load     {}   up {:.1} days\n", w.join(" "), up / 86400.0).into_bytes());
    }
    mem::report(&mut out);
    let ps = procs(proc_root);
    let mut by: std::collections::BTreeMap<char, usize> = Default::default();
    for p in &ps {
        *by.entry(p.state).or_default() += 1;
    }
    let counts: Vec<String> = by.iter().map(|(s, n)| format!("{s}={n}")).collect();
    out.extend(format!("procs    {} ({})  R running, S sleeping, I idle kernel thread, D waiting on disk, Z zombie\n", ps.len(), counts.join(" ")).into_bytes());
    for p in ps.iter().filter(|p| p.state == 'Z' || p.state == 'D') {
        out.extend(format!("  {} {} (pid {})\n", if p.state == 'Z' { "zombie" } else { "stuck in D" }, p.comm, p.pid).into_bytes());
    }
    let mut top: Vec<&Proc> = ps.iter().collect();
    top.sort_by(|a, b| b.rss.partial_cmp(&a.rss).unwrap());
    out.extend(b"biggest in memory:\n");
    for p in top.iter().take(8) {
        out.extend(format!("  {:>8}  {:>7.0}s cpu  {} {} (pid {})\n", human(p.rss), p.cpu_s, p.state, p.comm, p.pid).into_bytes());
    }
    String::from_utf8_lossy(&out).trim_end().to_string()
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Scope {
    Loopback,
    Any,
    Other,
}

/// `0100007F:1F90` (IPv4) or a 32-hex IPv6 address with `:port`; each 32-bit group is in host byte order.
pub fn parse_addr(s: &str) -> Option<(String, u16, Scope)> {
    let (ip, port) = s.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let v6 = |ip: &str| -> Option<Ipv6Addr> {
        let mut b = [0u8; 16];
        for g in 0..4 {
            b[g * 4..g * 4 + 4].copy_from_slice(&u32::from_str_radix(ip.get(g * 8..g * 8 + 8)?, 16).ok()?.to_le_bytes());
        }
        Some(Ipv6Addr::from(b))
    };
    let addr: std::net::IpAddr = match ip.len() {
        8 => Ipv4Addr::from(u32::from_str_radix(ip, 16).ok()?.to_le_bytes()).into(),
        32 => {
            let a = v6(ip)?;
            a.to_ipv4_mapped().map(Into::into).unwrap_or(a.into())
        }
        _ => return None,
    };
    let scope = if addr.is_loopback() {
        Scope::Loopback
    } else if addr.is_unspecified() {
        Scope::Any
    } else {
        Scope::Other
    };
    Some((addr.to_string(), port, scope))
}

pub struct Listener {
    pub proto: &'static str,
    pub addr: String,
    pub port: u16,
    pub scope: Scope,
    pub inode: u64,
}

pub fn listeners(proc_root: &Path) -> Vec<Listener> {
    let mut v = Vec::new();
    // TCP LISTEN is 0A; an unconnected UDP socket is 07
    for (file, proto, want) in [("tcp", "tcp", "0A"), ("tcp6", "tcp", "0A"), ("udp", "udp", "07"), ("udp6", "udp", "07")] {
        let Ok(t) = fs::read_to_string(proc_root.join("net").join(file)) else { continue };
        for l in t.lines().skip(1) {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 10 || f[3] != want {
                continue;
            }
            if let (Some((addr, port, scope)), Ok(inode)) = (parse_addr(f[1]), f[9].parse()) {
                v.push(Listener { proto, addr, port, scope, inode });
            }
        }
    }
    v
}

/// socket inode -> process name, for the processes whose fd folder you may read (your own).
pub fn owners(proc_root: &Path) -> HashMap<u64, String> {
    let mut m = HashMap::new();
    let Ok(rd) = fs::read_dir(proc_root) else { return m };
    for e in rd.flatten() {
        let pid = e.file_name().to_string_lossy().into_owned();
        if !pid.bytes().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let Ok(fds) = fs::read_dir(e.path().join("fd")) else { continue };
        let comm = fs::read_to_string(e.path().join("comm")).unwrap_or_default().trim().to_string();
        for fd in fds.flatten() {
            if let Ok(l) = fs::read_link(fd.path()) {
                if let Some(i) = l.to_string_lossy().strip_prefix("socket:[").and_then(|s| s.strip_suffix(']')).and_then(|s| s.parse().ok()) {
                    m.insert(i, format!("{comm} (pid {pid})"));
                }
            }
        }
    }
    m
}

pub fn ports(proc_root: &Path) -> String {
    let own = owners(proc_root);
    let mut ls = listeners(proc_root);
    ls.sort_by_key(|l| (l.scope != Scope::Any, l.scope != Scope::Other, l.port));
    let mut out = String::new();
    // the same service often listens on IPv4 and IPv6, or once per worker: one line each
    let mut seen = std::collections::HashSet::new();
    ls.retain(|l| seen.insert((l.proto, l.port, l.scope == Scope::Any, own.get(&l.inode).cloned())));
    for l in &ls {
        let scope = match l.scope {
            Scope::Loopback => "this machine only",
            Scope::Any => "ALL interfaces",
            Scope::Other => "one interface",
        };
        out += &format!("{} {:<15} {:>5}  {:<17} {}\n", l.proto, l.addr, l.port, scope, own.get(&l.inode).map(String::as_str).unwrap_or("(another user or the system)"));
    }
    if out.is_empty() {
        out = "nothing listens\n".into();
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_line_with_spaces_and_parens_in_the_name() {
        let l = "4242 (Web Content (x)) S 1 4242 4242 0 -1 4194560 100 0 0 0 150 50 0 0 20 0 5 0 1000 999999 2500 18446744073709551615 0 0 0 0 0 0 0 0 0 0 0 0 17 0 0 0 0 0 0";
        let p = parse_stat(l, 4096.0, 100.0).unwrap();
        assert_eq!((p.pid, p.comm.as_str(), p.state), (4242, "Web Content (x)", 'S'));
        assert_eq!(p.rss, 2500.0 * 4096.0);
        assert_eq!(p.cpu_s, 2.0);
        assert!(parse_stat("junk", 4096.0, 100.0).is_none());
    }

    #[test]
    fn addresses_in_proc_net() {
        assert_eq!(parse_addr("0100007F:1F90"), Some(("127.0.0.1".into(), 8080, Scope::Loopback)));
        assert_eq!(parse_addr("00000000:0016"), Some(("0.0.0.0".into(), 22, Scope::Any)));
        assert_eq!(parse_addr("0A00A8C0:0050").map(|x| (x.0, x.2)), Some(("192.168.0.10".into(), Scope::Other)));
        assert_eq!(parse_addr("00000000000000000000000001000000:0050").map(|x| x.2), Some(Scope::Loopback));
        assert_eq!(parse_addr("00000000000000000000000000000000:01BB").map(|x| x.2), Some(Scope::Any));
        assert!(parse_addr("zz:1").is_none());
    }

    #[test]
    fn listeners_from_a_fake_proc() {
        let d = std::env::temp_dir().join(format!("mxp-state-{}", std::process::id()));
        fs::create_dir_all(d.join("net")).unwrap();
        let head = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
        fs::write(d.join("net/tcp"), format!("{head}   0: 00000000:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 11 1 0 100 0 0 10 0\n   1: 0100007F:1F90 0100007F:9999 01 00000000:00000000 00:00000000 00000000     0        0 12 1 0 100 0 0 10 0\n")).unwrap();
        let l = listeners(&d);
        assert_eq!(l.len(), 1, "an established connection is not a listener");
        assert_eq!((l[0].port, l[0].scope, l[0].inode), (22, Scope::Any, 11));
        assert_eq!(ports(&d), "tcp 0.0.0.0            22  ALL interfaces    (another user or the system)");
    }

    /// The report must stay on metadata: none of these files may be named in this module's non-test code.
    #[test]
    fn never_opens_what_a_keylogger_would() {
        let src = include_str!("state.rs");
        let code: String = src.split("#[cfg(test)]").next().unwrap().lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        for banned in ["cmdline", "environ", "/dev/input", "clipboard", "/maps", "/mem\"", "xdotool", "wl-paste"] {
            assert!(!code.contains(banned), "state.rs must not touch {banned}");
        }
    }
}
