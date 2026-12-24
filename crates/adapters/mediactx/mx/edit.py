"""edit: one tool for images, video/audio, 3D meshes and fonts. The kind comes from the extension of `source`; `do` is a short
list of steps joined by `;` (for example `resize 800x; gray; quality 80`). Pillow, ffmpeg, PyAV, trimesh and fontTools are
imported only by the kind that needs them. Images go through Pillow; svg, heic, avif, jxl, psd, pdf, exr and the steps trim, pad,
tint, sheet and density go through ImageMagick (mx/im.py)."""
import difflib
import re
from pathlib import Path

from . import im as magick
from .common import Fail, kv, need_arg, need_bin, out_path, run as sh, src_file, sub_dir
from .probe import AV, FONT, IM_IMAGE, IMAGE, MESH, PIL_IMAGE, mesh_facts, mesh_load

IM_STEPS = {"trim", "pad", "tint", "sheet", "density"}  # only ImageMagick has these
IM_OUT = IMAGE | {".pdf"}  # a pdf is read as its first page and written from an image

EX = '{"source":"photo.png","do":"resize 800x; gray"}'
VERBS = {
    "image": "resize 800x|x600|800x600|50%, fit WxH, crop L,T,R,B, rotate DEG, flip h|v, gray, blur R, sharpen, bright F, contrast F, quality N, trim [FUZZ%], pad WxH [COLOR], tint COLOR [PCT], sheet COLS [CELL], density DPI, convert",
    "video": "cut 10-30, scale 640, fps N, speed F, mute, audio, crf N, frames 5, convert",
    "mesh": "scale F, center, rotate x|y|z DEG, flip_normals, fill_holes, convert",
    "font": "subset TEXT, convert",
}


def kind_of(p: Path) -> str:
    e = p.suffix.lower()
    for k, s in (("image", IM_OUT), ("video", AV), ("mesh", MESH), ("font", FONT)):
        if e in s:
            return k
    raise Fail(f"cannot tell what {p.name} is from its extension. Works: image {' '.join(sorted(IM_OUT))}; video/audio {' '.join(sorted(AV))}; mesh {' '.join(sorted(MESH))}; font {' '.join(sorted(FONT))}")


def steps(do: str, kind: str) -> list[tuple[str, str]]:
    out = []
    names = [v.split()[0].rstrip(",") for v in VERBS[kind].replace("|", " ").split(", ")]
    for raw in re.split(r"[;\n]+", do):
        raw = raw.strip()
        if not raw:
            continue
        v, _, arg = raw.partition(" ")
        v = v.lower().replace("-", "_")
        if v not in names:
            near = difflib.get_close_matches(v, names, 1)
            raise Fail(f"unknown {kind} step {v!r}" + (f"; did you mean {near[0]!r}?" if near else "") + f". {kind} steps: {VERBS[kind]}. Example: {{\"do\":\"{EXD[kind]}\"}}")
        out.append((v, arg.strip()))
    return out


EXD = {"image": "resize 800x; gray", "video": "cut 10-30; scale 640", "mesh": "scale 0.1; center", "font": "subset Hello world"}


def nums(arg: str, n: int, verb: str, kind: str) -> list[float]:
    try:
        v = [float(x) for x in re.split(r"[\s,x×*]+", arg.strip()) if x]
    except ValueError:
        v = []
    if len(v) < n:
        raise Fail(f"{kind} step `{verb}` needs {n} number(s), got {arg!r}. Example: `{verb} {'800x600' if n == 2 else '90'}`")
    return v


def dims(arg: str, verb: str):
    """`800x600`, `800x`, `x600`, `800`, `50%` to (w, h, pct)."""
    a = arg.strip().lower().replace(" ", "")
    if a.endswith("%"):
        return None, None, float(a[:-1]) / 100
    m = re.fullmatch(r"(\d*\.?\d*)[x×*,]?(\d*\.?\d*)", a)
    if not m or not (m[1] or m[2]):
        raise Fail(f"`{verb}` needs a size like 800x600, 800x (width only), x600 (height only) or 50%; got {arg!r}")
    w, h = m[1], m[2]
    if not re.search(r"[x×*,]", a):
        h = ""
    return (int(float(w)) if w else None), (int(float(h)) if h else None), None


def run(a: dict) -> str:
    src = need_arg(a, "source", EX)
    skip = tuple(AV | MESH | FONT)  # names that never reach magick may hold : [ ] %
    magick.guard(src, "source", skip)
    if a.get("out"):
        magick.guard(str(a["out"]), "out", skip)
    p = src_file(src)
    kind = kind_of(p)
    do = str(a.get("do") or ("convert" if a.get("out") else "")).strip()
    if not do:
        raise Fail(f"pass `do`, the steps. {kind} steps: {VERBS[kind]}. Example: {{\"source\":\"{p.name}\",\"do\":\"{EXD[kind]}\"}}")
    st = steps(do, kind)
    return {"image": image, "video": video, "mesh": mesh, "font": font}[kind](p, st, a.get("out"), do)


