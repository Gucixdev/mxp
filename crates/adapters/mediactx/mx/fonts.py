"""fonts: find installed fonts by name, style, licence and characters. fontconfig lists the fonts (`fc-list`), the licence comes from the
name table of each file (ids 0, 13, 14), read here with `struct` so that a search over hundreds of fonts imports no library. Fonts under
the SIL Open Font License and GNU FreeFont are flagged. The text of `q` is only compared with names, never put in a fontconfig pattern;
only a q made of letters, digits and spaces is passed to `fc-match`, as one argument after `--`."""
import re
import shutil
import struct
import subprocess
from pathlib import Path

from .common import Fail, as_int

FLAGS = ("ofl", "freefont", "free", "other", "unknown")
_CACHE: dict = {}
_MAC_EN, _WIN_EN = (1, 0), (3, 0x409)
_ENC = {(0, None): "utf_16_be", (3, 0): "utf_16_be", (3, 1): "utf_16_be", (3, 10): "utf_16_be", (3, 2): "shift_jis", (3, 3): "gb2312", (3, 4): "big5",
        (3, 5): "euc_kr", (3, 6): "johab", (1, 0): "mac_roman"}  # the same table fontTools uses for the name table; anything else is read as ascii


def _decode(plat: int, enc: int, raw: bytes):
    e = _ENC.get((plat, enc)) or _ENC.get((plat, None)) or "ascii"
    if e == "utf_16_be" and len(raw) % 2:
        raw = raw[:-1] if raw[-1:] == b"\0" else raw
    try:
        s = raw.decode(e)
    except (UnicodeDecodeError, LookupError):
        return None
    if all((ord(c) == 0) if i % 2 == 0 else (0x20 <= ord(c) <= 0x7E or ord(c) in (9, 10, 13)) for i, c in enumerate(s)):
        s = s[1::2]  # ascii text stored as utf-16 in a mac record
    return s


def name_strings(path: str, index: int = 0) -> dict:
    """{nameID: text} for ids 0 (copyright), 13 (licence), 14 (licence URL) of one font in a .ttf, .otf or .ttc file; {} if it is none of these.
    Which record wins is what fontTools getDebugName does: Windows English, else Mac English, else the last that decodes."""
    key = (path, index)
    if key in _CACHE:
        return _CACHE[key]
    out: dict = {}
    try:
        with open(path, "rb") as f:
            head = f.read(12)
            if head[:4] == b"ttcf":
                (n,) = struct.unpack(">I", head[8:12])
                if index >= n:
                    raise ValueError("no such font in the collection")
                f.seek(12 + 4 * index)
                f.seek(struct.unpack(">I", f.read(4))[0])
                head = f.read(12)
            if head[:4] not in (b"\0\1\0\0", b"OTTO", b"true", b"typ1"):
                raise ValueError("not an sfnt font")
            (nt,) = struct.unpack(">H", head[4:6])
            tab = f.read(16 * nt)
            for i in range(nt):
                tag, _, off, ln = struct.unpack(">4sIII", tab[16 * i:16 * i + 16])
                if tag == b"name":
                    f.seek(off)
                    data = f.read(min(ln, 4_000_000))
                    break
            else:
                raise ValueError("no name table")
        _, count, so = struct.unpack(">HHH", data[:6])
        recs: dict = {0: [], 13: [], 14: []}
        for i in range(count):
            plat, enc, lang, nid, ln, off = struct.unpack(">6H", data[6 + 12 * i:18 + 12 * i])
            if nid in recs:
                recs[nid].append((plat, enc, lang, data[so + off:so + off + ln]))
        for nid, rs in recs.items():
            win = mac = some = None
            for plat, enc, lang, raw in rs:
                s = _decode(plat, enc, raw)
                if s is None:
                    continue
                some = s
                if (plat, lang) == _WIN_EN:
                    win = s
                    break
                if (plat, lang) == _MAC_EN and mac is None:
                    mac = s
            if win or mac or some:
                out[nid] = win or mac or some
    except (OSError, ValueError, struct.error):
        out = {}
    _CACHE[key] = out
    return out


def _flat(t: str) -> str:
    return re.sub(r"\s+", " ", t).strip()


def classify(family: str, texts: list) -> tuple:
    """(licence id, flag) from the family and the texts [licence description, licence URL, copyright]. Flags: ofl, freefont, free, other, unknown."""
    t = [_flat(x or "") for x in texts]
    hay = " ".join(t).casefold()
    if re.search(r"open font licen[sc]e|\bsil ofl\b|scripts\.sil\.org/ofl|openfontlicense\.org", hay):
        v = re.search(r"\b(1\.[01])\b", hay)
        return (f"OFL-{v[1]}" if v else "OFL"), "ofl"
    gpl_exc = re.search(r"general public licen[sc]e", hay) and re.search(r"exception", hay)
    if re.match(r"free(sans|serif|mono)\b", family.casefold()) or "freefont" in hay or (gpl_exc and "free software foundation" in hay):
        return "GNU FreeFont", "freefont"
    if gpl_exc:
        return "GPL-font-exception", "free"
    if "apache licen" in hay:
        return "Apache-2.0", "free"
    if "ubuntu font licen" in hay:
        return "UFL-1.0", "free"
    if re.search(r"\bmit licen[sc]e\b", hay):
        return "MIT", "free"
    if "bitstream" in hay:
        return "Bitstream-Vera", "free"
    first = next((x for x in t[:2] if x), "")
    if first:
        return "other: " + first[:50].replace("|", "/"), "other"
    return "unknown", "unknown"


