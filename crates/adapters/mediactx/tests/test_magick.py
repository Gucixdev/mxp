"""The ImageMagick backend of `edit` and `probe`: formats Pillow cannot read or write, the steps only ImageMagick has,
and the refusals that keep user text out of the command line. Run with ./check.

Three kinds of test: against the real `magick` (output sizes and pixels), against a fake `magick` that logs its argument
list (to prove what is and is not passed, and that a refused call never starts the program), and against the policy
file that mediactx hands to the real `magick`."""
import json
import re
import subprocess
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).parent))
from helpers import ROOT, UV, env, have  # noqa: E402
from mcpclient import Client  # noqa: E402

pytestmark = pytest.mark.skipif(not (UV and have("magick")), reason="needs uv and the magick command")


def im_formats() -> dict:
    out = subprocess.run(["magick", "-list", "format"], capture_output=True, text=True).stdout
    return {m[1]: m[2] for m in (re.match(r"\s*([A-Z0-9_-]+)\*?\s+\S+\s+([r-][w-][+-])\s", l) for l in out.splitlines()) if m}


FORMATS = im_formats() if have("magick") else {}


def magick(out: Path, *args):
    subprocess.run(["magick", *args, str(out)], check=True, capture_output=True)
    return out


@pytest.fixture(scope="module")
def srv(tmp_path_factory):
    tmp = tmp_path_factory.mktemp("im")
    c = Client([UV, "run", "-q", "--script", str(ROOT / "mediactx.py")], env(tmp, CONTEXT7_API_URL="http://127.0.0.1:9", MXP_YTDLP="false"))
    c.tmp = tmp
    yield c
    c.close()


@pytest.fixture
def png(tmp_path):
    return magick(tmp_path / "a.png", "-size", "40x20", "xc:red")


SVG = '<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50"><rect width="100" height="50" fill="red"/></svg>'


def pixel(p: Path, x=0, y=0):
    s = subprocess.run(["magick", str(p), "-format", f"%[pixel:p{{{x},{y}}}]", "info:"], capture_output=True, text=True).stdout
    return [float(v) for v in re.findall(r"[\d.]+", s)[:3]]


# ---- formats Pillow cannot handle ------------------------------------------------------------

def test_svg_probe_and_render(srv, tmp_path):
    f = tmp_path / "a.svg"
    f.write_text(SVG)
    t, err = srv.call("probe", {"source": str(f)})
    assert not err and t.startswith("kind=image format=SVG size=100x50 "), t
    o = tmp_path / "o.png"
    t, err = srv.call("edit", {"source": str(f), "do": "resize 50%", "out": str(o)})
    assert not err and "size=50x25" in t and "via=imagemagick" in t and o.exists(), t
    t, err = srv.call("edit", {"source": str(f), "do": "density 192", "out": str(o)})
    assert not err and "size=200x100" in t, t  # 96 dpi is the default, 192 doubles the raster
    assert pixel(o, 10, 10)[0] > 200  # red
    t, err = srv.call("edit", {"source": str(f), "do": "gray"})  # no out: a vector source becomes a png
    assert not err and "out=" in t and ".png" in t.split("out=")[1].split()[0], t


@pytest.mark.parametrize("ext", ["psd", "jxl", "avif", "heic", "exr", "tga", "jp2"])
def test_format_round_trip(srv, png, tmp_path, ext):
    """png to the format and back: the formats of this machine's ImageMagick that Pillow lacks or reads only."""
    name = {"jp2": "JP2", "psd": "PSD", "jxl": "JXL", "avif": "AVIF", "heic": "HEIC", "exr": "EXR", "tga": "TGA"}[ext]
    if "w" not in FORMATS.get(name, "---") or "r" not in FORMATS.get(name, "---"):
        pytest.skip(f"this ImageMagick cannot read and write {name}")
    o = tmp_path / f"o.{ext}"
    t, err = srv.call("edit", {"source": str(png), "do": "convert", "out": str(o)})
    if err and ("delegate" in t or "encoder" in t.lower() or "plugin" in t.lower()):
        pytest.skip(f"no {name} encoder here: {t[:120]}")
    assert not err and o.exists() and "via=imagemagick" in t, t
    t, err = srv.call("probe", {"source": str(o)})
    assert not err and t.startswith(f"kind=image format={name} size=40x20"), t
    back = tmp_path / "back.png"
    t, err = srv.call("edit", {"source": str(o), "do": "resize 50%", "out": str(back)})
    assert not err and "size=20x10" in t, t


