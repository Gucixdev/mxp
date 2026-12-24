"""The `fonts` tool: find installed fonts through fontconfig, say which are GNU FreeFont or under the SIL Open Font
License, read the licence from the name table. The server gets a private fonts.conf that lists only a folder of small
fonts made here with fontTools, so the answers are exact; a few tests also look at the fonts of this machine.
Run with ./check (it adds fonttools for the fixtures)."""
import subprocess
import sys
import time
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).parent))
from helpers import ROOT, UV, env, have  # noqa: E402
from mcpclient import Client  # noqa: E402

pytestmark = pytest.mark.skipif(not (UV and have("fc-list")), reason="needs uv and fontconfig")
fontTools = pytest.importorskip("fontTools", reason="fixtures are built with fontTools (./check adds it)")

OFL = "This Font Software is licensed under the SIL Open Font License, Version 1.1. This license is available with a FAQ at: https://openfontlicense.org"
FREE = "GNU General Public License version 3 or later with a font exception, see https://www.gnu.org/software/freefont/license.html"


def make_font(path: Path, family: str, style: str, chars: str = "AB", weight: int = 400, license: str | None = None, url: str | None = None, copyright: str | None = None):
    from fontTools.fontBuilder import FontBuilder
    from fontTools.pens.ttGlyphPen import TTGlyphPen

    names = [".notdef"] + [f"uni{ord(c):04X}" for c in chars]
    fb = FontBuilder(1000, isTTF=True)
    fb.setupGlyphOrder(names)
    fb.setupCharacterMap({ord(c): f"uni{ord(c):04X}" for c in chars})
    pen = TTGlyphPen(None)
    pen.moveTo((0, 0))
    pen.lineTo((0, 500))
    pen.lineTo((500, 500))
    pen.lineTo((500, 0))
    pen.closePath()
    fb.setupGlyf({n: pen.glyph() for n in names})
    fb.setupHorizontalMetrics({n: (600, 0) for n in names})
    fb.setupHorizontalHeader(ascent=800, descent=-200)
    nm = {"familyName": family, "styleName": style}
    for k, v in (("licenseDescription", license), ("licenseInfoURL", url), ("copyright", copyright)):
        if v:
            nm[k] = v
    fb.setupNameTable(nm)
    fb.setupOS2(usWeightClass=weight)
    fb.setupPost()
    fb.save(str(path))
    return path


def fonts_conf(tmp: Path, d: Path) -> Path:
    c = tmp / "fonts.conf"
    c.write_text(f'<?xml version="1.0"?><!DOCTYPE fontconfig SYSTEM "urn:fontconfig:fonts.dtd"><fontconfig><dir>{d}</dir><cachedir>{tmp / "fccache"}</cachedir></fontconfig>')
    return c


@pytest.fixture(scope="module")
def fx(tmp_path_factory):
    """Six fonts: FreeSans (GPL with font exception), Acme Open Regular and Bold and Acme Polish (OFL), Acme Closed (all rights reserved), Acme Mono (says nothing)."""
    tmp = tmp_path_factory.mktemp("fonts")
    d = tmp / "ttf"
    d.mkdir()
    make_font(d / "FreeSans.ttf", "FreeSans", "Regular", license=FREE, copyright="Copyright (C) 2002, 2012 Free Software Foundation, Inc.")
    make_font(d / "AcmeOpen-Regular.ttf", "Acme Open", "Regular", license=OFL, url="https://openfontlicense.org")
    make_font(d / "AcmeOpen-Bold.ttf", "Acme Open", "Bold", weight=700, license=OFL, url="https://openfontlicense.org")
    make_font(d / "AcmePolish.ttf", "Acme Polish", "Regular", chars="A\u017b\u017c", license=OFL)
    make_font(d / "AcmeClosed.ttf", "Acme Closed", "Regular", license="All rights reserved.")
    make_font(d / "AcmeMono.ttf", "Acme Mono", "Regular")
    c = Client([UV, "run", "-q", "--script", str(ROOT / "mediactx.py")], env(tmp, FONTCONFIG_FILE=str(fonts_conf(tmp, d)), CONTEXT7_API_URL="http://127.0.0.1:9"))
    c.tmp, c.dir = tmp, d
    yield c
    c.close()


def rows(text: str) -> list[list[str]]:
    return [[c.strip() for c in l.split(" | ")] for l in text.splitlines() if " | " in l]


