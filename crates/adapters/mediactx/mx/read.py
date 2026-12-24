"""read: a document, web page or video link to Markdown.
Files and pages go through Microsoft's markitdown (imported on first use, it costs about 2 s to load). Video links go through
the yt-dlp program: only metadata and subtitle files are fetched, never the video."""
import json
import os
import re
import shutil
import subprocess
import tempfile
from pathlib import Path
from urllib.parse import urlparse

from .common import Fail, as_int, cut, need_arg, src_file

VIDEO_HOSTS = ("youtube.com", "youtu.be", "vimeo.com", "twitch.tv", "dailymotion.com", "bilibili.com", "tiktok.com", "ted.com")
AV_EXT = {".mp4", ".mkv", ".mov", ".webm", ".avi", ".mp3", ".wav", ".flac", ".ogg", ".m4a", ".opus"}
EX = '{"source":"report.pdf"} or {"source":"https://example.com/page"}'


def run(a: dict) -> str:
    source = need_arg(a, "source", EX).strip()
    limit = as_int(a.get("max"), 10000, 500)
    is_url = source.startswith(("http://", "https://"))
    if not is_url and "://" in source:
        raise Fail(f"only http:// and https:// links work, got {source.split('://')[0]}://. Pass a local path or an https URL")
    if is_url and is_video(source):
        md = video(source, str(a.get("lang") or "en,pl"))
    elif is_url:
        md = convert(fetch(source))
    else:
        p = src_file(source)
        if p.is_dir():
            raise Fail(f"{p} is a folder; pass one file, e.g. {{\"source\":\"{p}/README.md\"}}")
        if p.suffix.lower() in AV_EXT:
            raise Fail(f"{p.name} is audio/video and has no text; use probe for facts, edit with do=\"frames 5\" for stills")
        md = convert(p)
    if not md.strip():
        raise Fail("no text found (a scanned PDF or a picture has no text layer to read)")
    out = a.get("out")
    if out:
        o = Path(str(out)).expanduser()
        o.parent.mkdir(parents=True, exist_ok=True)
        o.write_text(md)
        return f"wrote {o} ({len(md)} chars, {md.count(chr(10)) + 1} lines)\n---\n{md[:min(limit, 1500)]}"
    return cut(md, limit)


def is_video(url: str) -> bool:
    host = (urlparse(url).hostname or "").lower()
    return any(host == h or host.endswith("." + h) for h in VIDEO_HOSTS)


def fetch(url: str) -> Path:
    """Download a page or file with a time and size limit (markitdown itself has none) and give back a local path with a fitting extension."""
    import mimetypes
    import urllib.error
    import urllib.request

    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 (mediactx)"})
    try:
        with urllib.request.urlopen(req, timeout=40) as r:
            ctype = (r.headers.get("Content-Type") or "").split(";")[0].strip()
            data = r.read(60_000_000 + 1)
    except urllib.error.HTTPError as e:
        raise Fail(f"{url}: HTTP {e.code}. Check the link in a browser, or pass a local file")
    except Exception as e:
        raise Fail(f"{url}: {e}. Check the link and the network")
    if len(data) > 60_000_000:
        raise Fail(f"{url} is larger than 60 MB; download it and pass the local path")
    ext = Path(urlparse(url).path).suffix.lower() or mimetypes.guess_extension(ctype or "text/html") or ".html"
    d = Path(tempfile.mkdtemp(prefix="mediactx-"))
    p = d / ("page" + (ext if len(ext) <= 6 else ".html"))
    p.write_bytes(data)
    return p


def convert(p: Path) -> str:
    try:
        from markitdown import MarkItDown

        return MarkItDown(enable_plugins=False).convert(str(p)).markdown
    except ImportError as e:
        raise Fail(f"markitdown is not importable ({e}); start the server with `uv run --script mediactx.py` so uv installs it")
    except Exception as e:
        name = type(e).__name__
        if name == "UnsupportedFormatException":
            raise Fail(f"{p.name}: format not supported. Works: pdf docx pptx xlsx xls html csv json xml epub zip msg, text")
        raise Fail(f"{p.name}: {name}: {str(e)[-300:]}")


# ---- video: yt-dlp -> Markdown ---------------------------------------------------------------

def ytdlp_cmd() -> list[str]:
    c = os.environ.get("MXP_YTDLP")
    if c:
        return c.split()
    if shutil.which("yt-dlp"):
        return ["yt-dlp"]
    if shutil.which("uvx"):
        return ["uvx", "yt-dlp"]
    raise Fail("yt-dlp is not installed: `uv tool install yt-dlp` or your package manager")


