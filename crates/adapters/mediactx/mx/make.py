"""make: build a 3D part from code. OpenSCAD (the openscad program) by default; code that uses bpy runs in a headless Blender in
a child process (bpy is fetched by uv into its cache on the first call, a few hundred MB, never into your open Blender)."""
import json
import re
import tempfile
from pathlib import Path

from .common import Fail, need_arg, need_bin, out_path, run as sh

EX = '{"source":"cube([10,20,5]);","out":"box.stl"}'


def run(a: dict) -> str:
    src = need_arg(a, "source", EX)
    f = None
    if "\n" not in src and len(src) < 4096 and Path(src).expanduser().suffix.lower() in (".scad", ".py"):
        f = Path(src).expanduser()
        if not f.is_file():
            raise Fail(f"no file {f}. Pass the code itself as `source`, or the full path of an existing .scad/.py file")
    code = f.read_text() if f else src
    is_py = (f.suffix.lower() == ".py") if f else bool(re.search(r"\bbpy\b|^\s*import\s+\w|^\s*from\s+\w+\s+import", code, re.M))
    return blender(code, f, a.get("out")) if is_py else scad(code, f, a)


def scad(code: str, f: Path | None, a: dict) -> str:
    osc = need_bin("openscad", "install OpenSCAD with your package manager")
    d = Path(tempfile.mkdtemp(prefix="mediactx-"))
    if f is None:
        f = d / "in.scad"
        f.write_text(code)
    out = a.get("out")
    o = out_path("part" if f.parent == d else str(f), out, ".stl", code)
    cmd = [osc, "-o", str(o)]
    for k, v in (a.get("defs") or {}).items():
        cmd += ["-D", f"{k}={json.dumps(v)}"]
    if o.suffix.lower() == ".png":
        size = str(a.get("size") or "800x600").lower().replace("x", ",")
        cmd += [f"--imgsize={size}", "--autocenter", "--viewall"]
    sh(cmd + [str(f)], 300)
    res = f"out={o} bytes={o.stat().st_size}"
    if o.suffix.lower() in (".stl", ".3mf", ".off"):  # the check a model would ask for next, in the same reply
        try:
            from .probe import mesh_facts, mesh_load

            res += " " + mesh_facts(mesh_load(str(o)))
        except Exception:
            pass
    return res


def blender(code: str, f: Path | None, out) -> str:
    uv = need_bin("uv", "install uv from https://docs.astral.sh/uv/")
    d = Path(tempfile.mkdtemp(prefix="mediactx-"))
    o = out_path(str(f or d / "scene"), out, ".blend", code) if out else None
    job = d / "job.py"
    job.write_text("import bpy\n" + (f"OUT = {str(o)!r}\n" if o else "") + code)
    r = sh([uv, "run", "-q", "--no-project", "--python", "3.11", "--with", "bpy", "python", str(job)], 900)
    return (r.strip()[-4000:] or "done, the script printed nothing") + (f"\nOUT={o}" if o else "")
