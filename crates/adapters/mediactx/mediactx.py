# /// script
# requires-python = "==3.11.*"
# dependencies = ["mcp", "pillow", "av", "trimesh", "fonttools"]
# ///
"""mediactx: one MCP server for images, video, audio, meshes, fonts, OpenSCAD and Blender.

Every tool takes a whole pipeline (a list of steps) so an agent does one call, not a loop of them.
Run: uv run --script mediactx.py (MXP starts it that way). bpy is not in the dependencies above:
the `blender` tool fetches it on first use into uv's cache (a few hundred MB) and runs the code in a child.
Libraries are imported inside the tools, so each loads on first use. Python 3.15 `lazy import` was tried and does
not work yet: cryptography (a dependency of mcp) fails to load on 3.15.0b3. Move the imports to the top as `lazy import` when it does.
Output goes to $MXP_MEDIA_DIR (default ~/.local/share/mxp/media) unless `out` is given.
"""
import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path

from mcp.server import MCPServer
from mcp.server.mcpserver.exceptions import ToolError

mcp = MCPServer("mediactx")
OUT = Path(os.environ.get("MXP_MEDIA_DIR") or Path.home() / ".local/share/mxp/media")
MESH = {".stl", ".obj", ".ply", ".glb", ".gltf", ".off", ".3mf"}
FONT = {".ttf", ".otf", ".woff", ".woff2"}


def out_path(src: str, out: str | None, ext: str | None = None) -> Path:
    if out:
        p = Path(out).expanduser()
    else:
        OUT.mkdir(parents=True, exist_ok=True)
        s = Path(src)
        p = OUT / f"{s.stem}-{os.getpid()}{ext or s.suffix}"
    p.parent.mkdir(parents=True, exist_ok=True)
    return p


def run(cmd: list[str], timeout: int = 300) -> str:
    r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout)
    if r.returncode:
        raise ToolError(f"{cmd[0]} exit {r.returncode}: {(r.stderr or r.stdout).strip()[-600:]}")
    return (r.stdout + r.stderr).strip()


def need(name: str) -> str:
    p = shutil.which(name)
    if not p:
        raise ToolError(f"{name} is not installed")
    return p


def dump(x) -> str:
    return json.dumps(x, ensure_ascii=False, separators=(",", ":"), default=str)


@mcp.tool()
def probe(path: str) -> str:
    """What a media file is, in one line of JSON: image size/mode, audio/video streams and duration, mesh counts and bounds, font family and glyphs. Use before reading or converting anything."""
    p = Path(path).expanduser()
    if not p.is_file():
        raise ToolError(f"no file {p}")
    ext = p.suffix.lower()
    info: dict = {"path": str(p), "bytes": p.stat().st_size}
    if ext in FONT:
        from fontTools.ttLib import TTFont

        f = TTFont(str(p), lazy=True)
        n = f["name"]
        info |= {"kind": "font", "family": n.getDebugName(1), "style": n.getDebugName(2), "glyphs": len(f.getGlyphOrder())}
        return dump(info)
    if ext in MESH:
        info |= {"kind": "mesh"} | mesh_stats(load_mesh(str(p)))
        return dump(info)
    try:
        from PIL import Image

        with Image.open(p) as im:
            return dump(info | {"kind": "image", "format": im.format, "size": im.size, "mode": im.mode, "frames": getattr(im, "n_frames", 1)})
    except Exception:
        pass
    import av

    with av.open(str(p)) as c:
        streams = []
        for s in c.streams:
            d = {"type": s.type, "codec": s.codec_context.name}
            if s.type == "video":
                d |= {"size": [s.codec_context.width, s.codec_context.height], "fps": float(s.average_rate or 0)}
            if s.type == "audio":
                d |= {"rate": s.codec_context.sample_rate, "channels": s.codec_context.channels}
            streams.append(d)
        dur = c.duration / 1_000_000 if c.duration else None
        return dump(info | {"kind": "av", "format": c.format.name, "duration_s": dur, "streams": streams})


