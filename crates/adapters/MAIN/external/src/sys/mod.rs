//! Disk cleaning and system reports, ported from smart-optimizer: free space at the least expected loss.
//! Every candidate gets loss = exp(-age/tau) * (1 + size/bw); the planner picks the set that frees the target at
//! minimum total loss. Only rebuildable things (cache roots, trash, a CACHEDIR.TAG) are ever candidates; anything
//! a process uses or that cannot be removed is skipped. Nothing prints to stdout: stdout is the MCP channel.
pub mod browsers;
pub mod discover;
pub mod inuse;
pub mod mem;
pub mod plan;
pub mod reclaim;
pub mod scan;
pub mod state;
pub mod audit;
pub mod backup;
pub mod logs;
pub mod usage;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn parse_size(s: &str) -> Option<f64> {
    let s = s.trim();
    let (num, mult) = match s.chars().last()? {
        'k' | 'K' => (&s[..s.len() - 1], 1024.0),
        'm' | 'M' => (&s[..s.len() - 1], 1048576.0),
        'g' | 'G' => (&s[..s.len() - 1], 1073741824.0),
        't' | 'T' => (&s[..s.len() - 1], 1099511627776.0),
        _ => (s, 1.0),
    };
    num.parse::<f64>().ok().map(|v| v * mult)
}

pub fn human(mut b: f64) -> String {
    let u = ["B", "K", "M", "G", "T"];
    let mut i = 0;
    while b >= 1024.0 && i < u.len() - 1 {
        b /= 1024.0;
        i += 1;
    }
    format!("{:.1}{}", b, u[i])
}

/// C/Go `%.{prec}g`: `prec` significant digits, trailing zeros dropped, exponent form when it is < -4 or >= prec.
pub fn fmt_g(v: f64, prec: usize) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if !v.is_finite() {
        return format!("{v}");
    }
    let e = format!("{:.*e}", prec.saturating_sub(1), v); // d.ddde[-]x
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let neg = mant.starts_with('-');
    let mut digits: String = mant.chars().filter(|c| c.is_ascii_digit()).collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let nd = digits.len() as i32;
    let dp = exp + 1;
    let mut eprec = prec as i32;
    if eprec > nd && nd >= dp {
        eprec = nd;
    }
    let sign = if neg { "-" } else { "" };
    if exp < -4 || exp >= eprec {
        let frac = if nd > 1 { format!(".{}", &digits[1..]) } else { String::new() };
        return format!("{sign}{}{frac}e{}{:02}", &digits[..1], if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    if dp <= 0 {
        format!("{sign}0.{}{digits}", "0".repeat((-dp) as usize))
    } else if nd <= dp {
        format!("{sign}{digits}{}", "0".repeat((dp - nd) as usize))
    } else {
        format!("{sign}{}.{}", &digits[..dp as usize], &digits[dp as usize..])
    }
}

pub fn cache_root(home: &Path) -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(".cache"))
}

pub struct Clean {
    pub action: String,
    pub free: Option<String>,
    pub tau: Option<f64>,
    pub bw: Option<String>,
    pub roots: Vec<String>,
    pub confirm: bool,
    pub max: Option<String>,
    pub dir: Option<String>,
    pub min: Option<String>,
    pub below: Option<String>,
}

pub fn clean(a: &Clean) -> Result<String, String> {
    let mut out: Vec<u8> = Vec::new();
    match a.action.as_str() {
        "plan" | "apply" => plan_run(a, &mut out)?,
        "where" => {
            let mut v = Vec::new();
            if let Some(d) = &a.dir {
                v.push(d.clone());
            }
            if let Some(m) = &a.min {
                v.push("--min".into());
                v.push(m.clone());
            }
            if usage::run(&v, &mut out) != 0 {
                return Err(String::from_utf8_lossy(&out).trim().to_string());
            }
        }
        "check" => {
            let v = a.below.iter().map(|b| format!("--below={b}")).collect::<Vec<_>>();
            // exit 3 means below the threshold: an answer, not an error
            if reclaim::check(&v, &mut out) == 2 {
                return Err(String::from_utf8_lossy(&out).trim().to_string());
            }
        }
        x => return Err(format!("unknown action {x:?}: plan, apply, where or check")),
    }
    Ok(String::from_utf8_lossy(&out).trim_end().to_string())
}

