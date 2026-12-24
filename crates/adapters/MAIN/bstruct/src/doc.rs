//! What bstruct knows about the text of a record: frontmatter of a SKILL.md, the digest (the part before
//! `<!-- digest -->`), the outline of headings, one section by name, and the `requires` list.
//! Headings inside fenced code blocks are not headings.

use std::path::Path;

pub const MARK: &str = "<!-- digest -->";

#[derive(Debug, Default, PartialEq)]
pub struct Front {
    pub name: String,
    pub about: String,
    pub priority: Option<i64>,
    pub tags: String,
    pub requires: String,
    pub body: String,
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    let b = v.as_bytes();
    if b.len() >= 2 && (b[0] == b'"' || b[0] == b'\'') && b[b.len() - 1] == b[0] { v[1..v.len() - 1].to_string() } else { v.to_string() }
}

/// Tags as plain words: `#dev #rust` becomes `dev rust`.
pub fn plain_tags(t: &str) -> String {
    t.split(|c: char| c.is_whitespace() || c == ',').map(|w| w.trim_start_matches('#')).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Splits `---` frontmatter from the body. Keys read: name, description, and under `metadata:` priority, tags, requires.
/// Anything else is ignored; a file without frontmatter is all body.
pub fn parse_front(text: &str) -> Front {
    let mut f = Front::default();
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        f.body = text.to_string();
        return f;
    }
    let mut rest = Vec::new();
    let mut in_front = true;
    let mut in_meta = false;
    for l in lines {
        if in_front {
            if l.trim() == "---" {
                in_front = false;
                continue;
            }
            let indented = l.starts_with(' ') || l.starts_with('\t');
            let Some((k, v)) = l.trim().split_once(':') else { continue };
            let v = unquote(v);
            if !indented {
                in_meta = k == "metadata";
                match k {
                    "name" => f.name = v,
                    "description" => f.about = v,
                    _ => {}
                }
            } else if in_meta {
                match k {
                    "priority" => f.priority = v.parse().ok(),
                    "tags" => f.tags = plain_tags(&v),
                    "requires" => f.requires = v,
                    _ => {}
                }
            }
        } else {
            rest.push(l);
        }
    }
    f.body = rest.join("\n").trim_start_matches('\n').to_string();
    f
}

/// (line index, level, title) of every heading outside code fences.
fn headings(body: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut fence = false;
    for (i, l) in body.lines().enumerate() {
        let t = l.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence || !l.starts_with('#') {
            continue;
        }
        let level = l.chars().take_while(|c| *c == '#').count();
        if level <= 6 && l[level..].starts_with(' ') {
            out.push((i, level, l[level..].trim().to_string()));
        }
    }
    out
}

/// The part to read first: everything before the digest mark; without a mark the text up to the second
/// heading of the same level as the first, at most 60 lines.
pub fn digest(body: &str) -> String {
    if let Some(i) = body.lines().position(|l| l.trim() == MARK) {
        return body.lines().take(i).collect::<Vec<_>>().join("\n").trim_end().to_string();
    }
    let hs = headings(body);
    let end = hs.get(1).map(|h| h.0).unwrap_or(usize::MAX);
    body.lines().take(end.min(60)).collect::<Vec<_>>().join("\n").trim_end().to_string()
}

/// `title (lines)` of every heading after the digest, one per line, indented by level.
pub fn outline(body: &str) -> Vec<String> {
    let total = body.lines().count();
    let hs = headings(body);
    let mark = body.lines().position(|l| l.trim() == MARK).unwrap_or(0);
    let mut out = Vec::new();
    for (n, (i, level, title)) in hs.iter().enumerate() {
        if *i < mark {
            continue;
        }
        let end = hs[n + 1..].iter().find(|h| h.1 <= *level).map(|h| h.0).unwrap_or(total);
        out.push(format!("{}{} ({} lines)", "  ".repeat(level.saturating_sub(2).min(3)), title, end - i));
    }
    out
}

/// The first section whose title contains `part` (case-insensitive), with its subsections.
pub fn section(body: &str, part: &str) -> Option<String> {
    let want = part.to_lowercase();
    let hs = headings(body);
    let total = body.lines().count();
    let (n, (i, level, _)) = hs.iter().enumerate().find(|(_, h)| h.2.to_lowercase().contains(&want))?;
    let end = hs[n + 1..].iter().find(|h| h.1 <= *level).map(|h| h.0).unwrap_or(total);
    Some(body.lines().skip(*i).take(end - i).collect::<Vec<_>>().join("\n"))
}