@mcp.tool()
def image(src: str, steps: list[dict], out: str | None = None, quality: int = 90) -> str:
    """Edit an image with a list of steps, applied in order, one call. Steps: {op:resize,w,h} (one side keeps aspect), {op:fit,w,h} (shrink inside the box), {op:crop,box:[l,t,r,b]}, {op:rotate,deg}, {op:flip,axis:h|v}, {op:gray}, {op:blur,r}, {op:sharpen}, {op:bright,f}, {op:contrast,f}, {op:mode,mode:RGB|RGBA|L}. The format follows the extension of `out`."""
    from PIL import Image, ImageEnhance, ImageFilter, ImageOps

    im = Image.open(Path(src).expanduser())
    im.load()
    for s in steps:
        op = s.get("op")
        if op == "resize":
            w, h = s.get("w"), s.get("h")
            if not (w or h):
                raise ToolError("resize needs w or h")
            w = w or round(im.width * h / im.height)
            h = h or round(im.height * w / im.width)
            im = im.resize((int(w), int(h)), Image.LANCZOS)
        elif op == "fit":
            im = ImageOps.contain(im, (int(s["w"]), int(s["h"])), Image.LANCZOS)
        elif op == "crop":
            im = im.crop(tuple(int(v) for v in s["box"]))
        elif op == "rotate":
            im = im.rotate(float(s["deg"]), expand=True)
        elif op == "flip":
            im = ImageOps.mirror(im) if s.get("axis", "h") == "h" else ImageOps.flip(im)
        elif op == "gray":
            im = ImageOps.grayscale(im)
        elif op == "blur":
            im = im.filter(ImageFilter.GaussianBlur(float(s.get("r", 2))))
        elif op == "sharpen":
            im = im.filter(ImageFilter.SHARPEN)
        elif op == "bright":
            im = ImageEnhance.Brightness(im).enhance(float(s["f"]))
        elif op == "contrast":
            im = ImageEnhance.Contrast(im).enhance(float(s["f"]))
        elif op == "mode":
            im = im.convert(s["mode"])
        else:
            raise ToolError(f"unknown image op {op!r}")
    p = out_path(src, out)
    if p.suffix.lower() in {".jpg", ".jpeg"} and im.mode not in ("RGB", "L"):
        im = im.convert("RGB")
    im.save(p, quality=quality)
    return dump({"out": str(p), "size": im.size, "bytes": p.stat().st_size})


@mcp.tool()
def video(src: str, out: str | None = None, start: float | None = None, end: float | None = None, scale: str | None = None, fps: float | None = None, speed: float | None = None, mute: bool = False, audio_only: bool = False, crf: int = 23) -> str:
    """Cut, scale, change fps or speed, drop or keep only audio, in one ffmpeg run. `out` extension picks the container (mp4, webm, gif, mp3, wav, ...). scale is ffmpeg's: "640:-2". Times in seconds."""
    ff = need("ffmpeg")
    p = out_path(src, out, ".mp4")
    cmd = [ff, "-y", "-v", "error"]
    if start is not None:
        cmd += ["-ss", str(start)]
    if end is not None:
        cmd += ["-to", str(end)]
    cmd += ["-i", str(Path(src).expanduser())]
    vf = []
    if scale:
        vf.append(f"scale={scale}")
    if fps:
        vf.append(f"fps={fps}")
    if speed:
        vf.append(f"setpts=PTS/{speed}")
    if audio_only or p.suffix.lower() in {".mp3", ".wav", ".flac", ".ogg", ".m4a", ".opus"}:
        cmd += ["-vn"]
    elif vf:
        cmd += ["-vf", ",".join(vf)]
    if mute:
        cmd += ["-an"]
    elif speed:
        cmd += ["-af", f"atempo={speed}"]
    if p.suffix.lower() in {".mp4", ".mkv", ".mov"}:
        cmd += ["-crf", str(crf)]
    cmd.append(str(p))
    run(cmd, 900)
    return dump({"out": str(p), "bytes": p.stat().st_size})


@mcp.tool()
def frames(src: str, every_s: float = 5.0, limit: int = 12, width: int = 640, out_dir: str | None = None) -> str:
    """Pull still frames out of a video (one every `every_s` seconds, at most `limit`), as JPEG files. Look at a video without watching it."""
    import av

    d = Path(out_dir).expanduser() if out_dir else OUT / f"{Path(src).stem}-frames-{os.getpid()}"
    d.mkdir(parents=True, exist_ok=True)
    files, nxt = [], 0.0
    with av.open(str(Path(src).expanduser())) as c:
        v = c.streams.video[0]
        for fr in c.decode(v):
            t = float(fr.pts * v.time_base) if fr.pts is not None else 0.0
            if t + 1e-6 < nxt:
                continue
            im = fr.to_image()
            im.thumbnail((width, width * 4))
            f = d / f"{len(files):03d}-{t:07.2f}s.jpg"
            im.save(f, quality=80)
            files.append(str(f))
            nxt = t + every_s
            if len(files) >= limit:
                break
    return dump({"dir": str(d), "frames": files})


def load_mesh(src: str):
    import trimesh

    try:
        return trimesh.load(src, force="mesh")
    except Exception:
        asm = shutil.which("assimp")
        if not asm:
            raise
        tmp = Path(tempfile.mkdtemp(prefix="mediactx-")) / "m.obj"
        run([asm, "export", src, str(tmp)], 120)
        return trimesh.load(str(tmp), force="mesh")


