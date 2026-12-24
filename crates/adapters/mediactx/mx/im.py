"""ImageMagick backend of `edit` and `probe`, for the formats Pillow cannot read or write (svg heic avif jxl psd pdf exr xcf tga dds jp2)
and the steps only ImageMagick has (trim pad tint sheet density). Pillow stays the default where it can do the job.

User text never reaches the command line as an option or as a coder prefix:
- paths are checked by `guard`, made absolute, and given a coder prefix that this file picks from the extension (`SVG:/a/b.svg[0]`);
- steps are parsed into numbers and colour names matched by a regular expression, and the argument list is built from those;
- `env` puts mx/magick/policy.xml in front of the system policy: no msl, mvg, label, text, url, ephemeral and other coders that read
  or write what the caller names, plus resource limits. `-limit` options repeat the main limits on every call.
Docs read for the options used: -density -auto-orient -resize -crop +repage -rotate -flip -flop -colorspace -blur -sharpen -evaluate
-brightness-contrast -fuzz -trim -background -compose -gravity -extent -fill -tint -coalesce -thumbnail -strip -quality -limit, and
`magick montage` -tile -geometry (https://imagemagick.org/script/command-line-options.php, montage.php, identify.php)."""
import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path

from .common import Fail

HERE = Path(__file__).parent / "magick"
# extension -> ImageMagick coder name; the name is put in front of the path so the file type is never guessed from user text
CODER = {".png": "PNG", ".jpg": "JPEG", ".jpeg": "JPEG", ".gif": "GIF", ".webp": "WEBP", ".bmp": "BMP", ".tif": "TIFF", ".tiff": "TIFF", ".ico": "ICO",
         ".svg": "SVG", ".svgz": "SVGZ", ".heic": "HEIC", ".heif": "HEIC", ".avif": "AVIF", ".jxl": "JXL", ".psd": "PSD", ".psb": "PSB", ".pdf": "PDF",
         ".exr": "EXR", ".xcf": "XCF", ".tga": "TGA", ".dds": "DDS", ".jp2": "JP2"}
LIMITS = ["-limit", "memory", "1GiB", "-limit", "map", "2GiB", "-limit", "disk", "4GiB", "-limit", "time", "120", "-limit", "thread", "4"]
NO_MAGICK = ("ImageMagick is not installed (or MXP_MAGICK points nowhere). It is needed for svg heic avif jxl psd pdf exr xcf tga dds jp2 and the "
             "steps trim pad tint sheet density. Install the package `imagemagick` (Arch: pacman -S imagemagick; Debian and Ubuntu: apt install imagemagick; "
             "macOS: brew install imagemagick), or set MXP_MAGICK to the magick command")
COLOR = re.compile(r"none|[A-Za-z]{3,24}|#[0-9A-Fa-f]{3,8}")
_formats: dict | None = None


def command() -> str:
    c = os.environ.get("MXP_MAGICK") or "magick"
    p = c if os.sep in c else shutil.which(c)
    if not p or not os.access(p, os.X_OK):
        raise Fail(NO_MAGICK)
    return p


def env() -> dict:
    e = dict(os.environ)
    old = e.get("MAGICK_CONFIGURE_PATH")
    e["MAGICK_CONFIGURE_PATH"] = str(HERE) + (":" + old if old else "")
    return e


def guard(s: str, what: str, other_ok: tuple = ()) -> None:
    """Refuse a path that magick could read as something else than a file name. The first rule holds for every file, the second only
    for names that can reach magick (a video called `Take 1: [intro].mp4` is fine for ffmpeg, so `other_ok` extensions skip it)."""
    if not s or s[0] in "@-|" or any(ord(c) < 32 or ord(c) == 127 for c in s):
        raise Fail(f"refusing {what} {s[:60]!r}: a name that starts with @ - or | or holds a control character can be read as an option or a script. Pass a plain path such as /home/me/photo.png")
    if Path(s).suffix.lower() in other_ok:
        return
    bad = sorted({c for c in s if c in ':[]%*?{}'})
    if bad:
        raise Fail(f"refusing {what} {s[:60]!r}: ImageMagick reads {' '.join(bad)} in a name as a coder prefix (msl: url: label:), a page or frame range or a pattern. Rename the file or pass another path")


def abs_path(p) -> str:
    """Absolute, symlinks resolved, and checked again: the target may hold characters the link did not."""
    s = str(Path(p).expanduser().resolve())
    guard(s, "path")
    return s


def read_ref(p: Path, frames: str = "[0]") -> str:
    ext = p.suffix.lower()
    if ext not in CODER:
        raise Fail(f"ImageMagick backend does not read {ext or 'this file'}; it reads {' '.join(sorted(CODER))}")
    return f"{CODER[ext]}:{abs_path(p)}{frames}"


