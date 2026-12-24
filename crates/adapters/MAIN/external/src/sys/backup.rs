//! `sys backup`: is there a way back? Looks at btrfs the way the kernel exposes it, with no root and no program run:
//! `/proc/self/mountinfo` for the mounts, `/sys/fs/btrfs/UUID` for use and the per-device error counters, folders
//! that look like snapshot stores (names and ages only), backup tools on PATH, backup and scrub timers in the
//! systemd unit folders. File contents are never read; snapshots are not opened.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::human;

pub struct Roots<'a> {
    pub mountinfo: &'a Path,
    pub sysfs: &'a Path,
    pub path: Vec<PathBuf>,
    pub units: Vec<PathBuf>,
    pub now: SystemTime,
}

#[derive(Debug, PartialEq)]
pub struct Mnt {
    pub mount: String,
    pub subvol: String,
    pub dev: String,
}

/// btrfs lines of a mountinfo file: `id parent maj:min root mount opts [tags] - fstype source superopts`.
pub fn mounts(text: &str) -> Vec<Mnt> {
    text.lines()
        .filter_map(|l| {
            let (a, b) = l.split_once(" - ")?;
            let b: Vec<&str> = b.split_whitespace().collect();
            if b.first() != Some(&"btrfs") {
                return None;
            }
            let a: Vec<&str> = a.split_whitespace().collect();
            let subvol = b.get(2)?.split(',').find_map(|o| o.strip_prefix("subvol=")).unwrap_or("/").to_string();
            Some(Mnt { mount: a.get(4)?.to_string(), subvol, dev: b.get(1)?.trim_start_matches("/dev/").to_string() })
        })
        .collect()
}

fn num(p: &Path) -> Option<u64> {
    fs::read_to_string(p).ok()?.trim().parse().ok()
}

fn age_days(t: SystemTime, now: SystemTime) -> f64 {
    now.duration_since(t).map(|d| d.as_secs_f64() / 86400.0).unwrap_or(0.0)
}

fn ago(d: f64) -> String {
    if d < 1.0 { format!("{:.0} h", d * 24.0) } else { format!("{d:.0} d") }
}

struct Fs {
    label: String,
    id: String,
    devs: Vec<String>,
    data: (u64, u64),
    meta: (u64, u64),
    errors: Vec<(String, String, u64)>,
}

fn filesystems(sysfs: &Path) -> Vec<Fs> {
    let mut v = Vec::new();
    let Ok(rd) = fs::read_dir(sysfs) else { return v };
    for e in rd.flatten() {
        let p = e.path();
        if !p.join("allocation").is_dir() {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let devs: Vec<String> = fs::read_dir(p.join("devices")).into_iter().flatten().flatten().map(|d| d.file_name().to_string_lossy().into_owned()).collect();
        let mut errors = Vec::new();
        for d in fs::read_dir(p.join("devinfo")).into_iter().flatten().flatten() {
            for l in fs::read_to_string(d.path().join("error_stats")).unwrap_or_default().lines() {
                let Some((k, n)) = l.split_once(' ') else { continue };
                match n.trim().parse::<u64>() {
                    Ok(n) if n > 0 => errors.push((d.file_name().to_string_lossy().into_owned(), k.to_string(), n)),
                    _ => {}
                }
            }
        }
        let alloc = |k: &str| (num(&p.join(format!("allocation/{k}/bytes_used"))).unwrap_or(0), num(&p.join(format!("allocation/{k}/total_bytes"))).unwrap_or(0));
        v.push(Fs {
            label: fs::read_to_string(p.join("label")).unwrap_or_default().trim().to_string(),
            id: name.chars().take(8).collect(),
            devs,
            data: alloc("data"),
            meta: alloc("metadata"),
            errors,
        });
    }
    v.sort_by(|a, b| a.id.cmp(&b.id));
    v
}

/// Folders that look like a snapshot store, with how many entries they hold and the newest and oldest entry's age.
fn stores(m: &[Mnt], now: SystemTime) -> Vec<(String, usize, f64, f64)> {
    let mut seen = std::collections::BTreeSet::new();
    let mut cand: Vec<PathBuf> = Vec::new();
    for x in m {
        if x.subvol.to_lowercase().contains("snapshot") || x.mount.to_lowercase().contains("snapshot") {
            cand.push(PathBuf::from(&x.mount));
        }
        for n in [".snapshots", "snapshots", ".timeshift-btrfs"] {
            cand.push(Path::new(&x.mount).join(n));
        }
    }
    let mut out = Vec::new();
    for c in cand {
        if !seen.insert(c.clone()) {
            continue;
        }
        let Ok(rd) = fs::read_dir(&c) else { continue };
        let ages: Vec<f64> = rd.flatten().filter_map(|e| e.metadata().ok()?.modified().ok()).map(|t| age_days(t, now)).collect();
        if ages.is_empty() {
            out.push((c.display().to_string(), 0, 0.0, 0.0));
        } else {
            let new = ages.iter().cloned().fold(f64::MAX, f64::min);
            let old = ages.iter().cloned().fold(0.0, f64::max);
            out.push((c.display().to_string(), ages.len(), new, old));
        }
    }
    out
}

const TOOLS: [&str; 8] = ["snapper", "timeshift", "btrbk", "restic", "borg", "kopia", "rsnapshot", "duplicity"];

fn tools(path: &[PathBuf]) -> Vec<&'static str> {
    use std::os::unix::fs::PermissionsExt;
    TOOLS.iter().copied().filter(|t| path.iter().any(|d| fs::metadata(d.join(t)).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))).collect()
}

