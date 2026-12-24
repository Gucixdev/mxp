"""docs: current library documentation from the hosted Context7 API (https://context7.com), free.
A thin client of two GET endpoints; nothing is indexed here and the question text leaves the machine.
CONTEXT7_API_KEY raises the rate limit, CONTEXT7_API_URL points at another compatible API. One call does both steps:
a name is resolved to the best id, then the docs for the question are fetched."""
import json
import os

from .common import Fail, as_int, cut, need_arg

EX = '{"lib":"tokio","q":"spawn a task"} or {"lib":"/vercel/next.js","q":"middleware auth"}'


def get(path: str, q: dict) -> str:
    import urllib.error
    import urllib.parse
    import urllib.request

    base = (os.environ.get("CONTEXT7_API_URL") or "https://context7.com/api").rstrip("/")
    h = {"X-Context7-Source": "mxp", "User-Agent": "mxp-mediactx"}
    if os.environ.get("CONTEXT7_API_KEY"):
        h["Authorization"] = "Bearer " + os.environ["CONTEXT7_API_KEY"]
    req = urllib.request.Request(f"{base}{path}?{urllib.parse.urlencode(q)}", headers=h)
    try:
        with urllib.request.urlopen(req, timeout=40) as r:
            return r.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        why = e.read().decode("utf-8", "replace")[:300]
        raise Fail(f"context7 HTTP {e.code}: {why}" + (". Wait a minute and retry, or set CONTEXT7_API_KEY" if e.code == 429 else ""))
    except Exception as e:
        raise Fail(f"context7 not reachable ({e}); check the network")


def resolve(name: str, q: str) -> list[dict]:
    body = get("/v2/libs/search", {"libraryName": name, "query": q})
    try:
        v = json.loads(body)
    except ValueError:
        raise Fail("context7 sent something that is not JSON: " + body[:150])
    if v.get("error"):
        raise Fail(f"context7: {v['error']}")
    rs = v.get("results") or []
    if not rs:
        raise Fail(f"no library matches {name!r}. Try the name as on its website, e.g. {{\"lib\":\"next.js\",\"q\":\"...\"}}")
    n = name.lower().strip()
    exact = [r for r in rs if (r.get("title") or "").lower() == n or (r.get("id") or "").lower().endswith("/" + n)]
    return exact + [r for r in rs if r not in exact]


def run(a: dict) -> str:
    lib = need_arg(a, "lib", EX).strip()
    q = str(a.get("q") or "").strip()
    limit = as_int(a.get("max"), 10000, 500)
    head = ""
    if lib.startswith("/"):
        lid = lib
    else:
        rs = resolve(lib, q or lib)
        lid = rs[0]["id"]
        alt = ", ".join(f"{r['id']} ({r.get('totalSnippets', '?')})" for r in rs[1:4])
        head = f"lib={lid} ({rs[0].get('title', '?')}, {rs[0].get('totalSnippets', '?')} snippets)" + (f"; others: {alt}" if alt else "") + "\n"
        if not q:
            return head + "pass `q` to get docs, e.g. " + json.dumps({"lib": lid, "q": "getting started"})
    if not q:
        raise Fail(f"pass `q`, e.g. {{\"lib\":\"{lid}\",\"q\":\"getting started\"}}")
    p = {"libraryId": lid, "query": q}
    if a.get("version"):
        p["version"] = str(a["version"])
    body = get("/v2/context", p)
    if not body.strip():
        raise Fail(f"context7 has nothing for {lid} and this question. Make q more specific, or pick another id: pass lib as a name to see the others")
    return head + cut(body, limit, "docs")
