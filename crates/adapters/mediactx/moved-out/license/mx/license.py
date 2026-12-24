"""license: SPDX ids (list in spdx.tsv, so nothing is fetched to look one up), expression check, a pick for your own code and
an inbound/outbound compatibility check. One argument `q` is detected:
  `A, B -> C`            compat (can code under A and B go into a project under C)
  `MIT`                  lookup of one id          `mit or apache-2.0`  expression check and normalize
  `permissive`, `gnu`    search by family or words `MIT text`           full licence text (the only network use)
  `need patent grant`    choose
The family and compatibility rules are the usual reading of each licence: a quick check, not legal advice.
This is the part of mediactx that is meant to grow later."""
import re
from pathlib import Path

from .common import Fail, need_arg, sub_dir

HERE = Path(__file__).parent
EX = '{"q":"MIT"} or {"q":"GPL-3.0-only -> MIT"} or {"q":"mit or apache-2.0"} or {"q":"permissive"}'
FAMILIES = ("public-domain", "permissive", "weak-copyleft", "strong-copyleft", "network-copyleft", "noncommercial", "other")

KNOWN = {
    "CC0-1.0": ("public-domain", "nothing"), "Unlicense": ("public-domain", "nothing"),
    "0BSD": ("public-domain", "nothing, no notice needed"), "MIT-0": ("public-domain", "nothing, no notice needed"),
    "MIT": ("permissive", "keep the copyright line and the license text"), "ISC": ("permissive", "keep the copyright line and the license text"),
    "BSD-2-Clause": ("permissive", "keep the notice in source and in binaries' docs"),
    "BSD-3-Clause": ("permissive", "keep the notice; do not use the authors' names to endorse"),
    "Zlib": ("permissive", "do not misrepresent the origin; mark changed sources"),
    "Apache-2.0": ("permissive", "keep NOTICE and the license, mark changed files; includes a patent grant that ends if you sue over patents"),
    "BSL-1.0": ("permissive", "keep the notice in source only"),
    "CC-BY-4.0": ("permissive", "credit the author; meant for content, not code"),
    "MPL-2.0": ("weak-copyleft", "changes to MPL files stay MPL and public; other files in the work can be under any license"),
    "LGPL-2.1-only": ("weak-copyleft", "changes to the library stay LGPL; users must be able to relink it"),
    "LGPL-2.1-or-later": ("weak-copyleft", "changes to the library stay LGPL; users must be able to relink it"),
    "LGPL-3.0-only": ("weak-copyleft", "like LGPL-2.1 plus GPLv3 terms on patents and installation"),
    "LGPL-3.0-or-later": ("weak-copyleft", "like LGPL-2.1 plus GPLv3 terms on patents and installation"),
    "EPL-2.0": ("weak-copyleft", "changes to EPL files stay EPL"),
    "GPL-2.0-only": ("strong-copyleft", "the whole combined work must be GPL-2.0 with source"),
    "GPL-2.0-or-later": ("strong-copyleft", "the whole combined work must be GPL (2 or later) with source"),
    "GPL-3.0-only": ("strong-copyleft", "the whole combined work must be GPL-3.0 with source"),
    "GPL-3.0-or-later": ("strong-copyleft", "the whole combined work must be GPL (3 or later) with source"),
    "AGPL-3.0-only": ("network-copyleft", "like GPL-3.0, and also for users who only reach it over a network"),
    "AGPL-3.0-or-later": ("network-copyleft", "like GPL-3.0, and also for users who only reach it over a network"),
    "SSPL-1.0": ("network-copyleft", "not OSI approved; offering it as a service obliges you to publish your whole service stack"),
    "CC-BY-NC-4.0": ("noncommercial", "no commercial use; not a software license"),
}

_lics: list | None = None
_exc: list | None = None


def lics() -> list[tuple[str, str, bool, bool, bool]]:
    """(id, name, osi, fsf, deprecated), read once."""
    global _lics
    if _lics is None:
        _lics = []
        for l in (HERE / "spdx.tsv").read_text().splitlines():
            c = l.split("\t")
            if len(c) >= 5:
                _lics.append((c[0], c[1], c[2] == "1", c[3] == "1", c[4] == "1"))
    return _lics


