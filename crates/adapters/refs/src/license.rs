//! The `license` tool of refs: SPDX ids (embedded list, so nothing is fetched to look one up), expression check,
//! a choice for your own code and a compatibility check for inbound code. The family and compatibility rules are
//! written here from the usual reading of each license: a quick check, not legal advice, and `check` is said
//! where the answer depends on how code is combined. Only `text` uses the network: it downloads one license text
//! from the spdx/license-list-data repository and keeps it in $MXP_LICENSE_DIR.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::OnceLock;

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::process::Command;

const LIST: &str = include_str!("spdx.tsv");
const EXCEPTIONS: &str = include_str!("exceptions.tsv");

#[derive(Deserialize, JsonSchema)]
pub struct Args {
    /// lookup | search | check | choose | compat | text
    pub action: String,
    /// lookup, text: SPDX id (case ignored).
    pub id: Option<String>,
    /// search: every word must appear in the id or name.
    pub query: Option<String>,
    /// search: public-domain, permissive, weak-copyleft, strong-copyleft, network-copyleft, noncommercial or other.
    pub family: Option<String>,
    /// search: only OSI approved (true) or not (false).
    pub osi: Option<bool>,
    /// search: how many to return (default 15, at most 100).
    pub limit: Option<usize>,
    /// check: an SPDX expression such as `MIT OR (GPL-2.0-or-later WITH Classpath-exception-2.0)`.
    pub expression: Option<String>,
    /// text: copyright holder to fill in.
    pub holder: Option<String>,
    /// text: year to fill in.
    pub year: Option<String>,
    /// choose: no (users owe nothing back), file, library, all or network.
    pub share_changes: Option<String>,
    /// choose: you want an explicit patent license.
    pub patent_grant: Option<bool>,
    /// choose: closed programs may use it (default true).
    pub closed_use_ok: Option<bool>,
    /// choose: a header-style file that people paste.
    pub single_file: Option<bool>,
    /// choose: no notice duty at all.
    pub public_domain: Option<bool>,
    /// choose: only OSI approved licenses (default true).
    pub osi_only: Option<bool>,
    /// compat: licenses of the code you want to take in.
    pub inbound: Option<Vec<String>>,
    /// compat: the license of your project.
    pub outbound: Option<String>,
    /// compat: static (copied or linked in, default) or process (called as a separate program).
    pub linking: Option<String>,
}

struct Lic {
    id: &'static str,
    name: &'static str,
    osi: bool,
    fsf: bool,
    deprecated: bool,
}

fn all() -> &'static Vec<Lic> {
    static L: OnceLock<Vec<Lic>> = OnceLock::new();
    L.get_or_init(|| {
        LIST.lines()
            .filter_map(|l| {
                let mut c = l.split('\t');
                Some(Lic { id: c.next()?, name: c.next()?, osi: c.next()? == "1", fsf: c.next()? == "1", deprecated: c.next()? == "1" })
            })
            .collect()
    })
}

