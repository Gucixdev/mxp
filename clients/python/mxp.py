"""MXP client for Python: the gateway's REST API with nothing but the standard library.

    import mxp
    mxp.call("graphify.find", {"q": "x"})     # result of the tool (structured content, else its text)
    mxp.search("blender render")              # {"total_tools": .., "hits": [{"tool", "about", "state"}], "notes": []}
    mxp.describe("graphify.find")             # signature and JSON schema
    mxp.catalog(); mxp.status()

Where it connects, first match wins: `MXP_REST_URL` + `MXP_REST_TOKEN`; `MXP_REST` + `MXP_TOKEN` (what a trusted
child of the gateway gets); `rest.json` in `$MXP_STATE`, else `~/.local/state/mxp`. Loopback only: a URL that is not
127.0.0.1, localhost or ::1 is refused, so the token cannot be sent elsewhere. Redirects are not followed and proxy
variables are ignored for the same reason.

`name=` (or `MXP_NAME`) is the caller name: it is sent as `token.name`, and the audit shows `via name`. It is 1-40
characters of A-Z a-z 0-9 _ -. The gateway refuses a name that calls a tool of the server of the same name.

Errors are `MxpError` with the server's text; `.status` is the HTTP status when there was one. The token never
appears in a message.
"""
import json
import os
import re
import socket
import sys
import urllib.error
import urllib.parse
import urllib.request

__all__ = ["MxpError", "Client", "call", "search", "describe", "catalog", "status"]
__version__ = "0.1.0"

MAX_REQUEST = 2 * 1024 * 1024  # the gateway's body limit (axum default); a bigger call would be answered with 413
MAX_RESPONSE = 32 * 1024 * 1024
_NAME = re.compile(r"[A-Za-z0-9_-]{1,40}")
_TOOL = re.compile(r"[A-Za-z0-9._-]+")
_LOOPBACK = ("127.0.0.1", "localhost", "::1")
_REST_JSON_MAX = 4096


class MxpError(Exception):
    """A failed MXP request. `status` is the HTTP status, None when there was no answer."""

    def __init__(self, message, status=None):
        super().__init__(message)
        self.status = status


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *a, **k):
        return None


_opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), _NoRedirect)


def _state_dir():
    d = os.environ.get("MXP_STATE")
    if d:
        return d
    base = os.environ.get("XDG_STATE_HOME") or os.path.join(os.path.expanduser("~"), ".local", "state")
    return os.path.join(base, "mxp")


def _discover():
    """(url, token) from the environment or rest.json."""
    url, token = os.environ.get("MXP_REST_URL"), os.environ.get("MXP_REST_TOKEN")
    if url and token:
        return url, token
    url, token = os.environ.get("MXP_REST"), os.environ.get("MXP_TOKEN")
    if url and token:
        return url, token
    path = os.path.join(_state_dir(), "rest.json")
    try:
        with open(path, "rb") as f:
            raw = f.read(_REST_JSON_MAX + 1)
    except OSError as e:
        raise MxpError(f"cannot read {path} ({e.strerror or e}); is the gateway running? "
                       "Or set MXP_REST_URL and MXP_REST_TOKEN") from None
    if len(raw) > _REST_JSON_MAX:
        raise MxpError(f"{path} is larger than {_REST_JSON_MAX} bytes; not reading it")
    try:
        d = json.loads(raw)
        port, token = int(d["port"]), str(d["token"])
    except (ValueError, KeyError, TypeError):
        raise MxpError(f"{path} is not a rest.json with port and token") from None
    if not token or not 0 < port < 65536:
        raise MxpError(f"{path} is not a rest.json with port and token")
    return f"http://127.0.0.1:{port}", token


def _origin(url):
    if "://" not in url:
        url = "http://" + url
    u = urllib.parse.urlsplit(url)
    try:
        port = u.port
    except ValueError:
        port = None
    if u.scheme != "http" or u.hostname not in _LOOPBACK or not port:
        raise MxpError("the gateway address must be http://127.0.0.1:PORT (loopback only, so the token stays on this machine)")
    host = f"[{u.hostname}]" if ":" in u.hostname else u.hostname
    return f"{host}:{port}"


def _check_name(name):
    if name is not None and not _NAME.fullmatch(name):
        raise MxpError("caller name must be 1-40 characters of A-Z a-z 0-9 _ -")
    return name


def _cut(s, n=2000):
    return s if len(s) <= n else s[:n] + "..."