def test_heic_default_output_is_jpg(srv, png, tmp_path):
    if "w" not in FORMATS.get("HEIC", "---"):
        pytest.skip("no HEIC writer")
    h = tmp_path / "p.heic"
    t, err = srv.call("edit", {"source": str(png), "do": "convert", "out": str(h)})
    if err:
        pytest.skip(f"no HEIC encoder: {t[:100]}")
    t, err = srv.call("edit", {"source": str(h), "do": "resize 10x"})
    assert not err and ".jpg" in t.split("out=")[1].split()[0] and "size=10x5" in t, t


def test_pdf_first_page_needs_ghostscript(srv, png, tmp_path):
    p = tmp_path / "d.pdf"
    t, err = srv.call("edit", {"source": str(png), "do": "convert", "out": str(p)})
    assert not err and p.exists(), t
    t, err = srv.call("edit", {"source": str(p), "do": "resize 50%", "out": str(tmp_path / "d.png")})
    if have("gs"):
        assert not err and "via=imagemagick" in t, t
    else:
        assert err and "Ghostscript" in t and "gs" in t, t  # the fix is in the message


def test_unreadable_extension_lists_the_formats(srv, tmp_path):
    f = tmp_path / "x.xyz"
    f.write_text("hi")
    t, err = srv.call("edit", {"source": str(f), "do": "gray"})
    assert err and "svg" in t and "heic" in t and "png" in t, t


# ---- steps only ImageMagick has --------------------------------------------------------------

def test_trim_pad_tint(srv, tmp_path):
    base = magick(tmp_path / "b.png", "-size", "40x30", "xc:white", "-fill", "black", "-draw", "rectangle 10,10 19,14")
    t, err = srv.call("edit", {"source": str(base), "do": "trim"})
    assert not err and "size=10x5" in t and "via=imagemagick" in t, t
    noisy = magick(tmp_path / "n.png", "-size", "40x30", "xc:white", "-fill", "#fafafa", "-draw", "rectangle 0,0 39,0", "-fill", "black", "-draw", "rectangle 10,10 19,14")
    t, _ = srv.call("edit", {"source": str(noisy), "do": "trim"})
    assert "size=10x5" not in t, t  # the top row is #fafafa, not the corner colour of the rest, so an exact trim stops there
    t, _ = srv.call("edit", {"source": str(noisy), "do": "trim 5%"})
    assert "size=10x5" in t, t
    t, err = srv.call("edit", {"source": str(base), "do": "pad 60x60 blue", "out": str(tmp_path / "p.png")})
    assert not err and "size=60x60" in t, t
    assert pixel(tmp_path / "p.png", 1, 1)[2] > 200 and pixel(tmp_path / "p.png", 1, 1)[0] < 50  # the corner is blue
    t, err = srv.call("edit", {"source": str(base), "do": "pad 60x60; crop 0,0,10,10"})
    assert not err and "size=10x10" in t, t  # a crop after a pad is not shifted by the pad's gravity
    gray = magick(tmp_path / "g.png", "-size", "20x20", "xc:gray50")
    o = tmp_path / "t.png"
    t, err = srv.call("edit", {"source": str(gray), "do": "tint red 80", "out": str(o)})
    r, g, b = pixel(o)
    assert not err and r > g + 20 and abs(g - b) < 8, (t, r, g, b)