def excs() -> list[str]:
    global _exc
    if _exc is None:
        _exc = [l for l in (HERE / "exceptions.tsv").read_text().splitlines() if l]
    return _exc


def fam(i: str) -> str:
    if i in KNOWN:
        return KNOWN[i][0]
    for p, f in (("AGPL", "network-copyleft"), ("GPL", "strong-copyleft"), ("LGPL", "weak-copyleft"), ("CC-BY-NC", "noncommercial"), ("MPL", "weak-copyleft"), ("BSD", "permissive")):
        if i.startswith(p):
            return f
    return "other"


def permissive(f: str) -> bool:
    return f in ("public-domain", "permissive")


def copyleft(f: str) -> bool:
    return f in ("weak-copyleft", "strong-copyleft", "network-copyleft")


def find(i: str):
    l = lics()
    return next((x for x in l if x[0] == i), None) or next((x for x in l if x[0].lower() == i.lower()), None)


def must_find(i: str):
    r = find(i)
    if not r:
        raise Fail(f"no SPDX id {i!r}. Search by words instead: {{\"q\":\"{i.split('-')[0].lower()}\"}}")
    return r


def line(l) -> str:
    f = fam(l[0])
    flags = ", ".join(x for x, on in (("OSI", l[2]), ("FSF-libre", l[3]), ("deprecated", l[4])) if on)
    return f"{l[0]} | {l[1]} | {f}" + (f" | {flags}" if flags else "")


# ---- the actions -----------------------------------------------------------------------------

def search(words: list[str], families: tuple[str, ...] | None, limit: int = 15) -> str:
    out = [l for l in lics() if not l[4] and (not families or fam(l[0]) in families) and all(w in f"{l[0]} {l[1]}".lower() for w in words)]
    out.sort(key=lambda l: (l[0] not in KNOWN, l[0]))
    if not out:
        raise Fail(f"nothing matches {' '.join(words)!r}. Try one word, e.g. {{\"q\":\"apache\"}}, or a family: {', '.join(FAMILIES[:6])}")
    return f"{len(out)} match(es), first {min(limit, len(out))} (id | name | family | flags):\n" + "\n".join(line(l) for l in out[:limit])


def lookup(l) -> str:
    duty = KNOWN[l[0]][1] if l[0] in KNOWN else "read the text"
    return line(l) + f"\nduties: {duty}"


def check(expr: str) -> tuple[bool, str]:
    toks = expr.replace("(", " ( ").replace(")", " ) ").split()
    errors, unknown, ids, norm = [], [], set(), []
    depth, want_operand, want_exc = 0, True, False
    for t in toks:
        up = t.upper()
        if want_exc:
            want_exc = False
            e = next((x for x in excs() if x.lower() == t.lower()), None)
            if e:
                ids.add(e)
                norm.append(e)
            else:
                unknown.append(t)
                norm.append(t)
        elif t == "(" and want_operand:
            depth += 1
            norm.append("(")
        elif t == ")" and not want_operand and depth > 0:
            depth -= 1
            norm.append(")")
        elif up in ("AND", "OR") and not want_operand:
            want_operand = True
            norm.append(up)
        elif up == "WITH" and not want_operand:
            want_exc = True
            norm.append(up)
        elif want_operand and t not in ("(", ")"):
            want_operand = False
            base, plus = (t[:-1], "+") if t.endswith("+") else (t, "")
            l = find(base)
            if base.startswith(("LicenseRef-", "DocumentRef-")):
                norm.append(t)
            elif l:
                ids.add(l[0])
                norm.append(l[0] + plus)
            else:
                unknown.append(t)
                norm.append(t)
        else:
            errors.append(f"unexpected {t!r}")
    if not toks:
        errors.append("empty expression")
    if depth:
        errors.append("unbalanced parentheses")
    if (want_operand and toks) or want_exc:
        errors.append("expression ends where an id or exception is expected")
    if unknown:
        errors.append("unknown license key(s): " + ", ".join(unknown))
    if errors:
        return False, "invalid: " + "; ".join(errors) + "\nfix: join ids with AND, OR or WITH; look an id up with {\"q\":\"<word>\"}"
    n = " ".join(norm).replace("( ", "(").replace(" )", ")")
    fams = ", ".join(f"{i}={fam(i)}" for i in sorted(ids) if i not in excs())
    dep = [i for i in sorted(ids) if any(l[0] == i and l[4] for l in lics())]
    return True, f"valid: {n}\nfamilies: {fams}" + (f"\ndeprecated: {', '.join(dep)}" if dep else "")