def write_ref(p: Path) -> str:
    ext = p.suffix.lower()
    if ext not in CODER:
        raise Fail(f"cannot write {ext or 'this file'} images; out can end in {' '.join(sorted(CODER))}")
    return f"{CODER[ext]}:{abs_path(p)}"


def formats() -> dict:
    """`magick -list format`: coder name -> mode such as `rw+`."""
    global _formats
    if _formats is None:
        r = subprocess.run([command(), "-list", "format"], capture_output=True, text=True, env=env(), stdin=subprocess.DEVNULL, timeout=60)
        _formats = {m[1].upper(): m[2] for m in (re.match(r"\s*([A-Za-z0-9_-]+)\*?\s+\S+\s+([r-][w-][+-])\s", l) for l in r.stdout.splitlines()) if m}
    return _formats


def can(ext: str, mode: str) -> bool:
    m = formats().get(CODER.get(ext, ""), "---")
    return mode in m


def need(ext: str, mode: str) -> None:
    command()
    if not can(ext, mode):
        have = sorted(e for e in CODER if can(e, mode))
        raise Fail(f"this ImageMagick cannot {'read' if mode == 'r' else 'write'} {ext} (its {CODER.get(ext)} coder or delegate is missing). It can {'read' if mode == 'r' else 'write'}: {' '.join(have)}")