/// (family, what you must do)
fn known(id: &str) -> Option<(&'static str, &'static str)> {
    Some(match id {
        "CC0-1.0" | "Unlicense" => ("public-domain", "nothing"),
        "0BSD" | "MIT-0" => ("public-domain", "nothing, no notice needed"),
        "MIT" | "ISC" => ("permissive", "keep the copyright line and the license text"),
        "BSD-2-Clause" => ("permissive", "keep the notice in source and in binaries' docs"),
        "BSD-3-Clause" => ("permissive", "keep the notice; do not use the authors' names to endorse"),
        "Zlib" => ("permissive", "do not misrepresent the origin; mark changed sources"),
        "Apache-2.0" => ("permissive", "keep NOTICE and the license, mark changed files; includes a patent grant that ends if you sue over patents"),
        "BSL-1.0" => ("permissive", "keep the notice in source only"),
        "CC-BY-4.0" => ("permissive", "credit the author; meant for content, not code"),
        "MPL-2.0" => ("weak-copyleft", "changes to MPL files stay MPL and public; other files in the work can be under any license"),
        "LGPL-2.1-only" | "LGPL-2.1-or-later" => ("weak-copyleft", "changes to the library stay LGPL; users must be able to relink it"),
        "LGPL-3.0-only" | "LGPL-3.0-or-later" => ("weak-copyleft", "like LGPL-2.1 plus GPLv3 terms on patents and installation"),
        "EPL-2.0" => ("weak-copyleft", "changes to EPL files stay EPL"),
        "GPL-2.0-only" => ("strong-copyleft", "the whole combined work must be GPL-2.0 with source"),
        "GPL-2.0-or-later" => ("strong-copyleft", "the whole combined work must be GPL (2 or later) with source"),
        "GPL-3.0-only" => ("strong-copyleft", "the whole combined work must be GPL-3.0 with source"),
        "GPL-3.0-or-later" => ("strong-copyleft", "the whole combined work must be GPL (3 or later) with source"),
        "AGPL-3.0-only" | "AGPL-3.0-or-later" => ("network-copyleft", "like GPL-3.0, and also for users who only reach it over a network"),
        "SSPL-1.0" => ("network-copyleft", "not OSI approved; offering it as a service obliges you to publish your whole service stack"),
        "CC-BY-NC-4.0" => ("noncommercial", "no commercial use; not a software license"),
        _ => return None,
    })
}

fn fam(id: &str) -> &'static str {
    if let Some((f, _)) = known(id) {
        return f;
    }
    for (p, f) in [("AGPL", "network-copyleft"), ("GPL", "strong-copyleft"), ("LGPL", "weak-copyleft"), ("CC-BY-NC", "noncommercial"), ("MPL", "weak-copyleft"), ("BSD", "permissive")] {
        if id.starts_with(p) {
            return f;
        }
    }
    "other"
}

fn permissive(f: &str) -> bool {
    matches!(f, "public-domain" | "permissive")
}

fn copyleft(f: &str) -> bool {
    matches!(f, "weak-copyleft" | "strong-copyleft" | "network-copyleft")
}

fn find(i: &str) -> Result<&'static Lic, String> {
    let l = all();
    l.iter().find(|x| x.id == i).or_else(|| l.iter().find(|x| x.id.eq_ignore_ascii_case(i))).ok_or_else(|| format!("no SPDX id {i:?}; action=search finds ids by name"))
}

fn entry(l: &Lic) -> Value {
    json!({"id": l.id, "name": l.name, "family": fam(l.id), "osi": l.osi, "fsf_libre": l.fsf, "deprecated": l.deprecated, "duties": known(l.id).map(|k| k.1).unwrap_or("read the text")})
}

fn need<'a>(v: &'a Option<String>, what: &str) -> Result<&'a str, String> {
    v.as_deref().filter(|s| !s.is_empty()).ok_or_else(|| format!("this action needs {what}"))
}

fn search(a: &Args) -> Value {
    let words: Vec<String> = a.query.as_deref().unwrap_or("").to_lowercase().split_whitespace().map(String::from).collect();
    let mut out: Vec<&Lic> = all()
        .iter()
        .filter(|l| !l.deprecated && a.osi.is_none_or(|o| l.osi == o) && a.family.as_deref().is_none_or(|f| fam(l.id) == f) && {
            let t = format!("{} {}", l.id, l.name).to_lowercase();
            words.iter().all(|w| t.contains(w))
        })
        .collect();
    out.sort_by_key(|l| (known(l.id).is_none(), l.id));
    json!({"total": out.len(), "shown": out.iter().take(a.limit.unwrap_or(15).clamp(1, 100)).map(|l| entry(l)).collect::<Vec<_>>()})
}

