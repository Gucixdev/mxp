"""probe: what a local file is, in one line plus one line per stream. Each library is imported only for the kind it reads."""
from pathlib import Path

from .common import Fail, kv, need_arg, src_file

FONT = {".ttf", ".otf", ".woff", ".woff2"}
MESH = {".stl", ".obj", ".ply", ".glb", ".gltf", ".off", ".3mf"}
PIL_IMAGE = {".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".tif", ".tiff", ".ico"}  # Pillow reads and writes these
IM_IMAGE = {".svg", ".svgz", ".heic", ".heif", ".avif", ".jxl", ".psd", ".psb", ".exr", ".xcf", ".tga", ".dds", ".jp2"}  # only through ImageMagick
IMAGE = PIL_IMAGE | IM_IMAGE
AV = {".mp4", ".mkv", ".mov", ".webm", ".avi", ".mp3", ".wav", ".flac", ".ogg", ".m4a", ".opus", ".aac"}
DOC = {".pdf", ".docx", ".pptx", ".xlsx", ".xls", ".html", ".htm", ".csv", ".json", ".xml", ".epub", ".zip", ".md", ".txt", ".msg"}
EX = '{"source":"photo.png"}'


def mesh_load(src: str):
    import shutil
    import tempfile

    import trimesh

    from .common import run

    try:
        return trimesh.load(src, force="mesh")
    except Exception:
        asm = shutil.which("assimp")
        if not asm:
            raise Fail(f"{Path(src).name}: cannot read this 3D format. Works: stl obj ply glb gltf off 3mf; others need the assimp program")
        tmp = Path(tempfile.mkdtemp(prefix="mediactx-")) / "m.obj"
        run([asm, "export", src, str(tmp)], 120)
        return trimesh.load(str(tmp), force="mesh")


def mesh_facts(m) -> str:
    b = [[round(float(x), 3) for x in r] for r in m.bounds]
    wt = bool(m.is_watertight)
    return kv(vertices=len(m.vertices), faces=len(m.faces), bounds=f"{b[0]}..{b[1]}".replace(" ", ""), watertight="yes" if wt else "no", volume=round(float(m.volume), 3) if wt else None)


def image_facts(p: Path):
    from PIL import Image

    with Image.open(p) as im:
        return f"kind=image format={im.format} size={im.width}x{im.height} mode={im.mode} frames={getattr(im, 'n_frames', 1)}"


def av_facts(p: Path) -> str:
    import av

    with av.open(str(p)) as c:
        rows = []
        for s in c.streams:
            cc = s.codec_context
            if s.type == "video":
                rows.append(f"video {cc.name} {cc.width}x{cc.height} {float(s.average_rate or 0):.3g}fps")
            elif s.type == "audio":
                ch = getattr(cc, "channels", None) or getattr(getattr(cc, "layout", None), "nb_channels", "?")
                rows.append(f"audio {cc.name} {cc.sample_rate}Hz {ch}ch")
        dur = f"{c.duration / 1_000_000:.2f}s" if c.duration else "?"
        kind = "video" if any(r.startswith("video") for r in rows) else "audio"
        return f"kind={kind} format={c.format.name} duration={dur}\n" + "\n".join(rows)


def font_facts(p: Path) -> str:
    from fontTools.ttLib import TTFont

    from .fonts import classify

    f = TTFont(str(p), lazy=True)
    n = f["name"]
    lic = classify(n.getDebugName(1) or "", [n.getDebugName(13) or "", n.getDebugName(14) or "", n.getDebugName(0) or ""])[0]
    return kv(kind="font", family=n.getDebugName(1), style=n.getDebugName(2), glyphs=len(f.getGlyphOrder()), license=lic)


def run(a: dict) -> str:
    from . import im

    src = need_arg(a, "source", EX)
    im.guard(src, "source", other_ok=tuple(AV | MESH | FONT))
    p = src_file(src)
    if p.is_dir():
        return f"kind=dir entries={sum(1 for _ in p.iterdir())}; probe takes one file, e.g. {{\"source\":\"{p}/<file>\"}}"
    ext = p.suffix.lower()
    size = p.stat().st_size
    try:
        if ext in FONT:
            r = font_facts(p)
        elif ext in MESH:
            r = "kind=mesh " + mesh_facts(mesh_load(str(p)))
        elif ext in PIL_IMAGE:
            r = image_facts(p)
        elif ext in IM_IMAGE:
            r = im.identify(p)
        elif ext in AV:
            r = av_facts(p)
        elif ext in DOC:
            r = f"kind=document; use read for its text, {{\"source\":\"{p}\"}}"
        else:
            try:
                r = image_facts(p)
            except Exception:
                try:
                    r = av_facts(p)
                except Exception:
                    r = "kind=unknown (not an image, audio, video, 3D mesh or font)"
    except Fail:
        raise
    except Exception as e:
        raise Fail(f"{p.name}: cannot read as {ext or 'this file'}: {type(e).__name__}: {str(e)[:200]}")
    first, _, rest = r.partition("\n")
    return f"{first} bytes={size}" + (f"\n{rest}" if rest else "")