def ytdlp(args: list[str], secs: int) -> subprocess.CompletedProcess:
    try:
        return subprocess.run(ytdlp_cmd() + args, capture_output=True, text=True, timeout=secs, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        raise Fail(f"yt-dlp took longer than {secs} s")


def clock(t: float) -> str:
    t = int(t)
    return f"{t // 3600}:{t % 3600 // 60:02}:{t % 60:02}" if t >= 3600 else f"{t // 60}:{t % 60:02}"


def secs(ts: str):
    try:
        p = [float(x.replace(",", ".")) for x in ts.strip().split(":")]
    except ValueError:
        return None
    return {2: lambda: p[0] * 60 + p[1], 3: lambda: p[0] * 3600 + p[1] * 60 + p[2]}.get(len(p), lambda: None)()


def untag(s: str) -> str:
    s = re.sub(r"<[^>]*>", "", s)
    return s.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", '"').replace("&#39;", "'").replace("&nbsp;", " ").strip()


def parse_vtt(text: str) -> list[tuple[float, str]]:
    """WebVTT to (start seconds, line). Auto captions repeat the last line in the next cue: a repeat is dropped."""
    out: list[tuple[float, str]] = []
    start = None
    for line in text.splitlines():
        if "-->" in line:
            start = secs(line.split("-->")[0])
        elif not line.strip():
            start = None
        elif start is not None:
            x = untag(line)
            if x and (not out or out[-1][1] != x):
                out.append((start, x))
    return out


def markdown(m: dict, cues: list[tuple[float, str]], note: str) -> str:
    title = m.get("title") or ""
    o = f'---\ntitle: {json.dumps(title, ensure_ascii=False)}\nchannel: {json.dumps(m.get("uploader") or m.get("channel") or "", ensure_ascii=False)}\nurl: {m.get("webpage_url") or ""}\n'
    d = m.get("upload_date")
    if isinstance(d, str) and len(d) == 8:
        o += f"date: {d[:4]}-{d[4:6]}-{d[6:]}\n"
    if m.get("duration"):
        o += f"duration: {clock(m['duration'])}\n"
    o += f"---\n\n# {title}\n"
    desc = (m.get("description") or "").strip()
    if desc:
        o += f"\n## Description\n\n{desc}\n"
    chapters = [(c["start_time"], c["title"]) for c in (m.get("chapters") or []) if "start_time" in c and "title" in c]
    if not cues:
        return o + (f"\n## Transcript\n\n{note}\n" if note else "")
    o += "\n## Transcript\n"
    if not chapters:
        nxt = 0.0
        for t, x in cues:
            if t >= nxt:
                o += f"\n**[{clock(t)}]** "
                nxt = t + 60.0
            o += x + " "
    else:
        ci, started = 0, False
        for t, x in cues:
            while ci < len(chapters) and chapters[ci][0] <= t:
                o += f"\n\n### [{clock(chapters[ci][0])}] {chapters[ci][1]}\n\n"
                ci, started = ci + 1, True
            if not started:
                o += "\n\n"
                started = True
            o += x + " "
    return o.rstrip() + "\n"


def video(url: str, langs: str) -> str:
    r = ytdlp(["--skip-download", "--dump-single-json", "--no-warnings", "--no-playlist", "--", url], 90)
    if r.returncode:
        raise Fail(f"yt-dlp could not read {url}: {' '.join(r.stderr.strip().splitlines()[-3:])[:400]}")
    try:
        meta = json.loads(r.stdout)
    except ValueError:
        raise Fail("yt-dlp output was not JSON; update yt-dlp (`uv tool upgrade yt-dlp`)")
    cues, note = [], ""
    tmp = Path(tempfile.mkdtemp(prefix="mediactx-sub-"))
    try:
        r2 = ytdlp(["--skip-download", "--write-subs", "--write-auto-subs", "--sub-langs", langs, "--sub-format", "vtt", "--no-playlist", "--no-warnings", "-o", str(tmp / "%(id)s.%(ext)s"), "--", url], 120)
        files = sorted(tmp.glob("*.vtt"))
        pick = next((f for l in langs.split(",") for f in files if f".{l.strip()}." in f.name or f".{l.strip()}-" in f.name), files[0] if files else None)
        if pick:
            cues = parse_vtt(pick.read_text(errors="replace"))
        else:
            note = f"No subtitles in {langs}." + (f" ({r2.stderr.strip().splitlines()[-1][:200]})" if r2.returncode and r2.stderr.strip() else "")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    return markdown(meta, cues, note)