def test_contact_sheet_of_frames(srv, tmp_path):
    gif = magick(tmp_path / "f.gif", "-size", "30x20", "xc:red", "xc:green", "xc:blue", "xc:yellow", "xc:cyan", "xc:magenta")
    o = tmp_path / "s.png"
    t, err = srv.call("edit", {"source": str(gif), "do": "sheet 3 40", "out": str(o)})
    assert not err and "via=imagemagick" in t, t
    w, h = (int(v) for v in re.search(r"size=(\d+)x(\d+)", t).groups())
    assert (w, h) == (3 * 48, 2 * 48), t  # 3 columns, 2 rows of 40 px cells with 4 px around each
    t, err = srv.call("edit", {"source": str(gif), "do": "sheet 3; gray"})
    assert err and "last" in t, t


def test_first_frame_only_for_single_image_outputs(srv, tmp_path):
    gif = magick(tmp_path / "f.gif", "-size", "30x20", "xc:red", "xc:green", "xc:blue")
    o = tmp_path / "one.jxl" if "w" in FORMATS.get("JXL", "---") else tmp_path / "one.png"
    t, err = srv.call("edit", {"source": str(gif), "do": "pad 40x40", "out": str(o)})
    assert not err and o.exists() and not list(tmp_path.glob("one-*")), t


def test_step_errors_say_the_fix(srv, png):
    t, err = srv.call("edit", {"source": str(png), "do": "pad 100"})
    assert err and "pad" in t and "WxH" in t, t
    t, err = srv.call("edit", {"source": str(png), "do": "trimm"})
    assert err and "did you mean 'trim'" in t, t
    t, err = srv.call("edit", {"source": str(png), "do": "sheet x"})
    assert err and "sheet" in t, t


# ---- Pillow stays the default ----------------------------------------------------------------

FAKE_MAGICK = '''#!/usr/bin/env python3
import json, os, pathlib, sys
a = sys.argv[1:]
if a[:2] == ["-list", "format"]:
    print("   Format  Module    Mode  Description\\n-------------------------------------------------------------------------------\\n"
          "      PNG  PNG       rw-   Portable Network Graphics\\n     JPEG* JPEG      rw-   Joint Photographic Experts Group JFIF format\\n"
          "      SVG  SVG       rw+   Scalable Vector Graphics\\n     AVIF  HEIC      rw+   AV1 Image File Format\\n      PDF  PDF       rw+   Portable Document Format")
    sys.exit(0)
with open(os.environ["FAKE_LOG"], "a") as f:
    f.write(json.dumps(a) + "\\n")
if a and a[0] == "identify":
    print("SVG 100 50 sRGB srgb 3 8")
    sys.exit(0)
o = a[-1].split(":", 1)[1] if ":" in a[-1] else a[-1]
pathlib.Path(o).write_bytes(b"x")
'''


@pytest.fixture(scope="module")
def fk(tmp_path_factory):
    """A server whose ImageMagick is a script that logs every call."""
    tmp = tmp_path_factory.mktemp("fake")
    fake = tmp / "magick"
    fake.write_text(FAKE_MAGICK)
    fake.chmod(0o755)
    log = tmp / "calls.log"
    log.write_text("")
    c = Client([UV, "run", "-q", "--script", str(ROOT / "mediactx.py")], env(tmp, MXP_MAGICK=str(fake), FAKE_LOG=str(log), CONTEXT7_API_URL="http://127.0.0.1:9"))
    c.tmp, c.log = tmp, log
    c.calls = lambda: [json.loads(l) for l in log.read_text().splitlines()]
    yield c
    c.close()


def test_pillow_is_used_when_it_can_do_the_job(fk, png):
    before = len(fk.calls())
    t, err = fk.call("edit", {"source": str(png), "do": "resize 20x; gray", "out": str(png.with_suffix(".jpg"))})
    assert not err and "size=20x10" in t and "via=" not in t, t
    t, err = fk.call("probe", {"source": str(png)})
    assert not err and t.startswith("kind=image format=PNG") and "via=" not in t, t
    assert len(fk.calls()) == before, "magick must not run for png and jpg work that Pillow does"