def mesh_stats(m) -> dict:
    return {"vertices": len(m.vertices), "faces": len(m.faces), "bounds": [[round(float(x), 4) for x in r] for r in m.bounds], "watertight": bool(m.is_watertight), "volume": round(float(m.volume), 4) if m.is_watertight else None}


@mcp.tool()
def mesh(src: str, ops: list[dict] | None = None, out: str | None = None) -> str:
    """Load a 3D mesh (STL, OBJ, PLY, GLB/GLTF, OFF, 3MF; anything else through the assimp CLI), apply ops in order, optionally export to the extension of `out`. Ops: {op:scale,f}, {op:center}, {op:rotate,axis:x|y|z,deg}, {op:flip_normals}, {op:fill_holes}. Always returns counts, bounds, watertightness, volume."""
    import numpy as np
    import trimesh

    m = load_mesh(str(Path(src).expanduser()))
    for s in ops or []:
        op = s.get("op")
        if op == "scale":
            m.apply_scale(float(s["f"]))
        elif op == "center":
            m.apply_translation(-m.bounds.mean(axis=0))
        elif op == "rotate":
            ax = {"x": [1, 0, 0], "y": [0, 1, 0], "z": [0, 0, 1]}[s["axis"]]
            m.apply_transform(trimesh.transformations.rotation_matrix(np.radians(float(s["deg"])), ax))
        elif op == "flip_normals":
            m.invert()
        elif op == "fill_holes":
            m.fill_holes()
        else:
            raise ToolError(f"unknown mesh op {op!r}")
    res = mesh_stats(m)
    if out:
        p = out_path(src, out)
        m.export(str(p))
        res["out"] = str(p)
    return dump(res)


@mcp.tool()
def font(path: str, subset_text: str | None = None, out: str | None = None) -> str:
    """Font facts (family, style, glyph count, whether it has the characters in `subset_text`), and with `out` a subset font that keeps only those characters (smaller file)."""
    from fontTools import subset
    from fontTools.ttLib import TTFont

    p = Path(path).expanduser()
    f = TTFont(str(p))
    cmap = f.getBestCmap() or {}
    res = {"family": f["name"].getDebugName(1), "style": f["name"].getDebugName(2), "glyphs": len(f.getGlyphOrder())}
    if subset_text:
        res["missing"] = sorted({c for c in subset_text if ord(c) not in cmap})
        if out:
            o = out_path(path, out)
            opt = subset.Options()
            sub = subset.Subsetter(opt)
            sub.populate(text=subset_text)
            sub.subset(f)
            f.save(str(o))
            res |= {"out": str(o), "bytes": o.stat().st_size}
    return dump(res)


@mcp.tool()
def scad(code: str, out: str | None = None, defs: dict | None = None, size: str = "800,600") -> str:
    """Render OpenSCAD code (or a path to a .scad file) with the openscad CLI. `out` extension picks the result: stl, 3mf, off, png (a picture, `size` w,h), svg, dxf. `defs` are -D parameters."""
    osc = need("openscad")
    d = Path(tempfile.mkdtemp(prefix="mediactx-"))
    f = Path(code).expanduser() if "\n" not in code and code.endswith(".scad") and Path(code).expanduser().is_file() else d / "in.scad"
    if f == d / "in.scad":
        f.write_text(code)
    p = out_path(str(f), out, ".stl")
    cmd = [osc, "-o", str(p)]
    for k, v in (defs or {}).items():
        cmd += ["-D", f"{k}={json.dumps(v)}"]
    if p.suffix.lower() == ".png":
        cmd += [f"--imgsize={size}", "--autocenter", "--viewall"]
    run(cmd + [str(f)], 300)
    return dump({"out": str(p), "bytes": p.stat().st_size})


@mcp.tool()
def blender(code: str, timeout_s: int = 600) -> str:
    """Run Python with the full bpy API in a headless Blender, in a child process (not your open Blender). `import bpy` is already done; start from a clean scene with bpy.ops.wm.read_factory_settings(use_empty=True). Write results to files and print their paths. The first call downloads bpy (a few hundred MB, cached by uv). Returns the script's output."""
    d = Path(tempfile.mkdtemp(prefix="mediactx-"))
    f = d / "job.py"
    f.write_text("import bpy\n" + code)
    uv = need("uv")
    r = subprocess.run([uv, "run", "-q", "--no-project", "--python", "3.11", "--with", "bpy", "python", str(f)], capture_output=True, text=True, timeout=max(10, min(timeout_s, 3600)))
    if r.returncode:
        raise ToolError(f"bpy exit {r.returncode}: {(r.stderr or r.stdout).strip()[-1500:]}")
    return r.stdout.strip()[-4000:]


if __name__ == "__main__":
    mcp.run()