def sh(args: list, timeout: int = 180) -> str:
    try:
        r = subprocess.run(args, capture_output=True, text=True, timeout=timeout, env=env(), stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        raise Fail(f"magick ran longer than {timeout} s and was stopped")
    if r.returncode:
        msg = (r.stderr or r.stdout).strip()
        if "gs" in msg.split() or "`gs" in msg or "ghostscript" in msg.lower():
            msg += ". PDF and PostScript need Ghostscript (the `gs` command): install the package `ghostscript`"
        raise Fail(f"magick exit {r.returncode}: {msg[-600:]}")
    return r.stdout.strip()


# ---- probe -----------------------------------------------------------------------------------

def identify(p: Path) -> str:
    """kind=image facts of one file through `magick identify -ping`; -ping reads the header only."""
    cmd = command()
    if p.suffix.lower() == ".pdf":
        need_gs()
    out = sh([cmd, "identify", *LIMITS, "-ping", "-format", "%m %w %h %[colorspace] %z\n", read_ref(p, "")], 60)
    rows = [l.split() for l in out.splitlines() if l.strip()]
    if not rows or len(rows[0]) < 3:
        raise Fail(f"{p.name}: magick identify gave no size ({out[:100]!r})")
    f = rows[0]
    return f"kind=image format={f[0]} size={f[1]}x{f[2]} mode={f[3] if len(f) > 3 else '?'} frames={len(rows)} via=imagemagick"


def need_gs() -> None:
    if not shutil.which("gs"):
        raise Fail("reading a PDF needs Ghostscript (the `gs` command), which is not installed. Install the package `ghostscript`, or use `read` for the text of the PDF")


# ---- edit ------------------------------------------------------------------------------------

def num(arg: str, lo: float, hi: float, verb: str, example: str) -> float:
    try:
        v = float(arg.strip().rstrip("%"))
    except ValueError:
        v = None
    if v is None or not lo <= v <= hi:
        raise Fail(f"image step `{verb}` needs a number from {lo:g} to {hi:g}, got {arg!r}. Example: `{example}`")
    return v


def geometry(w, h, bang: bool = False) -> str:
    return f"{w or ''}x{h or ''}" + ("!" if bang and w and h else "")


def ops(st: list, dims) -> tuple[list, list, str | None, tuple | None]:
    """Validated steps to (options after the file name, options before it, quality, sheet). The only text that is copied into an option
    is a number written back with `:g`, `str(int)`, or a colour that matched COLOR."""
    out, pre, quality, sheet = [], [], None, None
    for v, arg in st:
        if sheet:
            raise Fail("image step `sheet` must be the last step: it ends in one picture of all frames")
        if v == "resize":
            w, h, pct = dims(arg, v)
            out += ["-resize", f"{pct * 100:g}%" if pct else geometry(w, h, True)]
        elif v == "fit":
            w, h, _ = dims(arg, v)
            out += ["-resize", geometry(w, h)]
        elif v == "crop":
            n = re.fullmatch(r"\s*(\d+)[\s,]+(\d+)[\s,]+(\d+)[\s,]+(\d+)\s*", arg)
            if not n or int(n[3]) <= int(n[1]) or int(n[4]) <= int(n[2]):
                raise Fail(f"image step `crop` needs L,T,R,B with R > L and B > T, e.g. `crop 10,10,200,100`; got {arg!r}")
            l, t, r, b = (int(x) for x in n.groups())
            out += ["-crop", f"{r - l}x{b - t}+{l}+{t}", "+repage"]
        elif v == "rotate":
            out += ["-background", "none", "-rotate", f"{-num(arg, -360, 360, v, 'rotate 90'):g}"]  # Pillow turns counter-clockwise, ImageMagick clockwise
        elif v == "flip":
            out += ["-flip" if arg.strip().lower().startswith("v") else "-flop"]
        elif v == "gray":
            out += ["-colorspace", "Gray"]
        elif v == "blur":
            out += ["-blur", f"0x{num(arg or '2', 0, 100, v, 'blur 2'):g}"]
        elif v == "sharpen":
            out += ["-sharpen", "0x1"]
        elif v == "bright":
            out += ["-channel", "RGB", "-evaluate", "Multiply", f"{num(arg, 0, 20, v, 'bright 1.2'):g}", "+channel"]
        elif v == "contrast":
            out += ["-brightness-contrast", f"0x{max(-100, min(100, (num(arg, 0, 20, v, 'contrast 1.3') - 1) * 100)):g}"]
        elif v == "quality":
            quality = f"{int(num(arg, 1, 100, v, 'quality 80'))}"
        elif v == "density":
            pre = ["-density", f"{int(num(arg, 1, 2400, v, 'density 192'))}"]
        elif v == "trim":
            out += (["-fuzz", f"{num(arg, 0, 100, v, 'trim 5%'):g}%"] if arg.strip() else []) + ["-trim", "+repage"]
        elif v == "pad":
            t = arg.split()
            n = re.fullmatch(r"(\d{1,5})x(\d{1,5})", t[0]) if t else None
            if not n or len(t) > 2 or (len(t) == 2 and not COLOR.fullmatch(t[1])) or int(n[1]) < 1 or int(n[2]) < 1:
                raise Fail(f"image step `pad` needs WxH and an optional colour, e.g. `pad 800x800 white` or `pad 1200x630 #101010`; got {arg!r}")
            out += ["-background", t[1] if len(t) == 2 else "white", "-compose", "Copy", "-gravity", "center", "-extent", f"{int(n[1])}x{int(n[2])}", "-gravity", "None"]
        elif v == "tint":
            t = arg.split()
            if not t or len(t) > 2 or not COLOR.fullmatch(t[0]):
                raise Fail(f"image step `tint` needs a colour and an optional percent, e.g. `tint sepia 60`, `tint #ff8800`; got {arg!r}")
            out += ["-fill", t[0], "-tint", f"{num(t[1], 0, 100, v, 'tint red 50'):g}" if len(t) == 2 else "50"]
        elif v == "sheet":
            t = arg.split()
            if not t or len(t) > 2 or not all(re.fullmatch(r"\d{1,4}", x) for x in t) or not 1 <= int(t[0]) <= 30:
                raise Fail(f"image step `sheet` needs the column count and an optional cell size in pixels, e.g. `sheet 4 160`; got {arg!r}")
            sheet = (int(t[0]), max(8, min(1024, int(t[1]))) if len(t) == 2 else 160)
        elif v == "convert":
            pass
    return out, pre, quality, sheet


def convert(src: Path, st: list, out: Path, dims) -> str:
    """Run the steps through magick; returns the path written. A source with several frames gives its first (a sheet gives all, up to 64)."""
    o, pre, quality, sheet = ops(st, dims)  # validate every step before anything runs
    cmd = command()
    if src.suffix.lower() == ".pdf":
        need_gs()
    need(src.suffix.lower(), "r")
    need(out.suffix.lower(), "w")
    tail = ["-strip"] + (["-quality", quality] if quality else [])
    if not sheet:
        sh([cmd, *LIMITS, *pre, read_ref(src), "-auto-orient", *o, *tail, write_ref(out)])
        return str(out)
    cols, cell = sheet
    with tempfile.TemporaryDirectory(prefix="mediactx-sheet-") as d:
        sh([cmd, *LIMITS, *pre, read_ref(src, "[0-63]"), "-auto-orient", "-coalesce", *o, "+adjoin", f"PNG:{d}/f-%03d.png"])
        files = sorted(Path(d).glob("f-*.png"))
        bg = "none" if out.suffix.lower() in (".png", ".webp", ".avif", ".jxl", ".tif", ".tiff") else "white"
        sh([cmd, "montage", *LIMITS, "-background", bg, "-tile", f"{cols}x", "-geometry", f"{cell}x{cell}+4+4", *[f"PNG:{f}" for f in files], *tail, write_ref(out)])
    return str(out)