/// Parse an SPDX expression: operands (an id, `id+`, or a parenthesised expression), joined by AND, OR, and WITH + exception.
fn check(expr: &str) -> Value {
    let spaced = expr.replace('(', " ( ").replace(')', " ) ");
    let toks: Vec<&str> = spaced.split_whitespace().collect();
    let exc: BTreeSet<&str> = EXCEPTIONS.lines().collect();
    let (mut errors, mut unknown, mut ids, mut norm) = (Vec::new(), Vec::new(), BTreeSet::new(), Vec::new());
    let (mut depth, mut want_operand, mut want_exc) = (0i32, true, false);
    for t in &toks {
        let up = t.to_ascii_uppercase();
        if want_exc {
            want_exc = false;
            match exc.iter().find(|e| e.eq_ignore_ascii_case(t)) {
                Some(e) => {
                    ids.insert(e.to_string());
                    norm.push(e.to_string());
                }
                None => {
                    unknown.push(t.to_string());
                    norm.push(t.to_string());
                }
            }
            continue;
        }
        match (*t, up.as_str(), want_operand) {
            ("(", _, true) => {
                depth += 1;
                norm.push("(".into());
            }
            (")", _, false) if depth > 0 => {
                depth -= 1;
                norm.push(")".into());
            }
            (_, "AND" | "OR", false) => {
                want_operand = true;
                norm.push(up);
            }
            (_, "WITH", false) => {
                want_exc = true;
                norm.push(up);
            }
            (_, _, true) if !matches!(*t, "(" | ")") => {
                want_operand = false;
                let (base, plus) = t.strip_suffix('+').map(|b| (b, "+")).unwrap_or((t, ""));
                if base.starts_with("LicenseRef-") || base.starts_with("DocumentRef-") {
                    norm.push(t.to_string());
                } else if let Ok(l) = find(base) {
                    ids.insert(l.id.to_string());
                    norm.push(format!("{}{plus}", l.id));
                } else {
                    unknown.push(t.to_string());
                    norm.push(t.to_string());
                }
            }
            _ => errors.push(format!("unexpected {t:?}")),
        }
    }
    if toks.is_empty() {
        errors.push("empty expression".into());
    }
    if depth != 0 {
        errors.push("unbalanced parentheses".into());
    }
    if want_operand && !toks.is_empty() || want_exc {
        errors.push("expression ends where an id or exception is expected".into());
    }
    if !unknown.is_empty() {
        errors.push(format!("Unknown license key(s): {}", unknown.join(", ")));
    }
    let valid = errors.is_empty();
    let normalized = norm.join(" ").replace("( ", "(").replace(" )", ")");
    json!({
        "valid": valid,
        "normalized": valid.then_some(normalized),
        "errors": errors,
        "ids": if valid { ids.iter().cloned().collect::<Vec<_>>() } else { vec![] },
        "deprecated": ids.iter().filter(|i| all().iter().any(|l| l.id == i.as_str() && l.deprecated)).collect::<Vec<_>>(),
        "families": ids.iter().map(|i| (i.clone(), fam(i))).collect::<std::collections::BTreeMap<_, _>>(),
    })
}

fn choose(a: &Args) -> Value {
    let share = a.share_changes.as_deref().unwrap_or("no");
    let mut pick: Vec<(&str, &str)> = if a.public_domain == Some(true) {
        vec![("Unlicense", "public-domain dedication, no notice duty"), ("0BSD", "no conditions at all; closer to a license than a dedication, so lawyers like it more"), ("CC0-1.0", "the dedication with a fallback license; meant for data more than code")]
    } else {
        match share {
            "network" => vec![("AGPL-3.0-or-later", "copyleft that also covers network use")],
            "all" => vec![("GPL-3.0-or-later", "everything built on it stays open; patent clause included"), ("GPL-2.0-or-later", "same, but compatible with GPLv2-only code; no patent clause")],
            "library" => vec![("LGPL-3.0-or-later", "library changes come back, apps may be closed; users must be able to relink"), ("MPL-2.0", "file-level, no relinking duty, patent clause")],
            "file" => vec![("MPL-2.0", "changes to your files stay open, the rest of a work can be closed; patent clause")],
            _ if a.patent_grant == Some(true) => vec![("Apache-2.0", "explicit patent grant; adds NOTICE and changed-file duties; not compatible with GPL-2.0-only")],
            _ if a.single_file == Some(true) => vec![("MIT", "short, widely accepted, one notice"), ("Unlicense", "stb-style 'MIT or public domain': offer both")],
            _ => vec![("MIT", "short, compatible with nearly everything, the usual default"), ("Apache-2.0", "the same plus a patent grant, at the cost of NOTICE duties"), ("BSD-3-Clause", "like MIT plus a no-endorsement clause")],
        }
    };
    if a.closed_use_ok == Some(false) && share == "no" && a.public_domain != Some(true) {
        pick = vec![("GPL-3.0-or-later", "closed programs may not use it")];
    }
    let osi_only = a.osi_only.unwrap_or(true);
    let ranked: Vec<Value> = pick
        .into_iter()
        .filter(|(i, _)| !osi_only || *i == "Unlicense" || find(i).is_ok_and(|l| l.osi))
        .map(|(i, why)| json!({"id": i, "why": why, "duties": known(i).map(|k| k.1).unwrap_or(""), "family": fam(i)}))
        .collect();
    json!({"ranked": ranked, "note": "not legal advice; contributors must agree before a later change of license"})
}