def image(p: Path, st, out, do: str) -> str:
    ext = p.suffix.lower()
    oext = Path(str(out)).suffix.lower() if out else (".jpg" if ext in (".heic", ".heif") else ".png" if ext not in PIL_IMAGE else ext)
    if oext not in IM_OUT:
        raise Fail(f"cannot write {oext or 'a file without extension'}; out can end in {' '.join(sorted(IM_OUT))}")
    if ext not in PIL_IMAGE or oext not in PIL_IMAGE or any(v in IM_STEPS for v, _ in st):
        o = out_path(str(p), out, oext, do)
        magick.convert(p, st, o, dims)
        try:  # the size of what was written, when Pillow can read it (it cannot read avif or jxl)
            from PIL import Image

            with Image.open(o) as r:
                size = f"{r.width}x{r.height}"
        except Exception:
            size = None
        return kv(out=o, size=size, bytes=o.stat().st_size, via="imagemagick")
    return pillow(p, st, out, do)


def pillow(p: Path, st, out, do: str) -> str:
    from PIL import Image, ImageEnhance, ImageFilter, ImageOps

    im = Image.open(p)
    im.load()
    if im.mode in ("P", "1") and any(v in ("bright", "contrast", "blur", "sharpen") for v, _ in st):
        im = im.convert("RGBA" if "transparency" in im.info else "RGB")  # these filters refuse palette pictures ("image has wrong mode")
    quality = 90
    for v, arg in st:
        if v == "resize":
            w, h, pct = dims(arg, v)
            if pct:
                w, h = round(im.width * pct), round(im.height * pct)
            w = w or round(im.width * h / im.height)
            h = h or round(im.height * w / im.width)
            im = im.resize((max(1, w), max(1, h)), Image.LANCZOS)
        elif v == "fit":
            w, h, pct = dims(arg, v)
            im = ImageOps.contain(im, (w or 10**6, h or 10**6), Image.LANCZOS)
        elif v == "crop":
            b = nums(arg, 4, v, "image")
            im = im.crop(tuple(int(x) for x in b[:4]))
        elif v == "rotate":
            im = im.rotate(nums(arg, 1, v, "image")[0], expand=True)
        elif v == "flip":
            im = ImageOps.flip(im) if arg.lower().startswith("v") else ImageOps.mirror(im)
        elif v == "gray":
            im = ImageOps.grayscale(im)
        elif v == "blur":
            im = im.filter(ImageFilter.GaussianBlur(nums(arg or "2", 1, v, "image")[0]))
        elif v == "sharpen":
            im = im.filter(ImageFilter.SHARPEN)
        elif v == "bright":
            im = ImageEnhance.Brightness(im).enhance(nums(arg, 1, v, "image")[0])
        elif v == "contrast":
            im = ImageEnhance.Contrast(im).enhance(nums(arg, 1, v, "image")[0])
        elif v == "quality":
            quality = int(nums(arg, 1, v, "image")[0])
    o = out_path(str(p), out, p.suffix, do)
    if o.suffix.lower() in (".jpg", ".jpeg") and im.mode not in ("RGB", "L"):
        im = im.convert("RGB")
    im.save(o, quality=quality)
    return kv(out=o, size=f"{im.width}x{im.height}", bytes=o.stat().st_size)


def clock(s: str) -> float:
    t = 0.0
    for part in s.strip().split(":"):
        t = t * 60 + float(part)
    return t


