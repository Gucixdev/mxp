"""Tests for mediactx. Run: ./check   (uv run --no-project --with pytest pytest tests)

The server is driven over stdio with tests/mcpclient.py against a private media dir and a private HOME: the live gateway,
the live daemon and ~/.local/share are never touched. yt-dlp is a fake script, so no test
needs the network."""
import ast
import json
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).parent))
from helpers import ROOT, UV, env, have  # noqa: E402
from mcpclient import Client  # noqa: E402

HEAVY = ("PIL", "av", "trimesh", "numpy", "fontTools", "markitdown", "brotli", "requests", "pandas", "magika", "onnxruntime", "mcp", "pydantic")


# ---- lazy loading ----------------------------------------------------------------------------

def test_no_heavy_import_at_module_level():
    """Fails when a module of the server imports a library that is not in the standard library at the top of the file."""
    bad = []
    for f in [ROOT / "mediactx.py", *sorted((ROOT / "mx").glob("*.py"))]:
        for node in ast.parse(f.read_text()).body:
            names = [a.name for a in node.names] if isinstance(node, ast.Import) else [node.module or ""] if isinstance(node, ast.ImportFrom) and node.level == 0 else []
            bad += [f"{f.name}: {n}" for n in names if n.split(".")[0] not in sys.stdlib_module_names]
    assert not bad, f"module-level imports outside the standard library (move them into the function that needs them): {bad}"


def test_tools_list_and_fonts_load_no_heavy_library(tmp_path):
    """Run the server with plain python3 and python -X importtime: tools/list, the answer for the moved `docs` tool and a `fonts` search
    (fontconfig plus the name table read with struct) must work and no heavy module may appear in the import log."""
    c = Client([sys.executable, "-X", "importtime", str(ROOT / "mediactx.py")], env(tmp_path))
    assert len(c.tools()) == 5
    text, err = c.call("docs", {})
    assert err and "adapters.context7" in text
    if have("fc-list"):
        text, err = c.call("fonts", {"q": "sans", "limit": 3})
        assert not err and "|" in text, text
    log = c.close()
    loaded = {l.split("|")[-1].strip().split(".")[0] for l in log.splitlines() if "|" in l}
    assert not [m for m in HEAVY if m in loaded], [m for m in HEAVY if m in loaded]


# ---- the tool list ---------------------------------------------------------------------------

@pytest.fixture(scope="module")
def srv(tmp_path_factory):
    tmp = tmp_path_factory.mktemp("srv")
    if not UV:
        pytest.skip("uv is not installed")
    c = Client([UV, "run", "-q", "--script", str(ROOT / "mediactx.py")], env(tmp, MXP_YTDLP="false"))
    c.tmp = tmp
    yield c
    c.close()


def test_tool_surface(srv):
    tools = srv.tools()
    assert [t["name"] for t in tools] == ["read", "probe", "edit", "make", "fonts"]
    for t in tools:
        assert "\n" not in t["description"] and len(t["description"]) < 700, t["name"]
        assert t["inputSchema"]["required"] or t["name"] == "fonts", t["name"]  # fonts lists everything when called without arguments
    assert sum(len(json.dumps(t, separators=(",", ":"))) for t in tools) < 3300  # was 3654 with docs, 3544 with license and without ImageMagick and fonts
    assert json.loads((ROOT / "tools.json").read_text())["tools"] == tools, "tools.json is stale: python3 mediactx.py --manifest > tools.json"


def test_license_moved_to_codemode(srv):
    """The license tool is gone; asking for it names where it went."""
    assert "license" not in [t["name"] for t in srv.tools()]
    t, err = srv.call("license", {"q": "MIT"})
    assert err and "adapters.license" in t and "codemode" in t
    assert (ROOT / "moved-out/license/mx/license.py").exists() and not (ROOT / "mx/license.py").exists()


def test_docs_moved_to_codemode(srv):
    """The docs tool is gone like license; asking for it names the adapter and a call that works."""
    assert "docs" not in [t["name"] for t in srv.tools()]
    t, err = srv.call("docs", {"lib": "tokio", "q": "spawn a task"})
    assert err and "adapters.context7" in t and "codemode" in t and "adapters.context7.docs(" in t
    assert (ROOT / "moved-out/docs/mx/docs.py").exists() and not (ROOT / "mx/docs.py").exists()


def test_errors_say_the_fix(srv):
    t, err = srv.call("read", {})
    assert err and "pass `source`" in t and "{" in t
    t, err = srv.call("probe", {"source": "/nope/x.png"})
    assert err and "no file /nope/x.png" in t
    t, err = srv.call("nothing", {})
    assert err and "tools: read, probe" in t
    t, err = srv.call("edit", {"source": "/nope/x.png", "do": "gray"})
    assert err and "no file /nope/x.png" in t


def test_aliases_work(srv, tmp_path):
    f = tmp_path / "a.md"
    f.write_text("# Title\n\nbody\n")
    for key in ("path", "url", "file", "input", "src"):
        t, err = srv.call("read", {key: str(f)})
        assert not err and "# Title" in t, key