def test_magick_is_used_for_its_formats_and_steps_only(fk, png, tmp_path):
    before = len(fk.calls())
    t, err = fk.call("edit", {"source": str(png), "do": "convert", "out": str(tmp_path / "x.avif")})
    assert not err and "via=imagemagick" in t, t
    t, err = fk.call("edit", {"source": str(png), "do": "trim", "out": str(tmp_path / "x.png")})
    assert not err and "via=imagemagick" in t, t
    assert len(fk.calls()) == before + 2


def test_argument_list_is_built_from_validated_steps(fk, tmp_path):
    svg = tmp_path / "a.svg"
    svg.write_text(SVG)
    o = tmp_path / "o.png"
    fk.log.write_text("")
    t, err = fk.call("edit", {"source": str(svg), "do": "density 192; resize 50%; pad 80x80 #00ff00; quality 70", "out": str(o)})
    assert not err, t
    (argv,) = fk.calls()
    assert argv[:2] == ["-limit", "memory"] and argv.count("-limit") == 5, argv  # resource limits come first
    tail = argv[argv.index("-density"):]
    assert tail == ["-density", "192", f"SVG:{svg.resolve()}[0]", "-auto-orient", "-resize", "50%",
                    "-background", "#00ff00", "-compose", "Copy", "-gravity", "center", "-extent", "80x80", "-gravity", "None",
                    "-strip", "-quality", "70", f"PNG:{o.resolve()}"], tail
    for a in argv:  # no element that came from the caller is a bare option: only the path elements carry user text
        assert not a.startswith(("msl:", "url:", "ephemeral:", "@", "label:", "-write", "-script")), a


@pytest.mark.parametrize("do", ["rotate 90", "rotate -90", "flip v", "flip h", "crop 5,2,25,18", "gray", "bright 0.5", "contrast 1.5", "resize 20x", "fit 10x10"])
def test_both_backends_do_the_same_to_the_picture(srv, tmp_path, do):
    """`density 96` changes nothing but sends the job to ImageMagick; the result must match what Pillow makes of the same steps."""
    src = magick(tmp_path / "q.png", "-size", "40x20", "xc:red", "-fill", "lime", "-draw", "rectangle 20,0 39,9", "-fill", "blue", "-draw", "rectangle 0,10 9,19")
    a, b = tmp_path / "pillow.png", tmp_path / "magick.png"
    t1, e1 = srv.call("edit", {"source": str(src), "do": do, "out": str(a)})
    t2, e2 = srv.call("edit", {"source": str(src), "do": f"density 96; {do}", "out": str(b)})
    assert not e1 and not e2 and "via=" not in t1 and "via=imagemagick" in t2, (t1, t2)
    assert re.search(r"size=\S+", t1)[0] == re.search(r"size=\S+", t2)[0], (t1, t2)
    r = subprocess.run(["magick", "compare", "-metric", "AE", "-fuzz", "20%", str(a), str(b), "null:"], capture_output=True, text=True)
    differing = int(float(re.match(r"[\d.e+]+", r.stderr)[0]))
    w, h = (int(v) for v in re.search(r"size=(\d+)x(\d+)", t1).groups())
    assert differing <= 0.06 * w * h, f"{do}: {differing} of {w * h} pixels differ between Pillow and ImageMagick"


# ---- refusals --------------------------------------------------------------------------------

BAD_PATHS = ["msl:evil.png", "url:http://127.0.0.1:9/a.png", "ephemeral:x.png", "label:@/etc/hostname", "text:@x.txt", "png:x.png",
             "@list.txt", "-write", "-script", "|cat x.png", "dir/a:b.png", "x.png[0]", "/tmp/a%d.png", "a*.png", "new\nline.png", "{x}.png", "x.png?"]


