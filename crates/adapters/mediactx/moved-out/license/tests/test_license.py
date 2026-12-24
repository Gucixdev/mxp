"""The two license tests that lived in mediactx/tests/test_mediactx.py, moved here unchanged except for the import path.
Run from this folder: python3 -m pytest -q -p no:cacheprovider tests   (standard library only, no uv)."""
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent  # moved-out/license, holds the package `mx` with license.py


@pytest.fixture(scope="module")
def lic():
    sys.path.insert(0, str(ROOT))
    from mx import license  # standard library only, no uv needed

    return lambda q, **k: license.run({"q": q, **k})


def test_license_detection(lic):
    assert lic("mit").startswith("MIT | MIT License | permissive")
    assert lic("mit or (gpl-2.0-or-later with classpath-exception-2.0)").startswith("valid: MIT OR (GPL-2.0-or-later WITH Classpath-exception-2.0)")
    assert lic("mit and apache-2.0").startswith("valid: MIT AND Apache-2.0")
    assert lic("MIT OR Foo").startswith("invalid:") and "fix:" in lic("MIT OR Foo")
    assert lic("MIT OR").startswith("invalid:") and lic("(MIT").startswith("invalid:")
    assert lic("GPL-2.0-only+").startswith("valid:")
    assert "GPL-3.0-only (strong-copyleft): no" in lic("GPL-3.0-only, Apache-2.0 -> MIT")
    assert "Apache-2.0 (permissive): yes" in lic("GPL-3.0-only, Apache-2.0 -> MIT")
    assert "GPL-3.0-only (strong-copyleft): yes" in lic("GPL-3.0-only -> MIT", link="process")
    assert "Apache-2.0 (permissive): no" in lic("Apache-2.0 into GPL-2.0-only")
    assert "CC-BY-NC-4.0 (noncommercial): no" in lic("CC-BY-NC-4.0 -> MIT")
    assert lic("I need a patent grant").startswith("1. Apache-2.0")
    assert lic("permissive").startswith("47 match") or "match(es)" in lic("permissive")
    assert "strong-copyleft" in lic("gnu general") and lic("gnu general").count("\n") >= 4
    assert lic("MIT Apache-2.0").count("duties:") == 2


def test_license_text_is_cached_and_written(lic, tmp_path, monkeypatch):
    monkeypatch.setenv("MXP_MEDIA_DIR", str(tmp_path))
    d = tmp_path / "licenses"
    d.mkdir()
    (d / "MIT.txt").write_text("Copyright (c) <year> <copyright holders>\nPermission is hereby granted")
    out = tmp_path / "LICENSE"
    r = lic("MIT text", holder="Acme", year="2026", out=str(out))
    assert r.startswith(f"wrote {out}") and out.read_text().startswith("Copyright (c) 2026 Acme")