# ---- read ------------------------------------------------------------------------------------

def test_read_file_cut_and_out(srv, tmp_path):
    f = tmp_path / "big.md"
    f.write_text("# Big\n\n" + "line of text\n" * 3000)
    t, err = srv.call("read", {"source": str(f), "max": 2000})
    assert not err and len(t) < 2600 and "chars cut; whole text in" in t and t.startswith("# Big")
    o = tmp_path / "o.md"
    t, err = srv.call("read", {"source": str(f), "out": str(o)})
    assert t.startswith(f"wrote {o}") and o.stat().st_size > 30000
    h = tmp_path / "p.html"
    h.write_text("<html><body><h1>Hello</h1><p>World <b>bold</b></p></body></html>")
    t, err = srv.call("read", {"source": str(h)})
    assert not err and "# Hello" in t and "**bold**" in t


def test_read_errors(srv, tmp_path):
    t, err = srv.call("read", {"source": "ftp://x/y"})
    assert err and "https" in t
    t, err = srv.call("read", {"source": str(tmp_path)})
    assert err and "folder" in t


def test_read_pdf_and_docx(srv, tmp_path):
    objs = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 100] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
            None, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"]
    stream = "BT /F1 18 Tf 20 50 Td (Hello PDF world) Tj ET"
    objs[3] = f"<< /Length {len(stream)} >>\nstream\n{stream}\nendstream"
    body, offs = "%PDF-1.4\n", []
    for i, o in enumerate(objs, 1):
        offs.append(len(body))
        body += f"{i} 0 obj\n{o}\nendobj\n"
    x = len(body)
    body += f"xref\n0 {len(objs) + 1}\n0000000000 65535 f \n" + "".join(f"{o:010} 00000 n \n" for o in offs) + f"trailer\n<< /Size {len(objs) + 1} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n"
    pdf = tmp_path / "h.pdf"
    pdf.write_bytes(body.encode())
    t, err = srv.call("read", {"source": str(pdf)})
    assert not err and "Hello PDF world" in t, t
    import zipfile

    docx = tmp_path / "h.docx"
    with zipfile.ZipFile(docx, "w") as z:
        z.writestr("[Content_Types].xml", '<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>')
        z.writestr("_rels/.rels", '<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>')
        z.writestr("word/document.xml", '<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello docx world</w:t></w:r></w:p></w:body></w:document>')
    t, err = srv.call("read", {"source": str(docx)})
    assert not err and "Hello docx world" in t, t


FAKE_YTDLP = '''#!/usr/bin/env python3
import json, sys, pathlib
a = sys.argv[1:]
if "--dump-single-json" in a:
    print(json.dumps({"title": "T", "uploader": "U", "webpage_url": "https://www.youtube.com/watch?v=x", "upload_date": "20261201", "duration": 125.0, "description": "d",
                      "chapters": [{"start_time": 0.0, "title": "Intro"}, {"start_time": 60.0, "title": "Part two"}]}))
else:
    o = a[a.index("-o") + 1].replace("%(id)s", "x").replace("%(ext)s", "en.vtt")
    pathlib.Path(o).write_text("WEBVTT\\n\\n00:00:01.000 --> 00:00:03.000 align:start\\nhello <c>and</c> welcome\\n\\n00:00:03.000 --> 00:00:05.000\\nhello and welcome\\nto the &amp; show\\n\\n00:01:10.500 --> 00:01:12.000\\nsecond part\\n")
'''


def test_read_video_through_fake_ytdlp(tmp_path):
    fake = tmp_path / "yt-dlp"
    fake.write_text(FAKE_YTDLP)
    fake.chmod(0o755)
    c = Client([UV, "run", "-q", "--script", str(ROOT / "mediactx.py")], env(tmp_path, MXP_YTDLP=str(fake)))
    t, err = c.call("read", {"source": "https://www.youtube.com/watch?v=x", "lang": "en"})
    c.close()
    assert not err
    assert "date: 2026-12-01" in t and "duration: 2:05" in t
    assert "### [0:00] Intro\n\nhello and welcome to the & show" in t, t
    assert "### [1:00] Part two\n\nsecond part" in t


def test_vtt_parser():
    sys.path.insert(0, str(ROOT))
    from mx import read

    v = "WEBVTT\n\n00:00:01.000 --> 00:00:03.000 align:start\nhello <c>and</c> welcome\n\n00:00:03.000 --> 00:00:05.000\nhello and welcome\nto the &amp; show\n\n00:01:10.500 --> 00:01:12.000\nsecond part\n"
    assert read.parse_vtt(v) == [(1.0, "hello and welcome"), (3.0, "to the & show"), (70.5, "second part")]
    m = read.markdown({"title": "T"}, read.parse_vtt(v), "")
    assert "**[0:01]** hello and welcome to the & show" in m and "**[1:10]** second part" in m


# ---- media -----------------------------------------------------------------------------------