fn is_backup_timer(n: &str) -> bool {
    n.ends_with(".timer") && ["snap", "backup", "btrbk", "restic", "borg", "kopia", "rsnapshot", "scrub"].iter().any(|w| n.contains(w))
}

/// (unit name, enabled): a timer counts as enabled when `timers.target.wants` next to its folder links it.
fn timers(units: &[PathBuf]) -> Vec<(String, bool)> {
    let mut v: Vec<(String, bool)> = Vec::new();
    for d in units {
        for e in fs::read_dir(d).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if is_backup_timer(&n) && !v.iter().any(|x| x.0 == n) {
                let on = fs::symlink_metadata(d.join("timers.target.wants").join(&n)).is_ok() || fs::symlink_metadata(Path::new("/etc/systemd/system/timers.target.wants").join(&n)).is_ok();
                v.push((n, on));
            }
        }
    }
    v.sort();
    v
}

pub fn report(r: &Roots) -> String {
    let m = mounts(&fs::read_to_string(r.mountinfo).unwrap_or_default());
    let fss = filesystems(r.sysfs);
    let mut out = String::new();
    let mut find: Vec<String> = Vec::new();
    if fss.is_empty() {
        out.push_str("no btrfs filesystem found\n");
    }
    for f in &fss {
        let mp: Vec<String> = m.iter().filter(|x| f.devs.contains(&x.dev.trim_start_matches("mapper/").to_string()) || f.devs.iter().any(|d| x.dev.ends_with(d.as_str()))).map(|x| format!("{} ({})", x.mount, x.subvol)).collect();
        let _ = writeln!(out, "btrfs {} {} on {}: data {} used of {} allocated, metadata {} used of {}", f.id, f.label, f.devs.join(","), human(f.data.0 as f64), human(f.data.1 as f64), human(f.meta.0 as f64), human(f.meta.1 as f64));
        if !mp.is_empty() {
            let _ = writeln!(out, "  mounts: {}", mp.join(", "));
        }
        let at = m.iter().find(|x| f.devs.iter().any(|d| x.dev.ends_with(d.as_str()))).map(|x| x.mount.clone()).unwrap_or_else(|| "<mount>".into());
        for (d, k, n) in &f.errors {
            find.push(format!("HIGH   btrfs {} ({at}) devid {d}: {k} = {n}\n       fix: sudo btrfs scrub start -B {at} to see which files are damaged, sudo btrfs device stats {at} for the counters, smartctl -a on the disk and a look at its cable; the counters count since they were last reset, so a number that does not grow is old damage", f.id));
        }
    }
    let st = stores(&m, r.now);
    for (p, n, new, old) in &st {
        if *n == 0 {
            let _ = writeln!(out, "snapshots {p}: empty");
        } else {
            let _ = writeln!(out, "snapshots {p}: {n} entries, newest {} old, oldest {} old", ago(*new), ago(*old));
        }
    }
    let newest = st.iter().filter(|s| s.1 > 0).map(|s| s.2).fold(f64::MAX, f64::min);
    let tl = tools(&r.path);
    let tm = timers(&r.units);
    let _ = writeln!(out, "tools on PATH: {}", if tl.is_empty() { "none".into() } else { tl.join(", ") });
    for (n, on) in &tm {
        let _ = writeln!(out, "timer {n}: {}", if *on { "enabled" } else { "installed, not enabled" });
    }
    let live = tm.iter().any(|t| t.1 && !t.0.contains("scrub"));
    if st.iter().all(|s| s.1 == 0) {
        find.push("MEDIUM no snapshot found\n       fix: a snapshot is one command (sudo btrfs subvolume snapshot -r / /snapshots/NAME); snapper or btrbk make them on a timer".into());
    } else if newest > 14.0 {
        find.push(format!("MEDIUM the newest snapshot is {} old\n       fix: take one before the next risky change, and put a timer on it (snapper, btrbk or a systemd timer)", ago(newest)));
    }
    if !live {
        find.push("MEDIUM no timer makes snapshots or backups\n       fix: enable one (for example snapper-timeline.timer or btrbk.timer), otherwise the newest snapshot only ever gets older".into());
    }
    if !tm.iter().any(|t| t.0.contains("scrub") && t.1) {
        find.push("LOW    no btrfs scrub timer\n       fix: a monthly scrub finds bad blocks while a good copy still exists (btrfs-scrub@-.timer from btrfs-progs, or your own timer)".into());
    }
    let own = fss.len() > 1 || m.iter().map(|x| &x.dev).collect::<std::collections::BTreeSet<_>>().len() > 1;
    if tl.iter().all(|t| *t != "restic" && *t != "borg" && *t != "kopia" && *t != "duplicity") {
        find.push(format!("INFO   no backup tool for a copy off the disk{}\n       fix: snapshots live on the same disk and go with it; send them elsewhere with btrfs send, or use restic or borg", if own { " (you have more than one btrfs disk: a copy on the other is a start)" } else { "" }));
    }
    find.sort_by_key(|f| ["HIGH", "MEDI", "LOW ", "INFO"].iter().position(|p| f.starts_with(p)).unwrap_or(9));
    let _ = writeln!(out, "{}", if find.is_empty() { "findings: none".to_string() } else { format!("{} findings:", find.len()) });
    for f in find {
        let _ = writeln!(out, "{f}");
    }
    out.push_str("Read only: mounts, kernel counters, folder names and ages; no snapshot or file was opened, nothing was run.");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ext-backup-{n}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    const MI: &str = "36 1 0:30 /@ / rw,relatime shared:1 - btrfs /dev/sda2 rw,compress=zstd:3,subvolid=256,subvol=/@\n40 36 0:30 /@snapshots /snapshots rw - btrfs /dev/sda2 rw,subvolid=265,subvol=/@snapshots\n50 36 0:5 / /dev rw - devtmpfs devtmpfs rw\n";

    #[test]
    fn mountinfo_btrfs_lines_only() {
        let m = mounts(MI);
        assert_eq!(m.len(), 2);
        assert_eq!(m[1], Mnt { mount: "/snapshots".into(), subvol: "/@snapshots".into(), dev: "sda2".into() });
    }

    #[test]
    fn fake_system_gives_findings_and_never_reads_snapshots() {
        let d = tmp("fake");
        let sys = d.join("sys/btrfs/1f010442-aaaa");
        fs::create_dir_all(sys.join("allocation/data")).unwrap();
        fs::create_dir_all(sys.join("allocation/metadata")).unwrap();
        fs::create_dir_all(sys.join("devices/sda2")).unwrap();
        fs::create_dir_all(sys.join("devinfo/1")).unwrap();
        fs::write(sys.join("label"), "root\n").unwrap();
        fs::write(sys.join("allocation/data/total_bytes"), "1000000000\n").unwrap();
        fs::write(sys.join("allocation/data/bytes_used"), "500000000\n").unwrap();
        fs::write(sys.join("devinfo/1/error_stats"), "write_errs 0\ncorruption_errs 12\n").unwrap();
        let snaps = d.join("snapshots");
        fs::create_dir_all(snaps.join("2026-09-26_153701")).unwrap();
        fs::write(snaps.join("2026-09-26_153701/secret.txt"), "do not open").unwrap();
        let mi = d.join("mountinfo");
        fs::write(&mi, format!("40 36 0:30 /@snapshots {} rw - btrfs /dev/sda2 rw,subvol=/@snapshots\n", snaps.display())).unwrap();
        let bin = d.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let units = d.join("units");
        fs::create_dir_all(&units).unwrap();
        fs::write(units.join("btrbk.timer"), "").unwrap();
        let now = SystemTime::now() + Duration::from_secs(90 * 86400);
        let s = report(&Roots { mountinfo: &mi, sysfs: &d.join("sys/btrfs"), path: vec![bin], units: vec![units], now });
        assert!(s.contains("btrfs 1f010442 root on sda2"), "{s}");
        assert!(s.contains("corruption_errs = 12"), "{s}");
        assert!(s.contains("1 entries, newest 90 d old"), "{s}");
        assert!(s.contains("timer btrbk.timer: installed, not enabled"), "{s}");
        assert!(s.contains("no timer makes snapshots") && s.contains("newest snapshot is 90 d old") && s.contains("no btrfs scrub timer"), "{s}");
        assert!(s.find("HIGH").unwrap() < s.find("MEDIUM").unwrap(), "{s}");
        assert!(!s.contains("do not open"));
    }

    #[test]
    fn code_does_not_open_snapshot_contents() {
        let src = include_str!("backup.rs");
        let code: String = src.split("#[cfg(test)]").next().unwrap().lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        for bad in ["Command", "read_to_string(e.path", "File::open"] {
            assert!(!code.contains(bad), "{bad}");
        }
    }
}