def choose(q: str) -> str:
    s = q.lower()
    has = lambda *w: any(x in s for x in w)  # noqa: E731
    if has("public domain", "no conditions", "no notice"):
        pick = [("Unlicense", "public-domain dedication, no notice duty"), ("0BSD", "no conditions at all; closer to a license than a dedication, so lawyers like it more"), ("CC0-1.0", "the dedication with a fallback license; meant for data more than code")]
        share = "no"
    elif has("network", "saas", "agpl", "hosted"):
        pick, share = [("AGPL-3.0-or-later", "copyleft that also covers network use")], "network"
    elif has("library", "lgpl", "relink"):
        pick, share = [("LGPL-3.0-or-later", "library changes come back, apps may be closed; users must be able to relink"), ("MPL-2.0", "file-level, no relinking duty, patent clause")], "library"
    elif has("per file", "per-file", "file level", "file-level", "mpl"):
        pick, share = [("MPL-2.0", "changes to your files stay open, the rest of a work can be closed; patent clause")], "file"
    elif has("copyleft", "everything open", "share all", "gpl", "stay open"):
        pick, share = [("GPL-3.0-or-later", "everything built on it stays open; patent clause included"), ("GPL-2.0-or-later", "same, but compatible with GPLv2-only code; no patent clause")], "all"
    elif has("patent"):
        pick, share = [("Apache-2.0", "explicit patent grant; adds NOTICE and changed-file duties; not compatible with GPL-2.0-only")], "no"
    elif has("single file", "single-file", "header", "stb", "paste"):
        pick, share = [("MIT", "short, widely accepted, one notice"), ("Unlicense", "stb-style 'MIT or public domain': offer both")], "no"
    else:
        pick, share = [("MIT", "short, compatible with nearly everything, the usual default"), ("Apache-2.0", "the same plus a patent grant, at the cost of NOTICE duties"), ("BSD-3-Clause", "like MIT plus a no-endorsement clause")], "no"
    if has("no closed", "open only", "not closed", "no proprietary") and share == "no":
        pick = [("GPL-3.0-or-later", "closed programs may not use it")]
    osi_only = not has("not osi", "non-osi")
    rows = [f"{n}. {i} - {why}" for n, (i, why) in enumerate((p for p in pick if not osi_only or p[0] == "Unlicense" or (find(p[0]) and find(p[0])[2])), 1)]
    return "\n".join(rows) + "\nnot legal advice; contributors must agree before a later change of license"


def compat(left: list[str], right: str, linking: str) -> str:
    o = must_find(right)[0]
    fo = fam(o)
    if linking not in ("static", "process"):
        raise Fail("link is `static` (copied or linked in, default) or `process` (called as a separate program)")
    res = []
    for raw in left:
        i = must_find(raw)[0]
        fi = fam(i)
        if linking == "process" and (copyleft(fi) or fi == "noncommercial"):
            v, why = "yes", "a separate process is not a derived work; keep its license for the program itself"
        elif i == o:
            v, why = "yes", "same license"
        elif permissive(fi):
            if i == "Apache-2.0" and o == "GPL-2.0-only":
                v, why = "no", "Apache-2.0 patent terms clash with GPL-2.0-only; GPL-3.0 or GPL-2.0-or-later can take it"
            else:
                v, why = "yes", "permissive: keep its notice" + ("; the combined work is effectively governed by Apache terms too" if i == "Apache-2.0" else "")
        elif fi == "noncommercial":
            v, why = "no", "no-commercial terms are not open-source terms; inspiration only"
        elif fi == "other":
            v, why = "check", "not in the rules table; read the text"
        elif permissive(fo):
            v, why = "no", f"{fi} would force the whole result to {i}; take the idea, write your own code"
        elif i.startswith(("GPL", "AGPL", "LGPL")) and o.startswith(("GPL", "AGPL")):
            if "GPL-2.0-only" in (i, o):
                v, why = "no", "GPL-2.0-only and GPL-3.0 cannot be mixed"
            else:
                v, why = "check", "possible when the outbound version is at least the inbound one; AGPL adds network duties"
        elif fi == "weak-copyleft" and copyleft(fo):
            v, why = "check", "weak copyleft keeps its own files under its license; the rest follows the outbound license"
        else:
            v, why = "check", f"{fi} into {fo}: depends on how the code is combined"
        res.append(f"{i} ({fi}): {v} - {why}")
    return f"into {o} ({fo}), {linking}:\n" + "\n".join(res) + "\nnot legal advice"