def video(p: Path, st, out, do: str) -> str:
    names = [v for v, _ in st]
    if "frames" in names:
        return frames(p, dict(st)["frames"], out)
    ff = need_bin("ffmpeg", "install ffmpeg with your package manager")
    o = out_path(str(p), out, ".mp4" if p.suffix.lower() not in (".mp3", ".wav", ".flac", ".ogg", ".m4a", ".opus") else p.suffix, do)
    pre, vf, af, post, crf = [], [], [], [], 23
    for v, arg in st:
        if v == "cut":
            a, _, b = arg.partition("-")
            if a.strip():
                pre += ["-ss", str(clock(a))]
            if b.strip():
                pre += ["-to", str(clock(b))]
            if not a.strip() and not b.strip():
                raise Fail("`cut` needs a range in seconds or mm:ss, e.g. `cut 10-30`, `cut 1:05-2:00`, `cut 10-` (to the end)")
        elif v == "scale":
            w, h, _ = dims(arg, v)
            vf.append(f"scale={w or -2}:{h or -2}")
        elif v == "fps":
            vf.append(f"fps={nums(arg, 1, v, 'video')[0]:g}")
        elif v == "speed":
            f = nums(arg, 1, v, "video")[0]
            vf.append(f"setpts=PTS/{f:g}")
            af.append(f"atempo={f:g}")
        elif v == "mute":
            post += ["-an"]
        elif v == "audio":
            post += ["-vn"]
        elif v == "crf":
            crf = int(nums(arg, 1, v, "video")[0])
    audio_only = "-vn" in post or o.suffix.lower() in (".mp3", ".wav", ".flac", ".ogg", ".m4a", ".opus")
    cmd = [ff, "-y", "-v", "error", *pre, "-i", str(p)]
    if audio_only:
        cmd += ["-vn"]
    elif vf:
        cmd += ["-vf", ",".join(vf)]
    if "-an" in post:
        cmd += ["-an"]
    elif af:
        cmd += ["-af", ",".join(af)]
    if o.suffix.lower() in (".mp4", ".mkv", ".mov"):
        cmd += ["-crf", str(crf)]
    sh(cmd + [str(o)], 900)
    return kv(out=o, bytes=o.stat().st_size)


def frames(p: Path, arg: str, out) -> str:
    import av

    n = [float(x) for x in arg.replace(",", " ").split()] if arg.strip() else []
    every, limit, width = (n + [5, 12, 640][len(n):])[:3]
    d = Path(out).expanduser() if out else sub_dir("out") / f"{p.stem}-frames"
    d.mkdir(parents=True, exist_ok=True)
    names, nxt = [], 0.0
    with av.open(str(p)) as c:
        if not c.streams.video:
            raise Fail(f"{p.name} has no video stream; frames works on video files")
        v = c.streams.video[0]
        for fr in c.decode(v):
            t = float(fr.pts * v.time_base) if fr.pts is not None else 0.0
            if t + 1e-6 < nxt:
                continue
            im = fr.to_image()
            im.thumbnail((int(width), int(width) * 4))
            name = f"{len(names):03d}-{t:07.2f}s.jpg"
            im.save(d / name, quality=80)
            names.append(name)
            nxt = t + every
            if len(names) >= int(limit):
                break
    return f"dir={d} frames={len(names)}\n" + " ".join(names)


def mesh(p: Path, st, out, do: str) -> str:
    import numpy as np
    import trimesh

    m = mesh_load(str(p))
    for v, arg in st:
        if v == "scale":
            m.apply_scale(nums(arg, 1, v, "mesh")[0])
        elif v == "center":
            m.apply_translation(-m.bounds.mean(axis=0))
        elif v == "rotate":
            ax, _, deg = arg.strip().partition(" ")
            if ax.lower() not in ("x", "y", "z"):
                raise Fail(f"mesh step `rotate` needs an axis and degrees, e.g. `rotate z 90`; got {arg!r}")
            m.apply_transform(trimesh.transformations.rotation_matrix(np.radians(nums(deg, 1, v, "mesh")[0]), {"x": [1, 0, 0], "y": [0, 1, 0], "z": [0, 0, 1]}[ax.lower()]))
        elif v == "flip_normals":
            m.invert()
        elif v == "fill_holes":
            m.fill_holes()
    res = mesh_facts(m)
    o = out_path(str(p), out, p.suffix, do)
    m.export(str(o))
    return f"out={o} {res}"


def font(p: Path, st, out, do: str) -> str:
    from fontTools import subset
    from fontTools.ttLib import TTFont

    f = TTFont(str(p))
    cmap = f.getBestCmap() or {}
    info = {"family": f["name"].getDebugName(1), "glyphs": len(f.getGlyphOrder())}
    text = next((arg for v, arg in st if v == "subset"), None)
    if text is not None:
        if not text:
            raise Fail("font step `subset` needs the characters to keep, e.g. `subset Hello world 0123456789`")
        info["missing"] = "".join(sorted({c for c in text if ord(c) not in cmap})) or None
        s = subset.Subsetter(subset.Options())
        s.populate(text=text)
        s.subset(f)
    if text is None and not out:
        return kv(**info)
    o = out_path(str(p), out, p.suffix, do)
    if o.suffix.lower() in (".woff", ".woff2"):
        f.flavor = o.suffix.lower()[1:]
    try:
        f.save(str(o))
    except Exception as e:
        raise Fail(f"could not write {o.name}: {e}")
    return kv(**info, out=o, bytes=o.stat().st_size)
