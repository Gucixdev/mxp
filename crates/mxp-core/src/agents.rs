//! The agent registry: every caller that wants a name in the audit gets a UUID. The daemon keeps the list in memory and
//! in `agents.json` of the state dir (mode 0600, written whole and moved into place). The UUID is a label the caller
//! states, not proof: whoever knows it can send it. What it buys is a name in the audit, the activity view and the
//! dashboard, and a gate (`[gate] agents = "require"`) that turns away a caller that has not registered.
//! Time is passed in by the caller (seconds), so expiry is testable without waiting.

use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::activity::Who;

/// An ended agent stays listed (marked) for an hour, so a late call is told "ended" and not "unknown".
pub const ENDED_KEEP_S: i64 = 3600;
/// An agent that neither called nor registered for a day is dropped.
pub const STALE_S: i64 = 86400;
/// Entries kept at most; past it the one unseen longest goes.
pub const CAP: usize = 1000;
/// Counters are written to disk at most once a minute; register, end and expiry write at once.
const SAVE_EVERY_S: i64 = 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Agent {
    pub uuid: String,
    /// The session (gateway) that registered it, as that gateway reported itself.
    pub session: String,
    /// The program: claude, codex, qwen, kimi, any name up to 40 characters.
    pub client: String,
    pub task: String,
    pub born: i64,
    pub last: i64,
    pub calls: u64,
    pub ended: Option<i64>,
}

/// What a call said about its agent, as the gate saw it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Live,
    Ended,
    /// An id was sent but nothing is registered under it (or it is not shaped like a UUID).
    Unknown,
    /// No id was sent.
    Missing,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Live => "live",
            State::Ended => "ended",
            State::Unknown => "unknown",
            State::Missing => "missing",
        }
    }
}

struct Inner {
    list: Vec<Agent>,
    saved_at: i64,
}

pub struct Registry {
    path: PathBuf,
    cap: usize,
    inner: Mutex<Inner>,
}

/// A random version 4 UUID from the kernel; None when `/dev/urandom` cannot be read (nothing weaker is used).
pub fn uuid_v4() -> Option<String> {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).ok()?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Some(format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32]))
}