fn compat(a: &Args) -> Result<Value, String> {
    let o = find(need(&a.outbound, "outbound")?)?.id;
    let fo = fam(o);
    let linking = a.linking.as_deref().unwrap_or("static");
    let inbound = a.inbound.as_ref().filter(|v| !v.is_empty()).ok_or("this action needs inbound")?;
    let mut res = Vec::new();
    for raw in inbound {
        let i = find(raw)?.id;
        let fi = fam(i);
        let (v, why): (&str, String) = if linking == "process" && (copyleft(fi) || fi == "noncommercial") {
            ("yes", "a separate process is not a derived work; keep its license for the program itself".into())
        } else if i == o {
            ("yes", "same license".into())
        } else if permissive(fi) {
            if i == "Apache-2.0" && o == "GPL-2.0-only" {
                ("no", "Apache-2.0 patent terms clash with GPL-2.0-only; GPL-3.0 or GPL-2.0-or-later can take it".into())
            } else {
                ("yes", format!("permissive: keep its notice{}", if i == "Apache-2.0" { "; the combined work is effectively governed by Apache terms too" } else { "" }))
            }
        } else if fi == "noncommercial" {
            ("no", "no-commercial terms are not open-source terms; inspiration only".into())
        } else if fi == "other" {
            ("check", "not in the rules table; read the text".into())
        } else if permissive(fo) {
            ("no", format!("{fi} would force the whole result to {i}; take the idea, write your own code"))
        } else if (i.starts_with("GPL") || i.starts_with("AGPL") || i.starts_with("LGPL")) && (o.starts_with("GPL") || o.starts_with("AGPL")) {
            if i == "GPL-2.0-only" || o == "GPL-2.0-only" {
                ("no", "GPL-2.0-only and GPL-3.0 cannot be mixed".into())
            } else {
                ("check", "possible when the outbound version is at least the inbound one; AGPL adds network duties".into())
            }
        } else if fi == "weak-copyleft" && copyleft(fo) {
            ("check", "weak copyleft keeps its own files under its license; the rest follows the outbound license".into())
        } else {
            ("check", format!("{fi} into {fo}: depends on how the code is combined"))
        };
        res.push(json!({"inbound": i, "family": fi, "verdict": v, "why": why}));
    }
    Ok(json!({"outbound": o, "family": fo, "linking": linking, "results": res, "note": "not legal advice"}))
}

async fn text(a: &Args) -> Result<Value, String> {
    let l = find(need(&a.id, "id")?)?;
    let dir = std::env::var_os("MXP_LICENSE_DIR").map(PathBuf::from).unwrap_or_else(|| {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))).unwrap_or_default().join("mxp/licenses")
    });
    let f = dir.join(format!("{}.txt", l.id));
    let mut t = match std::fs::read_to_string(&f) {
        Ok(t) => t,
        Err(_) => {
            let url = format!("https://raw.githubusercontent.com/spdx/license-list-data/main/text/{}.txt", l.id);
            let o = tokio::time::timeout(std::time::Duration::from_secs(30), Command::new("curl").args(["-sS", "-L", "--fail", "-m", "25", &url]).output())
                .await
                .map_err(|_| format!("timeout fetching {url}"))?
                .map_err(|e| format!("curl: {e}"))?;
            if !o.status.success() {
                return Err(format!("could not fetch {url}: {}", String::from_utf8_lossy(&o.stderr).trim()));
            }
            let t = String::from_utf8_lossy(&o.stdout).into_owned();
            let _ = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&f, &t));
            t
        }
    };
    if let Some(h) = a.holder.as_deref() {
        for ph in ["<copyright holders>", "<owner>", "<name of author>", "<copyright holder>"] {
            t = t.replace(ph, h);
        }
    }
    if let Some(y) = a.year.as_deref() {
        t = t.replace("<year>", y);
    }
    Ok(json!({"id": l.id, "header": format!("SPDX-License-Identifier: {}", l.id), "text": t}))
}