#[derive(Debug, PartialEq)]
pub enum Need {
    /// `cmd:x`: a program on PATH.
    Cmd(String),
    /// A record of this store (`skill:x` or a bare name).
    Rec(String),
    /// `mcp:`, `lib:`, anything else: named, not checked.
    Other(String),
}

/// `requires` as words; a leading `?` marks an optional need.
pub fn needs(requires: &str) -> Vec<(bool, Need)> {
    requires
        .split_whitespace()
        .map(|w| {
            let (opt, w) = match w.strip_prefix('?') {
                Some(r) => (true, r),
                None => (false, w),
            };
            let n = match w.split_once(':') {
                Some(("cmd", c)) => Need::Cmd(c.to_string()),
                Some(("skill", s)) => Need::Rec(s.to_string()),
                Some(_) => Need::Other(w.to_string()),
                None => Need::Rec(w.to_string()),
            };
            (opt, n)
        })
        .collect()
}

pub fn on_path(cmd: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    if cmd.contains('/') {
        return false;
    }
    std::env::var_os("PATH").is_some_and(|p| {
        std::env::split_paths(&p).any(|d| std::fs::metadata(Path::new(&d).join(cmd)).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false))
    })
}

/// FNV-1a over the parts, with a separator byte so that moving text between fields changes the hash.
pub fn hash(parts: &[&str]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for p in parts {
        for b in p.bytes().chain(std::iter::once(0x1f)) {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKILL: &str = "---\nname: code\ndescription: Say less, prove it.\nmetadata:\n  priority: \"0\"\n  tags: \"#dev #rust\"\n  requires: \"?cmd:tmux cmd:gcc skill:rules\"\n---\n\n# code\n\nAlways read first.\n\n## Always\n\n- short\n\n<!-- digest -->\n\n## Parts\n\n### Say less\n\ntext one\n\n```\n# not a heading\n```\n\n### Write code\n\ntext two\n";

    #[test]
    fn frontmatter_is_read() {
        let f = parse_front(SKILL);
        assert_eq!((f.name.as_str(), f.about.as_str(), f.priority), ("code", "Say less, prove it.", Some(0)));
        assert_eq!(f.tags, "dev rust");
        assert_eq!(f.requires, "?cmd:tmux cmd:gcc skill:rules");
        assert!(f.body.starts_with("# code"));
        assert_eq!(parse_front("no front\nmatter").body, "no front\nmatter");
    }

    #[test]
    fn digest_stops_at_the_mark_and_outline_skips_it() {
        let b = parse_front(SKILL).body;
        let d = digest(&b);
        assert!(d.contains("Always read first") && d.contains("- short") && !d.contains("Parts"), "{d}");
        let o = outline(&b);
        assert_eq!(o.len(), 3, "{o:?}");
        assert!(o[0].starts_with("Parts") && o[1].trim_start().starts_with("Say less") && o[2].trim_start().starts_with("Write code"), "{o:?}");
        assert!(!o.iter().any(|l| l.contains("not a heading")));
    }

    #[test]
    fn a_section_comes_with_its_subsections_and_fences_do_not_split_it() {
        let b = parse_front(SKILL).body;
        let s = section(&b, "say less").unwrap();
        assert!(s.contains("text one") && s.contains("# not a heading") && !s.contains("text two"), "{s}");
        assert!(section(&b, "parts").unwrap().contains("text two"));
        assert!(section(&b, "nothing").is_none());
    }

    #[test]
    fn needs_split_by_kind() {
        let n = needs("?cmd:tmux cmd:gcc skill:rules karpathy mcp:blender");
        assert_eq!(n[0], (true, Need::Cmd("tmux".into())));
        assert_eq!(n[2], (false, Need::Rec("rules".into())));
        assert_eq!(n[3], (false, Need::Rec("karpathy".into())));
        assert_eq!(n[4], (false, Need::Other("mcp:blender".into())));
        assert!(on_path("sh") && !on_path("no-such-program-xyz"));
    }

    #[test]
    fn hash_depends_on_where_the_text_sits() {
        assert_ne!(hash(&["ab", "c"]), hash(&["a", "bc"]));
        assert_eq!(hash(&["x"]), hash(&["x"]));
    }
}