/// Lower-case 8-4-4-4-12 hex with version 4 and the RFC variant: exactly what `uuid_v4` makes.
pub fn valid_uuid(s: &str) -> bool {
    let p: Vec<&str> = s.split('-').collect();
    p.len() == 5
        && p.iter().map(|x| x.len()).eq([8, 4, 4, 4, 12])
        && s.chars().all(|c| c == '-' || c.is_ascii_digit() || ('a'..='f').contains(&c))
        && p[2].starts_with('4')
        && matches!(p[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b')
}

impl Registry {
    pub fn open(dir: &Path) -> Self {
        Self::with_cap(dir, CAP)
    }

    pub fn with_cap(dir: &Path, cap: usize) -> Self {
        let path = dir.join("agents.json");
        let list = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Self { path, cap, inner: Mutex::new(Inner { list, saved_at: 0 }) }
    }

    /// Whole file to a private temp name, then moved over the old one. A failed write is dropped: the registry in memory
    /// stays right, and the next change writes again.
    fn save(&self, g: &mut Inner, now: i64) {
        g.saved_at = now;
        let Ok(text) = serde_json::to_string(&g.list) else { return };
        if let Some(d) = self.path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let tmp = self.path.with_extension("tmp");
        let wrote = std::fs::OpenOptions::new().create(true).write(true).truncate(true).mode(0o600).open(&tmp).and_then(|mut f| {
            use std::io::Write;
            f.write_all(text.as_bytes())
        });
        if wrote.is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }

    /// Drop what is past its time. True when something went.
    fn expire(g: &mut Inner, now: i64) -> bool {
        let n = g.list.len();
        g.list.retain(|a| match a.ended {
            Some(t) => now - t < ENDED_KEEP_S,
            None => now - a.last < STALE_S,
        });
        g.list.len() != n
    }

    pub fn register(&self, session: &str, client: &str, task: &str, now: i64) -> Result<Agent, String> {
        let task = Who::clean(task);
        if task.is_empty() {
            return Err("a task name is required: a few words on what this agent does".into());
        }
        let uuid = uuid_v4().ok_or("no random source (/dev/urandom): no id was made")?;
        let a = Agent { uuid, session: Who::clean(session), client: Who::clean(client), task, born: now, last: now, calls: 0, ended: None };
        let mut g = self.inner.lock().unwrap();
        Self::expire(&mut g, now);
        while g.list.len() >= self.cap {
            let Some(i) = g.list.iter().enumerate().min_by_key(|(_, x)| x.ended.unwrap_or(x.last)).map(|(i, _)| i) else { break };
            g.list.remove(i);
        }
        g.list.push(a.clone());
        self.save(&mut g, now);
        Ok(a)
    }

    /// Mark an agent ended. None when no such id is registered.
    pub fn end(&self, uuid: &str, now: i64) -> Option<Agent> {
        let mut g = self.inner.lock().unwrap();
        Self::expire(&mut g, now);
        let a = g.list.iter_mut().find(|a| a.uuid == uuid)?;
        a.ended.get_or_insert(now);
        let done = a.clone();
        self.save(&mut g, now);
        Some(done)
    }

    /// Oldest first, after expiry.
    pub fn list(&self, now: i64) -> Vec<Agent> {
        let mut g = self.inner.lock().unwrap();
        if Self::expire(&mut g, now) {
            self.save(&mut g, now);
        }
        g.list.clone()
    }

    /// What the gate makes of the id a call carried. A live agent is counted and marked seen; no other record is touched.
    pub fn check(&self, uuid: &str, now: i64) -> State {
        if uuid.is_empty() {
            return State::Missing;
        }
        if !valid_uuid(uuid) {
            return State::Unknown;
        }
        let mut g = self.inner.lock().unwrap();
        let gone = Self::expire(&mut g, now);
        let st = match g.list.iter_mut().find(|a| a.uuid == uuid) {
            None => State::Unknown,
            Some(a) if a.ended.is_some() => State::Ended,
            Some(a) => {
                a.last = now;
                a.calls += 1;
                State::Live
            }
        };
        if gone || (st == State::Live && now - g.saved_at >= SAVE_EVERY_S) {
            self.save(&mut g, now);
        }
        st
    }

    pub fn live(&self, now: i64) -> usize {
        self.list(now).iter().filter(|a| a.ended.is_none()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(n: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mxp-agents-{n}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        d
    }

    #[test]
    fn a_uuid_has_the_v4_shape_and_is_unique() {
        let all: Vec<String> = (0..2000).map(|_| uuid_v4().unwrap()).collect();
        for u in &all[..20] {
            let p: Vec<&str> = u.split('-').collect();
            assert_eq!(p.iter().map(|x| x.len()).collect::<Vec<_>>(), vec![8, 4, 4, 4, 12], "{u}");
            assert!(u.chars().all(|c| c == '-' || c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{u}");
            assert!(p[2].starts_with('4'), "version nibble of {u}");
            assert!(matches!(p[3].as_bytes()[0], b'8' | b'9' | b'a' | b'b'), "variant nibble of {u}");
            assert!(valid_uuid(u));
        }
        let set: std::collections::HashSet<&String> = all.iter().collect();
        assert_eq!(set.len(), 2000, "2000 draws, no repeat");
        for bad in ["", "main", "0000", &"a".repeat(36), "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA", "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa\r\nx: y", "aaaaaaaa-aaaa-1aaa-8aaa-aaaaaaaaaaaa"] {
            assert!(!valid_uuid(bad), "{bad:?}");
        }
    }

    #[test]
    fn register_list_and_end() {
        let r = Registry::open(&tmp("rle"));
        let a = r.register("s1", "claude", "write tests", 1000).unwrap();
        let b = r.register("s1", "codex", "review", 1001).unwrap();
        assert_ne!(a.uuid, b.uuid);
        assert!(valid_uuid(&a.uuid));
        assert_eq!((a.session.as_str(), a.client.as_str(), a.task.as_str(), a.ended), ("s1", "claude", "write tests", None));
        let l = r.list(1002);
        assert_eq!(l.len(), 2);
        assert_eq!(r.check(&a.uuid, 1003), State::Live);
        let e = r.end(&a.uuid, 1004).unwrap();
        assert_eq!(e.ended, Some(1004));
        assert_eq!(r.check(&a.uuid, 1005), State::Ended);
        assert_eq!(r.check(&b.uuid, 1005), State::Live);
        assert!(r.end("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", 1006).is_none(), "an unknown id cannot be ended");
        assert_eq!(r.list(1007).len(), 2, "an ended agent stays listed for a while, marked");
    }

    #[test]
    fn check_tells_the_four_states_and_counts_only_the_agent_asked_for() {
        let r = Registry::open(&tmp("states"));
        let a = r.register("s1", "claude", "a", 10).unwrap();
        let b = r.register("s2", "claude", "b", 10).unwrap();
        assert_eq!(r.check("", 11), State::Missing);
        assert_eq!(r.check("nonsense", 11), State::Unknown);
        assert_eq!(r.check("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", 11), State::Unknown);
        assert_eq!(r.check(&a.uuid, 12), State::Live);
        assert_eq!(r.check(&a.uuid, 13), State::Live);
        let l = r.list(14);
        let (ra, rb) = (l.iter().find(|x| x.uuid == a.uuid).unwrap(), l.iter().find(|x| x.uuid == b.uuid).unwrap());
        assert_eq!((ra.calls, ra.last), (2, 13));
        assert_eq!((rb.calls, rb.last), (0, 10), "the other record is untouched");
        assert_eq!(State::Live.as_str(), "live");
        assert_eq!(State::Ended.as_str(), "ended");
        assert_eq!(State::Unknown.as_str(), "unknown");
        assert_eq!(State::Missing.as_str(), "missing");
    }

    #[test]
    fn ended_and_stale_entries_expire() {
        let r = Registry::open(&tmp("exp"));
        let ended = r.register("s", "c", "ended one", 0).unwrap();
        let idle = r.register("s", "c", "idle one", 0).unwrap();
        let busy = r.register("s", "c", "busy one", 0).unwrap();
        r.end(&ended.uuid, 100).unwrap();
        assert_eq!(r.list(100 + ENDED_KEEP_S - 1).len(), 3, "just before the keep time");
        r.check(&busy.uuid, STALE_S - 10);
        let l = r.list(100 + ENDED_KEEP_S + 1);
        assert!(l.iter().all(|x| x.uuid != ended.uuid), "an ended agent goes after {ENDED_KEEP_S} s");
        assert_eq!(r.check(&ended.uuid, 100 + ENDED_KEEP_S + 2), State::Unknown);
        let l = r.list(STALE_S + 5);
        assert!(l.iter().all(|x| x.uuid != idle.uuid), "an agent unseen for {STALE_S} s goes");
        assert!(l.iter().any(|x| x.uuid == busy.uuid), "a call keeps it alive");
        assert_eq!(r.check(&idle.uuid, STALE_S + 6), State::Unknown, "a stale id is refused like an unknown one");
    }

    #[test]
    fn the_file_is_private_and_a_reopen_finds_the_agents() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("file");
        let r = Registry::open(&d);
        let a = r.register("s1", "claude", "persist me", 50).unwrap();
        let f = d.join("agents.json");
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        let b = r.register("s1", "claude", "second", 51).unwrap();
        r.end(&b.uuid, 52).unwrap();
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600, "still 0600 after a rewrite");
        assert!(!std::fs::read_dir(&d).unwrap().flatten().any(|e| e.file_name().to_string_lossy().ends_with(".tmp")), "no temp file left");
        let again = Registry::open(&d);
        assert_eq!(again.check(&a.uuid, 60), State::Live);
        assert_eq!(again.check(&b.uuid, 60), State::Ended);
        std::fs::write(&f, "not json").unwrap();
        assert!(Registry::open(&d).list(70).is_empty(), "a broken file is an empty registry, not a crash");
    }

    #[test]
    fn a_full_registry_drops_the_least_recent_entry_and_text_is_cut() {
        let r = Registry::with_cap(&tmp("cap"), 3);
        let first = r.register("s", "c", "one", 1).unwrap();
        r.register("s", "c", "two", 2).unwrap();
        r.register("s", "c", "three", 3).unwrap();
        r.register("s", "c", "four", 4).unwrap();
        let l = r.list(5);
        assert_eq!(l.len(), 3);
        assert!(l.iter().all(|x| x.uuid != first.uuid));
        let long = r.register("s\r\nx-evil: 1", &"c".repeat(100), &"t".repeat(300), 6).unwrap();
        assert_eq!((long.session.as_str(), long.client.len(), long.task.len()), ("sx-evil: 1", 40, 40));
        assert!(r.register("s", "c", "   ", 7).is_err(), "a task name is required");
    }
}