class Client:
    """One gateway. With no `url` and `token` it looks them up on every request, so a restarted daemon is found."""

    def __init__(self, url=None, token=None, name=None, timeout=120.0, max_bytes=MAX_RESPONSE):
        if (url is None) != (token is None):
            raise MxpError("give url and token together, or neither")
        self._url, self._token = url, token
        self.name = _check_name(name)
        self.timeout = timeout
        self.max_bytes = max_bytes

    def __repr__(self):
        return f"Client(url={self._url!r}, name={self.name!r})"

    # -- plumbing

    def _target(self, name):
        name = _check_name(name if name is not None else self.name if self.name is not None else os.environ.get("MXP_NAME") or None)
        url, token = (self._url, self._token) if self._url is not None else _discover()
        hostport = _origin(url)
        base = token.split(".", 1)[0]
        return hostport, (f"{base}.{name}" if name else token), (token, base)

    def _request(self, method, path, body=None, name=None, timeout=None):
        hostport, header, secrets = self._target(name)
        data = None
        headers = {"x-mxp-token": header, "User-Agent": f"mxp-py/{__version__}", "Accept": "application/json"}
        if body is not None:
            data = json.dumps(body).encode()
            if len(data) > MAX_REQUEST:
                raise MxpError(f"request too large: {len(data)} bytes, the gateway takes at most {MAX_REQUEST}")
            headers["Content-Type"] = "application/json"

        def clean(s):
            for t in secrets + (header,):
                if t:
                    s = s.replace(t, "<token>")
            return s

        req = urllib.request.Request(f"http://{hostport}{path}", data=data, headers=headers, method=method)
        try:
            with _opener.open(req, timeout=timeout or self.timeout) as r:
                raw = r.read(self.max_bytes + 1)
                code = r.status
        except urllib.error.HTTPError as e:
            raw = e.read(65536)
            text = raw.decode("utf-8", "replace").strip()
            try:
                j = json.loads(text)
                if isinstance(j, dict) and isinstance(j.get("error"), str):
                    text = j["error"]
            except ValueError:
                pass
            raise MxpError(clean(_cut(text or f"gateway answered {e.code}")), e.code) from None
        except urllib.error.URLError as e:
            if isinstance(e.reason, (socket.timeout, TimeoutError)):
                raise MxpError(f"gateway {hostport} did not answer in time") from None
            raise MxpError(clean(f"cannot reach the gateway at {hostport}: {e.reason}")) from None
        except (socket.timeout, TimeoutError):
            raise MxpError(f"gateway {hostport} did not answer in time") from None
        except OSError as e:
            raise MxpError(clean(f"gateway {hostport}: {e}")) from None
        if len(raw) > self.max_bytes:
            raise MxpError(f"answer larger than the cap of {self.max_bytes} bytes; raise max_bytes or ask for less", code)
        try:
            return json.loads(raw)
        except ValueError:
            raise MxpError(f"gateway answered {code} but the body is not JSON", code) from None

    # -- API

    def call(self, tool, args=None, timeout=None, name=None, raw=False, http_slack=5.0):
        """Call `server.tool`. Returns the tool's structured content, else its text; `raw=True` returns the whole
        MCP result. A tool that reports an error raises MxpError with its text. `timeout` (seconds) is the tool's
        deadline on the gateway; the HTTP wait is that plus `http_slack` (default 660 s when no timeout is given)."""
        if not isinstance(tool, str) or "." not in tool or not _TOOL.fullmatch(tool):
            raise MxpError(f"tool must be written server.tool, not {tool!r}")
        body = {"tool": tool, "args": {} if args is None else args}
        if timeout is not None:
            body["timeout_s"] = timeout
        wait = 660.0 if timeout is None else float(timeout) + http_slack
        r = self._request("POST", "/v1/call", body, name=name, timeout=wait)
        if raw:
            return r
        content = r.get("content") if isinstance(r, dict) else None
        text = "\n".join(c["text"] for c in content or [] if isinstance(c, dict) and isinstance(c.get("text"), str))
        if isinstance(r, dict) and r.get("isError") is True:
            raise MxpError(text or f"{tool} failed")
        if isinstance(r, dict) and r.get("structuredContent") is not None:
            return r["structuredContent"]
        return text

    def search(self, q="", server=None, limit=20, name=None):
        """Find tools by words: {"total_tools", "notes", "hits": [{"tool", "about", "state"}]}."""
        p = {"q": q, "limit": int(limit)}
        if server:
            p["server"] = server
        return self._request("GET", "/v1/search?" + urllib.parse.urlencode(p), name=name)

    def describe(self, tool, name=None):
        """Signature and JSON schema of one tool."""
        if not isinstance(tool, str) or not _TOOL.fullmatch(tool):
            raise MxpError(f"not a tool name: {tool!r}")
        return self._request("GET", "/v1/describe?" + urllib.parse.urlencode({"tool": tool}), name=name)

    def catalog(self, name=None):
        """Every known server and tool with schemas."""
        return self._request("GET", "/v1/catalog", name=name)

    def status(self, name=None):
        """Gateway and server health."""
        return self._request("GET", "/v1/status", name=name)


_default = Client()


def _reset():
    """For tests: the default client keeps no state, this only exists so tests read as a fresh start."""
    global _default
    _default = Client()


def call(tool, args=None, timeout=None, name=None, raw=False, http_slack=5.0):
    return _default.call(tool, args, timeout=timeout, name=name, raw=raw, http_slack=http_slack)


def search(q="", server=None, limit=20, name=None):
    return _default.search(q, server=server, limit=limit, name=name)


def describe(tool, name=None):
    return _default.describe(tool, name=name)


def catalog(name=None):
    return _default.catalog(name=name)


def status(name=None):
    return _default.status(name=name)


call.__doc__, search.__doc__, describe.__doc__, catalog.__doc__, status.__doc__ = (
    Client.call.__doc__, Client.search.__doc__, Client.describe.__doc__, Client.catalog.__doc__, Client.status.__doc__)


def _main(argv):
    usage = "usage: mxp.py status | catalog | search WORDS | describe SERVER.TOOL | call SERVER.TOOL [JSON_ARGS]"
    try:
        if not argv:
            print(usage, file=sys.stderr)
            return 2
        cmd, rest = argv[0], argv[1:]
        if cmd == "status" and not rest:
            out = status()
        elif cmd == "catalog" and not rest:
            out = catalog()
        elif cmd == "search":
            out = search(" ".join(rest))
        elif cmd == "describe" and len(rest) == 1:
            out = describe(rest[0])
        elif cmd == "call" and len(rest) in (1, 2):
            try:
                a = json.loads(rest[1]) if len(rest) == 2 else {}
            except ValueError:
                print("mxp: the arguments are not JSON", file=sys.stderr)
                return 2
            out = call(rest[0], a)
        else:
            print(usage, file=sys.stderr)
            return 2
    except MxpError as e:
        print(f"mxp: {e}", file=sys.stderr)
        return 1
    print(out if isinstance(out, str) else json.dumps(out, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(_main(sys.argv[1:]))