pub async fn run(a: Args) -> Result<String, String> {
    let v = match a.action.as_str() {
        "lookup" => entry(find(need(&a.id, "id")?)?),
        "search" => search(&a),
        "check" => check(need(&a.expression, "expression")?),
        "choose" => choose(&a),
        "compat" => compat(&a)?,
        "text" => text(&a).await?,
        x => return Err(format!("action: lookup, search, check, choose, compat or text, not {x:?}")),
    };
    Ok(v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(action: &str) -> Args {
        serde_json::from_value(json!({"action": action})).unwrap()
    }

    #[test]
    fn list_and_families() {
        assert!(all().len() > 700);
        assert_eq!(find("mit").unwrap().id, "MIT");
        assert!(find("nope").is_err());
        assert_eq!(fam("GPL-3.0-only"), "strong-copyleft");
        assert_eq!(fam("LGPL-2.1-or-later"), "weak-copyleft");
        assert_eq!(fam("AGPL-1.0-only"), "network-copyleft");
    }

    #[test]
    fn expressions() {
        let v = check("MIT OR (GPL-2.0-or-later WITH Classpath-exception-2.0)");
        assert_eq!(v["valid"], true, "{v}");
        assert_eq!(v["normalized"], "MIT OR (GPL-2.0-or-later WITH Classpath-exception-2.0)");
        assert_eq!(v["ids"], json!(["Classpath-exception-2.0", "GPL-2.0-or-later", "MIT"]));
        assert_eq!(check("mit and apache-2.0")["normalized"], "MIT AND Apache-2.0");
        assert_eq!(check("MIT AND Foo")["valid"], false);
        assert_eq!(check("MIT OR")["valid"], false);
        assert_eq!(check("(MIT")["valid"], false);
        assert_eq!(check("MIT Apache-2.0")["valid"], false);
        assert_eq!(check("GPL-2.0-only+")["valid"], true);
    }

    #[test]
    fn choice_and_compat() {
        let mut a = args("choose");
        a.patent_grant = Some(true);
        assert_eq!(choose(&a)["ranked"][0]["id"], "Apache-2.0");
        let mut c = args("compat");
        c.outbound = Some("MIT".into());
        c.inbound = Some(vec!["MIT".into(), "Apache-2.0".into(), "GPL-3.0-only".into(), "CC-BY-NC-4.0".into()]);
        let v = compat(&c).unwrap();
        let verdicts: Vec<&str> = v["results"].as_array().unwrap().iter().map(|r| r["verdict"].as_str().unwrap()).collect();
        assert_eq!(verdicts, ["yes", "yes", "no", "no"]);
        c.linking = Some("process".into());
        assert_eq!(compat(&c).unwrap()["results"][2]["verdict"], "yes");
        c.outbound = Some("GPL-2.0-only".into());
        c.linking = None;
        c.inbound = Some(vec!["Apache-2.0".into()]);
        assert_eq!(compat(&c).unwrap()["results"][0]["verdict"], "no");
    }

    #[test]
    fn search_filters() {
        let mut a = args("search");
        a.query = Some("gnu general".into());
        a.family = Some("strong-copyleft".into());
        a.limit = Some(3);
        let v = search(&a);
        assert!(v["total"].as_u64().unwrap() >= 4);
        assert_eq!(v["shown"].as_array().unwrap().len(), 3);
    }
}