def text(l, holder, year, out) -> str:
    import urllib.request

    f = sub_dir("licenses") / f"{l[0]}.txt"
    if f.exists():
        t = f.read_text()
    else:
        url = f"https://raw.githubusercontent.com/spdx/license-list-data/main/text/{l[0]}.txt"
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "mxp-mediactx"}), timeout=30) as r:
                t = r.read().decode("utf-8", "replace")
        except Exception as e:
            raise Fail(f"could not fetch {url}: {e}. Only the id leaves the machine; check the network")
        f.write_text(t)
    if holder:
        for ph in ("<copyright holders>", "<owner>", "<name of author>", "<copyright holder>"):
            t = t.replace(ph, holder)
    if year:
        t = t.replace("<year>", str(year))
    head = f"SPDX-License-Identifier: {l[0]}"
    if out:
        o = Path(out).expanduser()
        o.parent.mkdir(parents=True, exist_ok=True)
        o.write_text(t)
        return f"wrote {o} ({len(t)} chars); {head}"
    return head + "\n---\n" + t


# ---- detect ----------------------------------------------------------------------------------

ARROW = re.compile(r"\s*(?:->|=>|→|\binto\b)\s*", re.I)
STOP = {"and", "or", "with", "&", "+"}


def run(a: dict) -> str:
    q = need_arg(a, "q", EX).strip()
    low = q.lower()
    linking = str(a.get("link") or "static").lower()
    parts = ARROW.split(q, maxsplit=1)
    if len(parts) == 2 and parts[0] and parts[1].strip():
        left = [x for x in re.split(r"[,;\s]+", parts[0]) if x and x.lower() not in STOP]
        right = parts[1].split()[0].strip(",;")
        if len(parts[1].split()) > 1 and parts[1].split()[1].lower() in ("process", "static"):
            linking = parts[1].split()[1].lower()
        return compat(left, right, linking)
    m = re.fullmatch(r"(\S+)\s+text", low)
    if m or low.startswith("text "):
        ident = q.split()[0] if m else q.split(None, 1)[1].strip()
        return text(must_find(ident), a.get("holder"), a.get("year"), a.get("out"))
    one = find(q)
    if one:
        return lookup(one)
    if q.endswith("+") and find(q[:-1]):
        return check(q)[1]
    toks = q.replace("(", " ( ").replace(")", " ) ").split()
    ids = [t for t in toks if t.lower() not in STOP and t not in ("(", ")")]
    ops = any(t.upper() in ("AND", "OR", "WITH") for t in toks) or "(" in q
    if ops:
        return check(q)[1]
    if len(ids) > 1 and all(find(t.rstrip(",;")) for t in ids):
        return "\n".join(lookup(find(t.rstrip(",;"))) for t in ids)
    if low in FAMILIES:
        return search([], (low,))
    if low == "copyleft":
        return search([], ("weak-copyleft", "strong-copyleft", "network-copyleft"))
    if len(toks) > 1 and re.search(r"\b(need|want|choose|recommend|pick|which|patent|public domain|saas|network|library|single.file|header|closed)\b", low):
        return choose(q)
    return search(low.split(), None)