def test_list_everything_and_count_by_licence(fx):
    t, err = fx.call("fonts", {})
    assert not err, t
    assert t.splitlines()[0].startswith("6 fonts"), t
    assert len(rows(t)) == 6
    head = t.splitlines()[0]
    assert "ofl=3" in head and "freefont=1" in head and "other=1" in head and "unknown=1" in head, head
    fam = {r[0]: r for r in rows(t)}
    assert fam["Acme Open"][2] == "OFL-1.1" and fam["Acme Mono"][2] == "unknown" and fam["Acme Closed"][2].startswith("other")
    assert fam["FreeSans"][2].startswith("GNU FreeFont")
    assert Path(fam["Acme Open"][3].split("#")[0]).is_file()


def test_filters(fx):
    t, _ = fx.call("fonts", {"q": "acme open"})
    assert [r[1] for r in rows(t)] == ["Bold", "Regular"] or [r[1] for r in rows(t)] == ["Regular", "Bold"]
    t, _ = fx.call("fonts", {"q": "acme", "style": "bold"})
    assert len(rows(t)) == 1 and rows(t)[0][:2] == ["Acme Open", "Bold"], t
    t, _ = fx.call("fonts", {"license": "ofl"})
    assert sorted(r[0] for r in rows(t)) == ["Acme Open", "Acme Open", "Acme Polish"] and all(r[2] == "OFL-1.1" for r in rows(t)), t
    t, _ = fx.call("fonts", {"license": "freefont"})
    assert [r[0] for r in rows(t)] == ["FreeSans"] and "FreeFont is not installed" not in t, t
    t, _ = fx.call("fonts", {"license": "free"})
    assert len(rows(t)) == 4, t  # OFL x3 and FreeFont
    t, _ = fx.call("fonts", {"license": "unknown"})
    assert [r[0] for r in rows(t)] == ["Acme Mono"], t
    t, _ = fx.call("fonts", {"has": "\u017b"})
    assert [r[0] for r in rows(t)] == ["Acme Polish"], t  # coverage from the font's character map
    t, _ = fx.call("fonts", {"has": "AB\u017b"})
    assert t.startswith("0 fonts"), t
    t, _ = fx.call("fonts", {"license": "ofl", "has": "A\u017c", "style": "regular"})
    assert [r[0] for r in rows(t)] == ["Acme Polish"], t
    t, _ = fx.call("fonts", {"limit": 2})
    assert t.splitlines()[0].startswith("6 fonts") and "showing 2" in t.splitlines()[0] and len(rows(t)) == 2, t


def test_bad_filters_say_the_fix(fx):
    t, err = fx.call("fonts", {"license": "gpl3"})
    assert err and "ofl" in t and "freefont" in t, t
    t, err = fx.call("fonts", {"limit": "many"})
    assert err and "number" in t, t


def test_text_in_q_is_only_matched_never_run(fx, tmp_path):
    evil = tmp_path / "pwned"
    for q in (f"$(touch {evil})", f"`touch {evil}`", f"x; touch {evil}", "a:b=c", "-v", "../../etc", "{}"):
        t, err = fx.call("fonts", {"q": q})
        assert not err and t.startswith("0 fonts"), (q, t)
    assert not evil.exists()
    t, _ = fx.call("fonts", {"q": "zzznosuchfont"})
    assert t.startswith("0 fonts") and "fontconfig would use" in t, t  # plain words get an fc-match answer
    t, _ = fx.call("fonts", {"q": "a:b=c"})
    assert "fontconfig would use" not in t, t  # a pattern character never goes to fc-match


def test_missing_freefont_is_reported_with_the_package(tmp_path):
    d = tmp_path / "ttf"
    d.mkdir()
    make_font(d / "AcmeOpen.ttf", "Acme Open", "Regular", license=OFL)
    c = Client([UV, "run", "-q", "--script", str(ROOT / "mediactx.py")], env(tmp_path, FONTCONFIG_FILE=str(fonts_conf(tmp_path, d))))
    t, err = c.call("fonts", {"license": "freefont"})
    c.close()
    assert not err and t.startswith("0 fonts") and "FreeFont is not installed" in t, t
    assert "freefont" in t.lower() and ("gnu-free-fonts" in t or "package manager" in t), t


def test_freefont_hint_by_distro():
    sys.path.insert(0, str(ROOT))
    from mx import fonts

    arch = fonts.freefont_hint("NAME=\"CachyOS Linux\"\nID=cachyos\nID_LIKE=arch\n")
    assert "pacman -S gnu-free-fonts" in arch and "GPL-3.0-or-later" in arch
    other = fonts.freefont_hint("ID=plan9\n")
    assert "gnu-free-fonts" not in other and "package manager" in other and "freefont" in other.lower()
    assert "package manager" in fonts.freefont_hint("")