fn plan_run(a: &Clean, out: &mut dyn std::io::Write) -> Result<(), String> {
    let tau = a.tau.unwrap_or(30.0);
    let bw = match a.bw.as_deref().map(parse_size) {
        None => 5e6,
        Some(Some(v)) if v > 0.0 => v,
        _ => return Err("bad bw".into()),
    };
    let home = discover::home().ok_or("no HOME")?;
    let cache = cache_root(&home);
    let target = match &a.free {
        Some(f) => parse_size(f).ok_or("bad free")?,
        None => reclaim::disk(&cache).map(|(t, av)| (0.15 * t - av).max(0.0)).unwrap_or(0.0),
    };
    if target <= 0.0 {
        let _ = writeln!(out, "enough free space; nothing to do (pass free, e.g. \"5G\", to force a target)");
        return Ok(());
    }
    let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    let mut items = reclaim::collect(&home, &cache, Path::new("/var/cache"), &mounts, discover::uid(), &a.roots, &browsers::running(), tau, bw, target / 4.0);
    inuse::mark(&mut items, &inuse::paths());
    let size: Vec<f64> = items.iter().map(|i| i.size).collect();
    let loss: Vec<f64> = items.iter().map(|i| i.loss).collect();
    let prot: Vec<bool> = items.iter().map(|i| i.protected).collect();
    let mut skipped: BTreeMap<String, f64> = BTreeMap::new();
    for it in items.iter().filter(|i| i.protected && i.reason != scan::NOT_CACHE) {
        *skipped.entry(it.reason.clone()).or_default() += it.size;
    }
    let skip_lines = |out: &mut dyn std::io::Write| {
        for (why, b) in &skipped {
            let _ = writeln!(out, "skipped {}: {}", human(*b), why);
        }
    };
    let Some(p) = plan::plan(&size, &loss, &prot, target) else {
        let _ = writeln!(out, "cannot free {} from rebuildable items", human(target));
        skip_lines(out);
        return Ok(());
    };
    let mut chosen: Vec<usize> = (0..items.len()).filter(|&i| p.chosen[i]).collect();
    chosen.sort_by(|&x, &y| items[y].size.partial_cmp(&items[x].size).unwrap());
    let mut total = 0.0;
    for &i in &chosen {
        let _ = writeln!(out, "{:>8}  loss {:<8} {}", human(items[i].size), fmt_g(items[i].loss, 3), items[i].path.display());
        total += items[i].loss;
    }
    let _ = writeln!(out, "frees {}, expected loss {}", human(p.freed), fmt_g(total, 3));
    skip_lines(out);
    if a.action != "apply" {
        let _ = writeln!(out, "dry run: nothing was touched. To delete exactly this, call again with action=apply and confirm=true");
        return Ok(());
    }
    if !a.confirm {
        return Err("apply needs confirm=true; nothing was deleted".into());
    }
    let cap = a.max.as_deref().map(|m| parse_size(m).ok_or("bad max")).transpose()?.unwrap_or(5.0 * 1073741824.0);
    if p.freed > cap {
        return Err(format!("refused: the plan frees {} which is over max {}; raise max or lower free", human(p.freed), human(cap)));
    }
    let (done, errs) = reclaim::apply_items(&items, &chosen);
    for e in errs {
        let _ = writeln!(out, "error: {e}");
    }
    let _ = writeln!(out, "deleted {} items", done.len());
    Ok(())
}

pub fn report(action: &str, days: Option<f64>) -> Result<String, String> {
    let proc_root = Path::new("/proc");
    match action {
        "mem" => {
            let mut out: Vec<u8> = Vec::new();
            mem::report(&mut out);
            Ok(String::from_utf8_lossy(&out).trim_end().to_string())
        }
        "state" => Ok(state::report(proc_root)),
        "ports" => Ok(state::ports(proc_root)),
        "audit" => {
            let home = discover::home().ok_or("no HOME")?;
            Ok(audit::report(&home, proc_root, Path::new("/proc/sys"), days.unwrap_or(7.0)))
        }
        "backup" => {
            let home = discover::home().ok_or("no HOME")?;
            let path = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
            Ok(backup::report(&backup::Roots {
                mountinfo: Path::new("/proc/self/mountinfo"),
                sysfs: Path::new("/sys/fs/btrfs"),
                path,
                units: vec!["/etc/systemd/system".into(), "/usr/lib/systemd/system".into(), home.join(".config/systemd/user")],
                now: std::time::SystemTime::now(),
            }))
        }
        "logs" => logs::logs(days),
        "crashes" => logs::crashes(days),
        x => Err(format!("unknown action {x:?}: mem, state, ports, audit, backup, logs or crashes")),
    }
}
