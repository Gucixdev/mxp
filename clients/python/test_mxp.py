"""Tests for mxp.py against a fake REST server that follows crates/mxp-core/src/rest.rs: Host guard, Origin guard,
token in `x-mxp-token` (the token alone, or `token.name`), JSON errors as {"error": ...} with 401/404/502, a 2 MiB
body limit. No daemon needed. Run: python3 -m unittest (from this folder). MXP_LIVE=1 adds a read-only smoke test
against the daemon whose port is in rest.json."""
import http.server
import json
import os
import re
import threading
import unittest
import tempfile
from urllib.parse import urlparse, parse_qs

import mxp

# built at run time so no secret-shaped literal sits in the source
TOKEN = "".join(["0123456789abcdef"[(i * 7) % 16] for i in range(32)])
NAME_RE = re.compile(r"^[A-Za-z0-9_-]{1,40}$")


def presented(given, token):
    if given == token:
        return True
    if not given.startswith(token + "."):
        return False
    return bool(NAME_RE.match(given[len(token) + 1:]))


class Fake(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def _send(self, code, body, ctype="application/json"):
        data = body if isinstance(body, bytes) else (json.dumps(body) if not isinstance(body, str) else body).encode()
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def _guard(self):
        port = self.server.server_address[1]
        host = self.headers.get("Host", "")
        if host not in (f"127.0.0.1:{port}", f"localhost:{port}"):
            self._send(403, "bad host", "text/plain")
            return False
        if self.headers.get("Origin") is not None:
            self._send(403, "foreign origin", "text/plain")
            return False
        given = self.headers.get("x-mxp-token")
        if given is None or not presented(given, self.server.token):
            self._send(401, "token needed (see rest.json in the state dir)", "text/plain")
            return False
        return True

    def _record(self, body=None):
        self.server.seen.append({"method": self.command, "path": self.path, "headers": {k.lower(): v for k, v in self.headers.items()}, "body": body})

    def do_GET(self):
        u = urlparse(self.path)
        if not self._guard():
            return
        self._record()
        q = parse_qs(u.query)
        if u.path == "/v1/status":
            self._send(200, {"gateway": {"version": "0.0.0", "tools_known": 3}, "servers": []})
        elif u.path == "/v1/catalog":
            self._send(200, {"servers": {"graphify": {"tools": [{"name": "find"}]}}})
        elif u.path == "/v1/search":
            self._send(200, {"total_tools": 3, "notes": [], "hits": [{"tool": "graphify.find", "about": "find", "state": "ready", "q": q.get("q", [""])[0], "limit": q.get("limit", [""])[0], "server": q.get("server", [""])[0]}]})
        elif u.path == "/v1/describe":
            t = q.get("tool", [""])[0]
            if t == "graphify.find":
                self._send(200, {"tool": t, "schema": {"type": "object"}})
            else:
                self._send(404, {"error": f"no tool {t!r}"})
        elif u.path == "/v1/huge":
            self._send(200, b"x" * 5000, "text/plain")
        else:
            self._send(404, "not found", "text/plain")

    def do_POST(self):
        if not self._guard():
            return
        n = int(self.headers.get("Content-Length", "0"))
        if n > 2 * 1024 * 1024:  # axum's default body limit
            self.rfile.read(n)
            self._send(413, "length limit exceeded", "text/plain")
            return
        raw = self.rfile.read(n)
        body = json.loads(raw) if raw else None
        self._record(body)
        if self.path != "/v1/call":
            self._send(404, "not found", "text/plain")
            return
        tool = body["tool"]
        if tool == "graphify.find":
            self._send(200, {"content": [{"type": "text", "text": "one"}], "structuredContent": {"hits": [body.get("args")]}})
        elif tool == "text.only":
            self._send(200, {"content": [{"type": "text", "text": "line1"}, {"type": "text", "text": "line2"}]})
        elif tool == "tool.fails":
            self._send(200, {"isError": True, "content": [{"type": "text", "text": "boom from the tool"}]})
        elif tool == "tool.failsquiet":
            self._send(200, {"isError": True, "content": []})
        elif tool == "own.call":
            self._send(502, {"error": "alpha is calling its own tool through the gateway: call it directly [req 7]"})
        elif tool == "leak.token":
            self._send(502, {"error": f"upstream said token {self.headers.get('x-mxp-token')}"})
        elif tool == "html.error":
            self._send(502, "<html>bad gateway</html>", "text/html")
        elif tool == "bad.json":
            self._send(200, "not json at all", "text/plain")
        elif tool == "slow.tool":
            threading.Event().wait(1)
            try:
                self._send(200, {"content": [{"type": "text", "text": "late"}]})
            except OSError:
                pass  # the client gave up first, which is the point of the test
        elif tool == "big.reply":
            self._send(200, {"content": [{"type": "text", "text": "y" * 5000}]})
        else:
            self._send(502, {"error": f"no server {tool.split('.')[0]!r}"})


class Srv(http.server.ThreadingHTTPServer):
    daemon_threads = True


class Base(unittest.TestCase):
    def setUp(self):
        self.srv = Srv(("127.0.0.1", 0), Fake)
        self.srv.token = TOKEN
        self.srv.seen = []
        self.port = self.srv.server_address[1]
        threading.Thread(target=self.srv.serve_forever, kwargs={"poll_interval": 0.01}, daemon=True).start()
        self.state = tempfile.mkdtemp(prefix="mxp-test-")
        self._env = {k: os.environ.get(k) for k in ("MXP_REST_URL", "MXP_REST_TOKEN", "MXP_REST", "MXP_TOKEN", "MXP_STATE", "MXP_NAME")}
        for k in self._env:
            os.environ.pop(k, None)
        os.environ["MXP_STATE"] = self.state
        mxp._reset()

    def tearDown(self):
        self.srv.shutdown()
        self.srv.server_close()
        for k, v in self._env.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
        mxp._reset()

    def write_rest_json(self, port=None, token=TOKEN):
        p = os.path.join(self.state, "rest.json")
        with open(p, "w") as f:
            json.dump({"pid": 1, "port": port or self.port, "token": token}, f)
        return p

    def client(self, **kw):
        return mxp.Client(url=f"http://127.0.0.1:{self.port}", token=TOKEN, **kw)


class Contract(Base):
    def test_call_sends_post_with_token_header_and_json_body(self):
        r = self.client().call("graphify.find", {"q": "x"})
        self.assertEqual(r, {"hits": [{"q": "x"}]})
        s = self.srv.seen[-1]
        self.assertEqual((s["method"], s["path"]), ("POST", "/v1/call"))
        self.assertEqual(s["headers"]["x-mxp-token"], TOKEN)
        self.assertEqual(s["headers"]["content-type"], "application/json")
        self.assertEqual(s["body"], {"tool": "graphify.find", "args": {"q": "x"}})
        self.assertNotIn("token=", s["path"])  # never in the URL

    def test_call_without_args_sends_empty_object(self):
        self.client().call("graphify.find")
        self.assertEqual(self.srv.seen[-1]["body"]["args"], {})

    def test_timeout_is_sent_as_timeout_s(self):
        self.client().call("graphify.find", {}, timeout=30)
        self.assertEqual(self.srv.seen[-1]["body"]["timeout_s"], 30)

    def test_text_only_result_joins_text_parts(self):
        self.assertEqual(self.client().call("text.only"), "line1\nline2")

    def test_raw_returns_the_whole_mcp_result(self):
        r = self.client().call("text.only", raw=True)
        self.assertEqual(len(r["content"]), 2)

    def test_tool_error_becomes_mxperror_with_the_tool_text(self):
        with self.assertRaises(mxp.MxpError) as cm:
            self.client().call("tool.fails")
        self.assertEqual(str(cm.exception), "boom from the tool")

    def test_tool_error_without_text(self):
        with self.assertRaises(mxp.MxpError) as cm:
            self.client().call("tool.failsquiet")
        self.assertEqual(str(cm.exception), "tool.failsquiet failed")

    def test_search_query_string(self):
        r = self.client().search("find thing", server="graphify", limit=5)
        self.assertEqual(r["total_tools"], 3)
        self.assertEqual(r["hits"][0]["q"], "find thing")
        self.assertEqual(r["hits"][0]["server"], "graphify")
        self.assertEqual(r["hits"][0]["limit"], "5")
        self.assertEqual(self.srv.seen[-1]["headers"]["x-mxp-token"], TOKEN)

    def test_describe_catalog_status(self):
        c = self.client()
        self.assertEqual(c.describe("graphify.find")["tool"], "graphify.find")
        self.assertIn("graphify", c.catalog()["servers"])
        self.assertEqual(c.status()["gateway"]["tools_known"], 3)

    def test_describe_rejects_odd_names_before_sending(self):
        n = len(self.srv.seen)
        for bad in ("a b", "x/../y", "a?b=1", "", "a&b"):
            with self.assertRaises(mxp.MxpError):
                self.client().describe(bad)
        self.assertEqual(len(self.srv.seen), n)

    def test_call_rejects_names_without_a_dot(self):
        with self.assertRaises(mxp.MxpError):
            self.client().call("nodot")


class Names(Base):
    def test_name_goes_into_the_token_suffix(self):
        self.client(name="my-script_1").call("graphify.find", {})
        self.assertEqual(self.srv.seen[-1]["headers"]["x-mxp-token"], TOKEN + ".my-script_1")

    def test_per_call_name_overrides_client_name(self):
        c = self.client(name="one")
        c.call("graphify.find", {}, name="two")
        self.assertEqual(self.srv.seen[-1]["headers"]["x-mxp-token"], TOKEN + ".two")

    def test_bad_names_are_refused_before_sending(self):
        n = len(self.srv.seen)
        for bad in ("a b", "a.b", "x" * 41, "a/b", "\u00e9"):
            with self.assertRaises(mxp.MxpError):
                self.client(name=bad).call("graphify.find", {})
        self.assertEqual(len(self.srv.seen), n)

    def test_name_40_chars_is_fine(self):
        self.client(name="n" * 40).call("graphify.find", {})
        self.assertTrue(self.srv.seen[-1]["headers"]["x-mxp-token"].endswith("." + "n" * 40))

    def test_token_that_already_has_a_name_is_replaced(self):
        c = mxp.Client(url=f"http://127.0.0.1:{self.port}", token=TOKEN + ".old", name="new")
        c.call("graphify.find", {})
        self.assertEqual(self.srv.seen[-1]["headers"]["x-mxp-token"], TOKEN + ".new")

    def test_token_with_name_kept_when_no_name_given(self):
        c = mxp.Client(url=f"http://127.0.0.1:{self.port}", token=TOKEN + ".old")
        c.call("graphify.find", {})
        self.assertEqual(self.srv.seen[-1]["headers"]["x-mxp-token"], TOKEN + ".old")

    def test_env_name(self):
        os.environ["MXP_NAME"] = "from-env"
        self.client().call("graphify.find", {})
        self.assertEqual(self.srv.seen[-1]["headers"]["x-mxp-token"], TOKEN + ".from-env")


class Errors(Base):
    def test_wrong_token_is_401_and_message_has_no_token(self):
        wrong = "".join(reversed(TOKEN))
        c = mxp.Client(url=f"http://127.0.0.1:{self.port}", token=wrong)
        with self.assertRaises(mxp.MxpError) as cm:
            c.status()
        self.assertEqual(cm.exception.status, 401)
        self.assertIn("token needed", str(cm.exception))
        self.assertNotIn(wrong, str(cm.exception))
        self.assertNotIn(wrong, repr(c))

    def test_json_error_text_is_used_and_status_kept(self):
        with self.assertRaises(mxp.MxpError) as cm:
            self.client().describe("nope.nothing")
        self.assertEqual(cm.exception.status, 404)
        self.assertIn("no tool", str(cm.exception))

    def test_chain_refusal_text_reaches_the_caller(self):
        with self.assertRaises(mxp.MxpError) as cm:
            self.client(name="alpha").call("own.call", {})
        self.assertEqual(cm.exception.status, 502)
        self.assertIn("calling its own tool", str(cm.exception))

    def test_server_text_that_echoes_the_token_is_scrubbed(self):
        with self.assertRaises(mxp.MxpError) as cm:
            self.client(name="beta").call("leak.token", {})
        self.assertNotIn(TOKEN, str(cm.exception))
        self.assertIn("<token>", str(cm.exception))

    def test_non_json_error_body_is_kept_short(self):
        with self.assertRaises(mxp.MxpError) as cm:
            self.client().call("html.error", {})
        self.assertEqual(cm.exception.status, 502)
        self.assertIn("bad gateway", str(cm.exception))

    def test_unknown_server(self):
        with self.assertRaises(mxp.MxpError) as cm:
            self.client().call("ghost.thing", {})
        self.assertIn("no server", str(cm.exception))

    def test_2xx_with_non_json_body(self):
        with self.assertRaises(mxp.MxpError) as cm:
            self.client().call("bad.json", {})
        self.assertIn("not JSON", str(cm.exception))

    def test_connection_refused_names_the_gateway_not_the_token(self):
        self.srv.shutdown()
        self.srv.server_close()
        with self.assertRaises(mxp.MxpError) as cm:
            self.client().status()
        self.assertIn(f"127.0.0.1:{self.port}", str(cm.exception))
        self.assertNotIn(TOKEN, str(cm.exception))
        self.srv.shutdown = lambda: None  # tearDown calls it again
        self.srv.server_close = lambda: None

    def test_client_timeout(self):
        with self.assertRaises(mxp.MxpError) as cm:
            self.client().call("slow.tool", {}, timeout=0.3, http_slack=0.0)
        self.assertIn("did not answer", str(cm.exception))

    def test_mxperror_is_an_exception_with_status_none_by_default(self):
        self.assertIsNone(mxp.MxpError("x").status)


class Caps(Base):
    def test_request_over_2_mib_is_refused_before_sending(self):
        n = len(self.srv.seen)
        with self.assertRaises(mxp.MxpError) as cm:
            self.client().call("graphify.find", {"blob": "a" * (2 * 1024 * 1024)})
        self.assertIn("too large", str(cm.exception))
        self.assertEqual(len(self.srv.seen), n)

    def test_request_just_under_2_mib_goes_through(self):
        r = self.client().call("graphify.find", {"blob": "a" * (2 * 1024 * 1024 - 200)})
        self.assertEqual(len(r["hits"][0]["blob"]), 2 * 1024 * 1024 - 200)

    def test_response_over_max_bytes_is_refused(self):
        with self.assertRaises(mxp.MxpError) as cm:
            self.client(max_bytes=1000).call("big.reply", {})
        self.assertIn("1000", str(cm.exception))

    def test_response_under_max_bytes_is_fine(self):
        r = self.client(max_bytes=100000).call("big.reply", {})
        self.assertEqual(len(r), 5000)

    def test_error_bodies_are_cut_to_a_short_message(self):
        class Big(Fake):
            def do_POST(self):
                self._send(502, {"error": "e" * 100000})
        srv = Srv(("127.0.0.1", 0), Big)
        srv.token = TOKEN
        srv.seen = []
        threading.Thread(target=srv.serve_forever, kwargs={"poll_interval": 0.01}, daemon=True).start()
        try:
            c = mxp.Client(url=f"http://127.0.0.1:{srv.server_address[1]}", token=TOKEN)
            with self.assertRaises(mxp.MxpError) as cm:
                c.call("a.b", {})
            self.assertLess(len(str(cm.exception)), 2100)
        finally:
            srv.shutdown()
            srv.server_close()


class Discovery(Base):
    def test_rest_json_in_state_dir(self):
        self.write_rest_json()
        mxp._reset()
        self.assertEqual(mxp.status()["gateway"]["tools_known"], 3)
        self.assertEqual(self.srv.seen[-1]["headers"]["x-mxp-token"], TOKEN)

    def test_module_level_call_and_name(self):
        self.write_rest_json()
        mxp._reset()
        mxp.call("graphify.find", {"q": "x"}, name="viamod")
        self.assertEqual(self.srv.seen[-1]["headers"]["x-mxp-token"], TOKEN + ".viamod")

    def test_env_url_and_token_win_over_rest_json(self):
        self.write_rest_json(port=1, token="ignored")
        os.environ["MXP_REST_URL"] = f"http://127.0.0.1:{self.port}"
        os.environ["MXP_REST_TOKEN"] = TOKEN
        mxp._reset()
        self.assertEqual(mxp.status()["gateway"]["version"], "0.0.0")

    def test_env_url_without_scheme(self):
        os.environ["MXP_REST_URL"] = f"127.0.0.1:{self.port}"
        os.environ["MXP_REST_TOKEN"] = TOKEN
        mxp._reset()
        self.assertEqual(mxp.status()["gateway"]["version"], "0.0.0")

    def test_child_env_pair_is_understood(self):
        os.environ["MXP_REST"] = f"127.0.0.1:{self.port}"
        os.environ["MXP_TOKEN"] = TOKEN + ".kid"
        mxp._reset()
        mxp.status()
        self.assertEqual(self.srv.seen[-1]["headers"]["x-mxp-token"], TOKEN + ".kid")

    def test_missing_rest_json_says_where_it_looked(self):
        mxp._reset()
        with self.assertRaises(mxp.MxpError) as cm:
            mxp.status()
        self.assertIn(self.state, str(cm.exception))
        self.assertIn("MXP_REST_URL", str(cm.exception))

    def test_broken_rest_json(self):
        with open(os.path.join(self.state, "rest.json"), "w") as f:
            f.write("{not json")
        mxp._reset()
        with self.assertRaises(mxp.MxpError) as cm:
            mxp.status()
        self.assertIn("rest.json", str(cm.exception))

    def test_rest_json_missing_fields(self):
        with open(os.path.join(self.state, "rest.json"), "w") as f:
            json.dump({"pid": 1}, f)
        mxp._reset()
        with self.assertRaises(mxp.MxpError):
            mxp.status()

    def test_oversized_rest_json_is_not_read(self):
        with open(os.path.join(self.state, "rest.json"), "w") as f:
            f.write(" " * 100000)
        mxp._reset()
        with self.assertRaises(mxp.MxpError):
            mxp.status()

    def test_non_loopback_url_is_refused_so_the_token_never_leaves(self):
        os.environ["MXP_REST_URL"] = "http://example.com:80"
        os.environ["MXP_REST_TOKEN"] = TOKEN
        mxp._reset()
        with self.assertRaises(mxp.MxpError) as cm:
            mxp.status()
        self.assertIn("loopback", str(cm.exception))
        self.assertNotIn(TOKEN, str(cm.exception))

    def test_redirect_is_not_followed(self):
        class Redir(Fake):
            def do_GET(self):
                self.send_response(302)
                self.send_header("Location", "http://127.0.0.1:1/steal")
                self.send_header("Content-Length", "0")
                self.end_headers()
        srv = Srv(("127.0.0.1", 0), Redir)
        srv.token = TOKEN
        srv.seen = []
        threading.Thread(target=srv.serve_forever, kwargs={"poll_interval": 0.01}, daemon=True).start()
        try:
            c = mxp.Client(url=f"http://127.0.0.1:{srv.server_address[1]}", token=TOKEN)
            with self.assertRaises(mxp.MxpError) as cm:
                c.status()
            self.assertEqual(cm.exception.status, 302)
        finally:
            srv.shutdown()
            srv.server_close()

    def test_proxy_env_is_ignored(self):
        os.environ["http_proxy"] = "http://127.0.0.1:9"
        try:
            self.assertEqual(self.client().status()["gateway"]["version"], "0.0.0")
        finally:
            os.environ.pop("http_proxy", None)


@unittest.skipUnless(os.environ.get("MXP_LIVE") == "1", "set MXP_LIVE=1 to talk to the running daemon (read-only calls)")
class Live(unittest.TestCase):
    def setUp(self):
        mxp._reset()

    def test_status_and_search(self):
        s = mxp.status()
        self.assertIn("gateway", s)
        self.assertIsInstance(s["gateway"]["tools_known"], int)
        r = mxp.search("find", limit=3)
        self.assertIn("hits", r)
        self.assertLessEqual(len(r["hits"]), 3)


if __name__ == "__main__":
    unittest.main()