def freefont_hint(os_release: str) -> str:
    ids = set()
    for line in os_release.splitlines():
        k, _, v = line.partition("=")
        if k in ("ID", "ID_LIKE"):
            ids |= set(v.strip().strip("\"'").lower().split())
    if "arch" in ids:
        return "FreeFont is not installed. On Arch and derivatives: pacman -S gnu-free-fonts (licence GPL-3.0-or-later with font exception, https://www.gnu.org/software/freefont/)"
    return "FreeFont is not installed. Install the GNU FreeFont package with your package manager (the name differs by distro; search it for freefont); https://www.gnu.org/software/freefont/"


def _ranges(charset: str):
    r = []
    for tok in charset.split():
        a, _, b = tok.partition("-")
        try:
            r.append((int(a, 16), int(b or a, 16)))
        except ValueError:
            pass
    return r


def _fc_list(want_charset: bool) -> list:
    fc = shutil.which("fc-list")
    if not fc:
        raise Fail("fontconfig is not installed (no fc-list command): install the package `fontconfig`")
    fmt = "%{file}\t%{index}\t%{family[0]}\t%{style[0]}\t" + ("%{charset}" if want_charset else "") + "\n"
    r = subprocess.run([fc, "-f", fmt], capture_output=True, text=True, timeout=60, stdin=subprocess.DEVNULL)
    if r.returncode:
        raise Fail(f"fc-list exit {r.returncode}: {r.stderr.strip()[-300:]}")
    rows, seen = [], set()
    for line in r.stdout.splitlines():
        c = line.split("\t")
        if len(c) < 5 or (c[0], c[1], c[2], c[3]) in seen:
            continue
        seen.add((c[0], c[1], c[2], c[3]))
        rows.append(c)
    return rows


def run(a: dict) -> str:
    q = str(a.get("q") or "").strip()
    style = str(a.get("style") or "").strip().casefold()
    lic = str(a.get("license") or "").strip().lower()
    has = "".join(str(a.get("has") or "").split())
    limit = as_int(a.get("limit"), 40, 1, 2000)
    if lic and lic not in FLAGS:
        raise Fail(f"`license` is one of: ofl (SIL Open Font License), freefont (GNU FreeFont), free (ofl, freefont and other free licences), other, unknown; got {lic!r}. Example: {{\"license\":\"ofl\",\"has\":\"ąęż\"}}")
    words = q.casefold().split()
    need = [ord(c) for c in has]
    found = []
    for path, idx, fam, sty, charset in _fc_list(bool(need)):
        hay = f"{fam} {sty} {Path(path).name}".casefold()
        if (words and not all(w in hay for w in words)) or (style and style not in sty.casefold()):
            continue
        if need:
            rg = _ranges(charset)
            if not all(any(lo <= c <= hi for lo, hi in rg) for c in need):
                continue
        found.append((fam, sty, path, int(idx or 0)))
    rows = []
    for fam, sty, path, idx in found:
        n = name_strings(path, idx & 0xFFFF)
        rows.append((fam, sty, *classify(fam, [n.get(13, ""), n.get(14, ""), n.get(0, "")]), path, idx))
    if lic:
        rows = [r for r in rows if r[3] == lic or (lic == "free" and r[3] in ("ofl", "freefont"))]
    rows.sort(key=lambda r: (r[0].casefold(), r[1].casefold(), r[4], r[5]))
    count = {f: sum(1 for r in rows if r[3] == f) for f in FLAGS}
    head = f"{len(rows)} fonts: " + " ".join(f"{f}={count[f]}" for f in FLAGS) + (f" (showing {limit})" if len(rows) > limit else "")
    out = [head] + [f"{r[0]} | {r[1]} | {r[2]} | {r[4]}{'#' + str(r[5]) if r[5] else ''}" for r in rows[:limit]]
    if not rows and re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9 ]*", q) and shutil.which("fc-match"):
        m = subprocess.run(["fc-match", "-f", "%{family[0]} | %{style[0]} | %{file}\n", "--", q], capture_output=True, text=True, timeout=30, stdin=subprocess.DEVNULL).stdout.split(" | ")
        if len(m) == 3:
            out.append(f"fontconfig would use {m[0]} {m[1]} for {q!r} ({m[2].strip()})")
    if lic == "freefont" and not rows:
        try:
            text = Path("/etc/os-release").read_text()
        except OSError:
            text = ""
        out.append(freefont_hint(text))
    return "\n".join(out)
