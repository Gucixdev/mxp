"""Shared helpers used by all six tools (read, docs, license, probe, edit, make): errors that carry a fix, output paths, running programs, cutting long text."""
import hashlib
import os
import shutil
import subprocess
from pathlib import Path


class Fail(Exception):
    """A message for the model: what went wrong and the exact call that fixes it."""


def media_dir() -> Path:
    return Path(os.environ.get("MXP_MEDIA_DIR") or Path.home() / ".local/share/mxp/media")


def sub_dir(name: str) -> Path:
    d = media_dir() / name
    d.mkdir(parents=True, exist_ok=True)
    return d


def need_arg(a: dict, key: str, example: str) -> str:
    v = a.get(key)
    if v is None or (isinstance(v, str) and not v.strip()):
        raise Fail(f"pass `{key}`, e.g. {example}")
    return v if isinstance(v, str) else str(v)


def as_int(v, default: int, lo: int = 1, hi: int = 10**9) -> int:
    try:
        return max(lo, min(hi, int(float(v)))) if v is not None else default
    except (TypeError, ValueError):
        raise Fail(f"{v!r} is not a number; pass an integer, e.g. 10000")


def src_file(source: str) -> Path:
    p = Path(source).expanduser()
    if not p.exists():
        raise Fail(f"no file {p}. Pass the full path, e.g. {{\"source\":\"/home/me/photo.png\"}}")
    return p


def out_path(src: str, out: str | None, ext: str, tag: str = "") -> Path:
    """The file a result goes to: `out`, or a name in the media dir that is the same for the same input."""
    if out:
        p = Path(out).expanduser()
    else:
        s = Path(src)
        h = hashlib.md5((str(s.resolve()) + tag).encode()).hexdigest()[:6]
        p = sub_dir("out") / f"{s.stem or 'out'}-{h}{ext}"
    p.parent.mkdir(parents=True, exist_ok=True)
    return p


def run(cmd: list[str], timeout: int = 300) -> str:
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        raise Fail(f"{cmd[0]} ran longer than {timeout} s and was stopped")
    if r.returncode:
        raise Fail(f"{cmd[0]} exit {r.returncode}: {(r.stderr or r.stdout).strip()[-600:]}")
    return (r.stdout + r.stderr).strip()


def need_bin(name: str, how: str) -> str:
    p = shutil.which(name)
    if not p:
        raise Fail(f"{name} is not installed: {how}")
    return p


def cut(text: str, limit: int, name: str = "read") -> str:
    """Keep head and tail of a long text, save the whole to a file, say where."""
    if len(text) <= limit:
        return text
    h = limit * 6 // 10
    t = limit - h
    p = sub_dir(name) / (hashlib.md5(text.encode()).hexdigest()[:12] + ".md")
    p.write_text(text)
    return f"{text[:h]}\n\n... {len(text) - h - t} chars cut; whole text in {p}; pass max={len(text)} to get it all ...\n\n{text[-t:]}"


def kv(**d) -> str:
    return " ".join(f"{k}={v}" for k, v in d.items() if v is not None)