@pytest.mark.parametrize("family,texts,want", [
    ("Noto Sans", ["This Font Software is licensed under the SIL Open Font License, Version 1.1."], ("OFL-1.1", "ofl")),
    ("X", ["Licensed under the SIL OFL 1.1 http://scripts.sil.org/OFL"], ("OFL-1.1", "ofl")),
    ("X", ["", "https://openfontlicense.org"], ("OFL", "ofl")),
    ("Roboto", ["Licensed under the Apache License, Version 2.0"], ("Apache-2.0", "free")),
    ("Ubuntu", ["Ubuntu Font Licence Version 1.0"], ("UFL-1.0", "free")),
    ("DejaVu Sans", ["Fonts are (c) Bitstream (see below). DejaVu changes are in public domain."], ("Bitstream-Vera", "free")),
    ("FreeSerif", [""], ("GNU FreeFont", "freefont")),
    ("Other", ["GNU General Public License v3 or later with font exception", "Free Software Foundation"], ("GNU FreeFont", "freefont")),
    ("Other", ["GNU General Public License v2 with the font embedding exception"], ("GPL-font-exception", "free")),
    ("Other", ["The MIT License"], ("MIT", "free")),
    ("Other", ["All rights reserved."], ("other: All rights reserved.", "other")),
    ("Other", [], ("unknown", "unknown")),
])
def test_classify_licence(family, texts, want):
    sys.path.insert(0, str(ROOT))
    from mx import fonts

    assert fonts.classify(family, texts) == want


def test_name_table_reader_matches_fonttools(fx):
    """The reader in mx/fonts.py (struct, no import of fontTools) gives the same strings as fontTools for the fixtures and for fonts of this machine."""
    sys.path.insert(0, str(ROOT))
    from fontTools.ttLib import TTFont
    from mx import fonts

    files = sorted(fx.dir.glob("*.ttf"))
    sysfonts = subprocess.run(["fc-list", "-f", "%{file}\t%{index}\n"], capture_output=True, text=True).stdout.splitlines()
    files += [Path(l.split("\t")[0]) for l in sysfonts if l.split("\t")[0].endswith((".ttf", ".otf")) and l.endswith("\t0")][:12]
    assert len(files) >= 6
    for f in files:
        got = fonts.name_strings(str(f), 0)
        ref = TTFont(str(f), lazy=True, fontNumber=0)["name"]
        for nid in (0, 13, 14):
            assert got.get(nid, "") == (ref.getDebugName(nid) or ""), (f.name, nid)
    assert fonts.name_strings(str(fx.dir / "nope.ttf"), 0) == {}
    (fx.tmp / "junk.ttf").write_bytes(b"not a font at all" * 10)
    assert fonts.name_strings(str(fx.tmp / "junk.ttf"), 0) == {}


def test_probe_and_edit_a_found_font(fx, tmp_path):
    t, err = fx.call("probe", {"source": str(fx.dir / "AcmeOpen-Bold.ttf")})
    assert not err and t.startswith("kind=font family=Acme Open style=Bold glyphs=3") and "license=OFL-1.1" in t, t
    t, _ = fx.call("probe", {"source": str(fx.dir / "FreeSans.ttf")})
    assert "license=GNU FreeFont" in t, t
    o = tmp_path / "s.woff2"
    t, err = fx.call("edit", {"source": str(fx.dir / "AcmePolish.ttf"), "do": "subset A", "out": str(o)})
    assert not err and o.exists() and "missing=" not in t, t
    t, err = fx.call("edit", {"source": str(fx.dir / "AcmePolish.ttf"), "do": "subset AQ", "out": str(tmp_path / "s2.ttf")})
    assert not err and "missing=Q" in t, t
    t, err = fx.call("edit", {"source": str(fx.dir / "AcmePolish.ttf"), "do": "convert", "out": str(tmp_path / "c.woff")})
    assert not err and (tmp_path / "c.woff").exists(), t


def test_this_machines_fonts(tmp_path):
    """Real fonts: some are under the OFL, the file of every row exists, the whole search takes seconds."""
    c = Client([UV, "run", "-q", "--script", str(ROOT / "mediactx.py")], env(tmp_path))
    t0 = time.perf_counter()
    t, err = c.call("fonts", {"license": "ofl", "limit": 5})
    dt = time.perf_counter() - t0
    c.close()
    assert not err, t
    if t.startswith("0 fonts"):
        pytest.skip("no OFL font installed here")
    assert all(r[2].startswith("OFL") and Path(r[3].split("#")[0]).is_file() for r in rows(t)), t
    assert dt < 8, f"{dt:.1f} s for a whole-system licence search"