@pytest.mark.skipif(not have("ffmpeg"), reason="ffmpeg")
def test_image_probe_edit(srv, tmp_path):
    png = tmp_path / "i.png"
    subprocess.run(["ffmpeg", "-y", "-v", "error", "-f", "lavfi", "-i", "testsrc=size=320x240", "-frames:v", "1", str(png)], check=True)
    t, _ = srv.call("probe", {"source": str(png)})
    assert t.startswith("kind=image format=PNG size=320x240 mode=")
    o = tmp_path / "o.jpg"
    t, err = srv.call("edit", {"source": str(png), "do": "resize 160x; gray; quality 70", "out": str(o)})
    assert not err and "size=160x120" in t and o.exists()
    t, _ = srv.call("edit", {"source": str(png), "do": "fit 100x100; rotate 90; flip h; blur 1; bright 1.2; contrast 1.1; sharpen; crop 0,0,50,40"})
    assert "size=50x40" in t and "out=" in t
    t, _ = srv.call("edit", {"source": str(png), "do": "resize 50%"})
    assert "size=160x120" in t
    t, err = srv.call("edit", {"source": str(png), "do": "resise 10"})
    assert err and "did you mean 'resize'" in t and "Example" in t
    t, err = srv.call("edit", {"source": str(png), "do": "crop 1,2"})
    assert err and "needs 4 number" in t
    t, err = srv.call("edit", {"source": str(png)})
    assert err and "pass `do`" in t
    w = tmp_path / "w.webp"
    t, err = srv.call("edit", {"source": str(png), "out": str(w)})  # no do + out = convert
    assert not err and w.exists()


@pytest.mark.skipif(not have("ffmpeg"), reason="ffmpeg")
def test_video_probe_edit_frames(srv, tmp_path):
    mp4 = tmp_path / "v.mp4"
    subprocess.run(["ffmpeg", "-y", "-v", "error", "-f", "lavfi", "-i", "testsrc=size=320x240:rate=10", "-f", "lavfi", "-i", "sine=duration=6", "-t", "6", "-pix_fmt", "yuv420p", str(mp4)], check=True)
    t, _ = srv.call("probe", {"source": str(mp4)})
    assert t.startswith("kind=video") and "duration=6." in t and "video h264 320x240 10fps" in t and "audio " in t
    o = tmp_path / "c.mp4"
    t, err = srv.call("edit", {"source": str(mp4), "do": "cut 1-3; scale 160; fps 5; mute", "out": str(o)})
    assert not err and o.exists(), t
    t, _ = srv.call("probe", {"source": str(o)})
    assert "160x" in t and "audio" not in t and "duration=2." in t
    a = tmp_path / "a.mp3"
    t, err = srv.call("edit", {"source": str(mp4), "do": "audio", "out": str(a)})
    assert not err and a.exists()
    t, err = srv.call("edit", {"source": str(mp4), "do": "frames 2 3 100", "out": str(tmp_path / "fr")})
    assert not err and "frames=3" in t and len(list((tmp_path / "fr").glob("*.jpg"))) == 3


@pytest.mark.skipif(not have("openscad"), reason="openscad")
def test_make_scad_probe_edit_mesh(srv, tmp_path):
    box = tmp_path / "box.stl"
    t, err = srv.call("make", {"source": "cube([10,20,5]);", "out": str(box)})
    assert not err and t.startswith(f"out={box}") and "watertight=yes volume=1000" in t, t
    t, _ = srv.call("probe", {"source": str(box)})
    assert "kind=mesh vertices=8 faces=12" in t and "watertight=yes" in t and "volume=1000" in t
    o = tmp_path / "big.stl"
    t, err = srv.call("edit", {"source": str(box), "do": "scale 2; center; rotate z 90; fill_holes", "out": str(o)})
    assert not err and "volume=8000" in t and "bounds=[-20.0,-10.0,-5.0]" in t, t
    t, _ = srv.call("edit", {"source": str(box), "do": "flip_normals", "out": str(tmp_path / "inv.stl")})
    assert "volume=-1000" in t, t  # inside out: the volume turns negative, which is how a model sees it
    t, err = srv.call("make", {"source": "cube(w);", "defs": {"w": 3}, "out": str(tmp_path / "w.stl")})
    assert not err and "volume=27" in t
    t, err = srv.call("make", {"source": "cube(;"})
    assert err and "openscad exit" in t
    scad = tmp_path / "p.scad"
    scad.write_text("sphere(5, $fn=16);")
    t, err = srv.call("make", {"source": str(scad)})
    assert not err and "out=" in t


@pytest.mark.skipif(not have("fc-match"), reason="fc-match")
def test_font_probe_subset(srv, tmp_path):
    ttf = subprocess.run(["fc-match", "-f", "%{file}", "monospace:fontformat=TrueType"], capture_output=True, text=True).stdout
    if not ttf.endswith(".ttf"):
        pytest.skip("no TrueType font found")
    t, _ = srv.call("probe", {"source": ttf})
    assert t.startswith("kind=font family=") and " license=" in t
    o = tmp_path / "s.woff2"
    t, err = srv.call("edit", {"source": ttf, "do": "subset Hello 123", "out": str(o)})
    assert not err and o.exists() and o.stat().st_size < Path(ttf).stat().st_size, t
