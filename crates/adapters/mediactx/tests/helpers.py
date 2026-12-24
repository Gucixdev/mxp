"""Shared by test_mediactx.py, test_magick.py and test_fonts.py (three callers): paths, the uv binary, a private environment for the server."""
import os
import shutil
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
UV = shutil.which("uv")
have = lambda b: shutil.which(b) is not None  # noqa: E731


# uv keeps its cache and its Python builds under HOME and XDG_DATA_HOME; with a private HOME every server start would
# download all dependencies again into /tmp (about 1 GB per run, which filled the tmpfs). Point uv at the real ones.
_UV_CACHE = os.environ.get("UV_CACHE_DIR") or os.path.join(os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache"), "uv")
_UV_PYTHON = os.environ.get("UV_PYTHON_INSTALL_DIR") or os.path.join(os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share"), "uv", "python")


def env(tmp: Path, **extra):
    """A private media dir, HOME and XDG_DATA_HOME so no test touches the real ones (uv keeps its real cache)."""
    e = dict(os.environ, MXP_MEDIA_DIR=str(tmp / "media"), HOME=str(tmp / "home"), XDG_DATA_HOME=str(tmp / "share"), UV_CACHE_DIR=_UV_CACHE, UV_PYTHON_INSTALL_DIR=_UV_PYTHON)
    e.update(extra)
    return e
