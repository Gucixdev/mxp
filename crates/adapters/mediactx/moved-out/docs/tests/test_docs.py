"""The two docs tests that lived in mediactx/tests/test_mediactx.py, moved here. They now call mx/docs.run directly
(the server no longer has the tool). Run from this folder: python3 -m pytest -q -p no:cacheprovider tests
(standard library only, no uv). The live test runs with MXP_LIVE=1."""
import json
import os
import sys
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent  # moved-out/docs, holds the package `mx` with docs.py


class Fake(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/v2/libs/search"):
            body = json.dumps({"results": [{"id": "/websites/rs_tokio", "title": "Tokio docs", "totalSnippets": 9919}, {"id": "/tokio-rs/tokio", "title": "Tokio", "totalSnippets": 3110}]})
        elif self.path.startswith("/v2/context"):
            body = f"DOCS for {self.path}"
        else:
            self.send_error(404)
            return
        self.send_response(200)
        self.end_headers()
        self.wfile.write(body.encode())

    def log_message(self, *a):
        pass


@pytest.fixture()
def docs(tmp_path, monkeypatch):
    monkeypatch.setenv("MXP_MEDIA_DIR", str(tmp_path))
    monkeypatch.syspath_prepend(str(ROOT))
    from mx import docs as d  # standard library only, no uv needed

    return d


def test_docs_resolves_a_name_then_fetches(docs, monkeypatch):
    s = HTTPServer(("127.0.0.1", 0), Fake)
    threading.Thread(target=s.serve_forever, daemon=True).start()
    monkeypatch.setenv("CONTEXT7_API_URL", f"http://127.0.0.1:{s.server_port}")
    t = docs.run({"lib": "tokio", "q": "spawn a task"})
    assert t.startswith("lib=/tokio-rs/tokio (Tokio, 3110 snippets); others: /websites/rs_tokio (9919)")  # exact title wins
    assert "libraryId=%2Ftokio-rs%2Ftokio" in t and "query=spawn+a+task" in t
    t = docs.run({"lib": "/vercel/next.js", "q": "auth", "version": "v14"})
    assert "libraryId=%2Fvercel%2Fnext.js" in t and "version=v14" in t and not t.startswith("lib=")
    assert "pass `q`" in docs.run({"lib": "tokio"})
    with pytest.raises(Exception, match="pass `lib`"):
        docs.run({})
    s.shutdown()


@pytest.mark.skipif(not os.environ.get("MXP_LIVE"), reason="live Context7 call: set MXP_LIVE=1")
def test_docs_live(docs):
    assert docs.run({"lib": "tokio", "q": "spawn a task"}).startswith("lib=/")