@pytest.mark.parametrize("bad", BAD_PATHS)
def test_refuses_coder_prefixes_and_special_characters_in_source(fk, bad):
    before = len(fk.calls())
    for tool, args in (("edit", {"source": bad, "do": "gray"}), ("probe", {"source": bad})):
        t, err = fk.call(tool, args)
        assert err and "refus" in t.lower(), (bad, t)
    assert len(fk.calls()) == before, "a refused path must never start magick"


@pytest.mark.parametrize("bad", BAD_PATHS)
def test_refuses_the_same_in_out(fk, png, bad, tmp_path):
    before = len(fk.calls())
    t, err = fk.call("edit", {"source": str(png), "do": "gray", "out": bad})
    assert err and "refus" in t.lower(), (bad, t)
    assert len(fk.calls()) == before
    assert not list(Path(".").glob("evil*")) and not Path("x.png").exists()


@pytest.mark.parametrize("do", ["pad 10x10 red -write evil.png", "pad 10x10 red;-write evil.png", "tint red;msl:x", "trim 5% -write x.png", "trim 5%\n-script x",
                                "pad 10x10 @x", "pad 10x10 (red)", "tint 'red' 50", "density 300 -write x", "sheet 3 40 -write x", "resize 800x -write x",
                                "crop 1,2,3,4 -write x", "fit 10x10 msl:x", "rotate 90 -write x", "quality 80 -write x"])
def test_step_text_cannot_add_options(fk, png, do):
    before = len(fk.calls())
    t, err = fk.call("edit", {"source": str(png), "do": do})
    assert err, (do, t)
    assert len(fk.calls()) == before, f"{do!r} reached magick: {fk.calls()[-1]}"
    assert not Path("evil.png").exists() and not Path("x.png").exists()


def test_a_missing_magick_names_the_package(tmp_path, png):
    c = Client([UV, "run", "-q", "--script", str(ROOT / "mediactx.py")], env(tmp_path, MXP_MAGICK=str(tmp_path / "no-such-magick")))
    svg = tmp_path / "a.svg"
    svg.write_text(SVG)
    t, err = c.call("edit", {"source": str(svg), "do": "gray"})
    assert err and "ImageMagick" in t and "imagemagick" in t and "svg" in t, t
    t, err = c.call("edit", {"source": str(png), "do": "gray"})  # Pillow work does not need it
    assert not err and "size=40x20" in t, t
    c.close()


# ---- the policy file handed to the real magick ------------------------------------------------

def test_policy_blocks_scripting_coders_and_keeps_colours_working(tmp_path):
    sys.path.insert(0, str(ROOT))
    from mx import im

    e = im.env()
    assert e["MAGICK_CONFIGURE_PATH"].split(":")[0] == str(ROOT / "mx" / "magick")
    msl = tmp_path / "w.msl"
    target = tmp_path / "pwned.png"
    msl.write_text(f'<?xml version="1.0"?><image><read filename="xc:red"/><write filename="{target}"/></image>')
    r = subprocess.run(["magick", f"msl:{msl}", "null:"], env=e, capture_output=True, text=True)
    assert "security policy" in r.stderr and not target.exists(), r.stderr
    r = subprocess.run(["magick", "xc:red", "-format", "%[pixel:p{0,0}]", "info:"], env=e, capture_output=True, text=True)
    assert r.stdout.startswith("srgb(255,0,0)"), (r.stdout, r.stderr)  # the system colors.xml is still found
    r = subprocess.run(["magick", "mvg:x.mvg", "null:"], env=e, capture_output=True, text=True, cwd=tmp_path)
    assert "security policy" in r.stderr, r.stderr
    r = subprocess.run(["magick", "https://127.0.0.1:9/a.png", "null:"], env=e, capture_output=True, text=True, cwd=tmp_path)
    assert r.returncode and "curl" not in r.stderr and "delegate failed" not in r.stderr, r.stderr  # the http delegate (curl) is never started
    p = subprocess.run(["magick", "-list", "policy"], env=e, capture_output=True, text=True).stdout
    assert "mx/magick/policy.xml" in p and "time" in p and "memory" in p, p  # the resource limits are loaded
