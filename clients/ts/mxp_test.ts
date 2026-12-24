// Tests for mxp.ts against a fake REST server that follows crates/mxp-core/src/rest.rs (Host guard, Origin guard,
// `x-mxp-token` as the token alone or `token.name`, {"error": ...} bodies with 401/404/502, a 2 MiB body limit).
// No daemon needed. Run: deno test -A   (from this folder). MXP_LIVE=1 adds a read-only smoke test against the
// daemon whose port is in rest.json.
import { Client, MxpError, call, status, search } from "./mxp.ts";

// small asserts here instead of @std/assert: the tests then need no network and no remote import
function assert(c: unknown, m = "assertion failed"): asserts c {
  if (!c) throw new Error(m);
}
function assertEquals(a: unknown, b: unknown) {
  const x = JSON.stringify(a), y = JSON.stringify(b);
  if (x !== y) throw new Error(`not equal:\n  ${x?.slice(0, 300)}\n  ${y?.slice(0, 300)}`);
}
function assertStringIncludes(s: string, sub: string) {
  if (!s.includes(sub)) throw new Error(`${JSON.stringify(s.slice(0, 300))} does not include ${JSON.stringify(sub)}`);
}
async function assertRejects(f: () => Promise<unknown>, cls: new (...a: never[]) => Error): Promise<any> {
  try { await f(); } catch (e) {
    if (e instanceof cls) return e;
    throw new Error(`rejected with the wrong error: ${e}`);
  }
  throw new Error("did not reject");
}

// built at run time so no secret-shaped literal sits in the source
const TOKEN = Array.from({ length: 32 }, (_, i) => "0123456789abcdef"[(i * 7) % 16]).join("");
const NAME_RE = /^[A-Za-z0-9_-]{1,40}$/;

function presented(given: string, token: string): boolean {
  if (given === token) return true;
  return given.startsWith(token + ".") && NAME_RE.test(given.slice(token.length + 1));
}

type Seen = { method: string; path: string; headers: Record<string, string>; body: any };

class Fake {
  seen: Seen[] = [];
  server: Deno.HttpServer;
  port: number;
  constructor(handler?: (req: Request, port: number) => Response | Promise<Response>) {
    const self = this;
    this.server = Deno.serve({ hostname: "127.0.0.1", port: 0, onListen() {} }, async (req) => {
      const port = self.port;
      if (handler) return await handler(req, port);
      return await self.route(req, port);
    });
    this.port = (this.server.addr as Deno.NetAddr).port;
  }
  json(code: number, body: unknown) {
    return new Response(JSON.stringify(body), { status: code, headers: { "content-type": "application/json" } });
  }
  text(code: number, body: string, ctype = "text/plain") {
    return new Response(body, { status: code, headers: { "content-type": ctype } });
  }
  async route(req: Request, port: number): Promise<Response> {
    const host = req.headers.get("host") ?? "";
    if (host !== `127.0.0.1:${port}` && host !== `localhost:${port}`) return this.text(403, "bad host");
    if (req.headers.get("origin") !== null) return this.text(403, "foreign origin");
    const given = req.headers.get("x-mxp-token");
    if (given === null || !presented(given, TOKEN)) return this.text(401, "token needed (see rest.json in the state dir)");
    const u = new URL(req.url);
    const headers: Record<string, string> = {};
    req.headers.forEach((v, k) => (headers[k] = v));
    let body: any = null;
    if (req.method === "POST") {
      const raw = await req.text();
      if (raw.length > 2 * 1024 * 1024) return this.text(413, "length limit exceeded");
      body = raw ? JSON.parse(raw) : null;
    }
    this.seen.push({ method: req.method, path: req.url.slice(req.url.indexOf(u.pathname)), headers, body });
    const q = u.searchParams;
    if (req.method === "GET") {
      switch (u.pathname) {
        case "/v1/status": return this.json(200, { gateway: { version: "0.0.0", tools_known: 3 }, servers: [] });
        case "/v1/catalog": return this.json(200, { servers: { graphify: { tools: [{ name: "find" }] } } });
        case "/v1/search":
          return this.json(200, { total_tools: 3, notes: [], hits: [{ tool: "graphify.find", about: "find", state: "ready", q: q.get("q"), limit: q.get("limit"), server: q.get("server") }] });
        case "/v1/describe": {
          const t = q.get("tool") ?? "";
          return t === "graphify.find" ? this.json(200, { tool: t, schema: { type: "object" } }) : this.json(404, { error: `no tool '${t}'` });
        }
      }
      return this.text(404, "not found");
    }
    if (u.pathname !== "/v1/call") return this.text(404, "not found");
    switch (body.tool) {
      case "graphify.find": return this.json(200, { content: [{ type: "text", text: "one" }], structuredContent: { hits: [body.args] } });
      case "text.only": return this.json(200, { content: [{ type: "text", text: "line1" }, { type: "text", text: "line2" }] });
      case "tool.fails": return this.json(200, { isError: true, content: [{ type: "text", text: "boom from the tool" }] });
      case "tool.failsquiet": return this.json(200, { isError: true, content: [] });
      case "own.call": return this.json(502, { error: "alpha is calling its own tool through the gateway: call it directly [req 7]" });
      case "leak.token": return this.json(502, { error: `upstream said token ${given}` });
      case "html.error": return this.text(502, "<html>bad gateway</html>", "text/html");
      case "bad.json": return this.text(200, "not json at all");
      case "slow.tool": await new Promise((r) => setTimeout(r, 1000)); return this.json(200, { content: [{ type: "text", text: "late" }] });
      case "big.reply": return this.json(200, { content: [{ type: "text", text: "y".repeat(5000) }] });
    }
    return this.json(502, { error: `no server '${body.tool.split(".")[0]}'` });
  }
  client(opts: Record<string, unknown> = {}) {
    return new Client({ url: `http://127.0.0.1:${this.port}`, token: TOKEN, ...opts });
  }
  async close() { await this.server.shutdown(); }
  last() { return this.seen[this.seen.length - 1]; }
}

async function withFake(fn: (f: Fake) => Promise<void>) {
  const f = new Fake();
  try { await fn(f); } finally { await f.close(); }
}

function withEnv(vars: Record<string, string | undefined>, fn: () => Promise<void>) {
  return async () => {
    const old: Record<string, string | undefined> = {};
    for (const k of ["MXP_REST_URL", "MXP_REST_TOKEN", "MXP_REST", "MXP_TOKEN", "MXP_STATE", "MXP_NAME"]) { old[k] = Deno.env.get(k); Deno.env.delete(k); }
    for (const [k, v] of Object.entries(vars)) if (v !== undefined) Deno.env.set(k, v);
    try { await fn(); } finally {
      for (const [k, v] of Object.entries(old)) { if (v === undefined) Deno.env.delete(k); else Deno.env.set(k, v); }
    }
  };
}

Deno.test("call posts the token header and JSON body", async () => {
  await withFake(async (f) => {
    const r = await f.client().call("graphify.find", { q: "x" });
    assertEquals(r, { hits: [{ q: "x" }] });
    const s = f.last();
    assertEquals([s.method, s.path], ["POST", "/v1/call"]);
    assertEquals(s.headers["x-mxp-token"], TOKEN);
    assertEquals(s.headers["content-type"], "application/json");
    assertEquals(s.body, { tool: "graphify.find", args: { q: "x" } });
    assert(!s.path.includes("token="));
  });
});

Deno.test("call without args sends {} and timeout is sent as timeout_s", async () => {
  await withFake(async (f) => {
    await f.client().call("graphify.find");
    assertEquals(f.last().body.args, {});
    await f.client().call("graphify.find", {}, { timeout: 30 });
    assertEquals(f.last().body.timeout_s, 30);
  });
});

Deno.test("text-only result joins parts; raw returns the MCP result", async () => {
  await withFake(async (f) => {
    assertEquals(await f.client().call("text.only"), "line1\nline2");
    const r: any = await f.client().call("text.only", {}, { raw: true });
    assertEquals(r.content.length, 2);
  });
});

Deno.test("tool errors become MxpError with the tool text", async () => {
  await withFake(async (f) => {
    const e = await assertRejects(() => f.client().call("tool.fails"), MxpError);
    assertEquals(e.message, "boom from the tool");
    const e2 = await assertRejects(() => f.client().call("tool.failsquiet"), MxpError);
    assertEquals(e2.message, "tool.failsquiet failed");
  });
});

Deno.test("search query string, describe, catalog, status", async () => {
  await withFake(async (f) => {
    const c = f.client();
    const r: any = await c.search("find thing", { server: "graphify", limit: 5 });
    assertEquals(r.total_tools, 3);
    assertEquals([r.hits[0].q, r.hits[0].server, r.hits[0].limit], ["find thing", "graphify", "5"]);
    assertEquals(((await c.describe("graphify.find")) as any).tool, "graphify.find");
    assert("graphify" in ((await c.catalog()) as any).servers);
    assertEquals(((await c.status()) as any).gateway.tools_known, 3);
  });
});

Deno.test("odd names are refused before anything is sent", async () => {
  await withFake(async (f) => {
    for (const bad of ["a b", "x/../y", "a?b=1", "", "a&b"]) await assertRejects(() => f.client().describe(bad), MxpError);
    await assertRejects(() => f.client().call("nodot"), MxpError);
    assertEquals(f.seen.length, 0);
  });
});

Deno.test("name goes into the token suffix; per-call name wins", async () => {
  await withFake(async (f) => {
    await f.client({ name: "my-script_1" }).call("graphify.find", {});
    assertEquals(f.last().headers["x-mxp-token"], TOKEN + ".my-script_1");
    await f.client({ name: "one" }).call("graphify.find", {}, { name: "two" });
    assertEquals(f.last().headers["x-mxp-token"], TOKEN + ".two");
    await f.client({ name: "n".repeat(40) }).call("graphify.find", {});
    assert(f.last().headers["x-mxp-token"].endsWith("." + "n".repeat(40)));
  });
});

Deno.test("bad names are refused before sending", async () => {
  await withFake(async (f) => {
    for (const bad of ["a b", "a.b", "x".repeat(41), "a/b", "\u00e9"]) {
      await assertRejects(() => f.client({ name: bad }).call("graphify.find", {}), MxpError);
    }
    assertEquals(f.seen.length, 0);
  });
});

Deno.test("a token that already has a name: replaced by name, kept without", async () => {
  await withFake(async (f) => {
    await new Client({ url: `http://127.0.0.1:${f.port}`, token: TOKEN + ".old", name: "new" }).call("graphify.find", {});
    assertEquals(f.last().headers["x-mxp-token"], TOKEN + ".new");
    await new Client({ url: `http://127.0.0.1:${f.port}`, token: TOKEN + ".old" }).call("graphify.find", {});
    assertEquals(f.last().headers["x-mxp-token"], TOKEN + ".old");
  });
});

Deno.test("MXP_NAME is the default name", withEnv({ MXP_NAME: "from-env" }, async () => {
  await withFake(async (f) => {
    await f.client().call("graphify.find", {});
    assertEquals(f.last().headers["x-mxp-token"], TOKEN + ".from-env");
  });
}));

Deno.test("401 keeps the status and the message holds no token", async () => {
  await withFake(async (f) => {
    const wrong = [...TOKEN].reverse().join("");
    const c = new Client({ url: `http://127.0.0.1:${f.port}`, token: wrong });
    const e = await assertRejects(() => c.status(), MxpError);
    assertEquals(e.status, 401);
    assertStringIncludes(e.message, "token needed");
    assert(!e.message.includes(wrong));
    assert(!JSON.stringify(c).includes(wrong));
  });
});

Deno.test("JSON error text and status; chain refusal text reaches the caller", async () => {
  await withFake(async (f) => {
    const e = await assertRejects(() => f.client().describe("nope.nothing"), MxpError);
    assertEquals(e.status, 404);
    assertStringIncludes(e.message, "no tool");
    const e2 = await assertRejects(() => f.client({ name: "alpha" }).call("own.call", {}), MxpError);
    assertEquals(e2.status, 502);
    assertStringIncludes(e2.message, "calling its own tool");
    const e3 = await assertRejects(() => f.client().call("ghost.thing", {}), MxpError);
    assertStringIncludes(e3.message, "no server");
  });
});

Deno.test("server text that echoes the token is scrubbed", async () => {
  await withFake(async (f) => {
    const e = await assertRejects(() => f.client({ name: "beta" }).call("leak.token", {}), MxpError);
    assert(!e.message.includes(TOKEN));
    assertStringIncludes(e.message, "<token>");
  });
});

Deno.test("non-JSON error body, and 2xx with non-JSON body", async () => {
  await withFake(async (f) => {
    const e = await assertRejects(() => f.client().call("html.error", {}), MxpError);
    assertEquals(e.status, 502);
    assertStringIncludes(e.message, "bad gateway");
    const e2 = await assertRejects(() => f.client().call("bad.json", {}), MxpError);
    assertStringIncludes(e2.message, "not JSON");
  });
});

Deno.test("connection refused names the gateway, not the token", async () => {
  const f = new Fake();
  const c = f.client();
  await f.close();
  const e = await assertRejects(() => c.status(), MxpError);
  assertStringIncludes(e.message, `127.0.0.1:${f.port}`);
  assert(!e.message.includes(TOKEN));
});

Deno.test("client timeout", async () => {
  await withFake(async (f) => {
    const e = await assertRejects(() => f.client().call("slow.tool", {}, { timeout: 0.3, httpSlack: 0 }), MxpError);
    assertStringIncludes(e.message, "did not answer");
  });
});

Deno.test("request over 2 MiB is refused before sending; just under goes through", async () => {
  await withFake(async (f) => {
    const e = await assertRejects(() => f.client().call("graphify.find", { blob: "a".repeat(2 * 1024 * 1024) }), MxpError);
    assertStringIncludes(e.message, "too large");
    assertEquals(f.seen.length, 0);
    const r: any = await f.client().call("graphify.find", { blob: "a".repeat(2 * 1024 * 1024 - 200) });
    assertEquals(r.hits[0].blob.length, 2 * 1024 * 1024 - 200);
  });
});

Deno.test("response cap", async () => {
  await withFake(async (f) => {
    const e = await assertRejects(() => f.client({ maxBytes: 1000 }).call("big.reply", {}), MxpError);
    assertStringIncludes(e.message, "1000");
    assertEquals(((await f.client({ maxBytes: 100000 }).call("big.reply", {})) as string).length, 5000);
  });
});

Deno.test("error bodies are cut to a short message", async () => {
  const f = new Fake((_r) => new Response(JSON.stringify({ error: "e".repeat(100000) }), { status: 502 }));
  try {
    const e = await assertRejects(() => f.client().call("a.b", {}), MxpError);
    assert(e.message.length < 2100);
  } finally { await f.close(); }
});

Deno.test("rest.json in the state dir, module-level functions and name", async () => {
  const dir = Deno.makeTempDirSync();
  await withEnv({ MXP_STATE: dir }, async () => {
    await withFake(async (f) => {
      Deno.writeTextFileSync(`${dir}/rest.json`, JSON.stringify({ pid: 1, port: f.port, token: TOKEN }));
      assertEquals(((await status()) as any).gateway.tools_known, 3);
      assertEquals(f.last().headers["x-mxp-token"], TOKEN);
      await call("graphify.find", { q: "x" }, { name: "viamod" });
      assertEquals(f.last().headers["x-mxp-token"], TOKEN + ".viamod");
      assertEquals(((await search("x", { limit: 2 })) as any).total_tools, 3);
    });
  })();
});

Deno.test("env url and token win over rest.json; url without scheme; child pair", async () => {
  const dir = Deno.makeTempDirSync();
  await withFake(async (f) => {
    Deno.writeTextFileSync(`${dir}/rest.json`, JSON.stringify({ pid: 1, port: 1, token: "ignored" }));
    await withEnv({ MXP_STATE: dir, MXP_REST_URL: `http://127.0.0.1:${f.port}`, MXP_REST_TOKEN: TOKEN }, async () => {
      assertEquals(((await status()) as any).gateway.version, "0.0.0");
    })();
    await withEnv({ MXP_REST_URL: `127.0.0.1:${f.port}`, MXP_REST_TOKEN: TOKEN }, async () => {
      assertEquals(((await status()) as any).gateway.version, "0.0.0");
    })();
    await withEnv({ MXP_REST: `127.0.0.1:${f.port}`, MXP_TOKEN: TOKEN + ".kid" }, async () => {
      await status();
      assertEquals(f.last().headers["x-mxp-token"], TOKEN + ".kid");
    })();
  });
});

Deno.test("missing, broken, incomplete and oversized rest.json", async () => {
  const dir = Deno.makeTempDirSync();
  await withEnv({ MXP_STATE: dir }, async () => {
    const e = await assertRejects(() => status(), MxpError);
    assertStringIncludes(e.message, dir);
    assertStringIncludes(e.message, "MXP_REST_URL");
    for (const content of ["{not json", JSON.stringify({ pid: 1 }), " ".repeat(100000)]) {
      Deno.writeTextFileSync(`${dir}/rest.json`, content);
      const e2 = await assertRejects(() => status(), MxpError);
      assertStringIncludes(e2.message, "rest.json");
    }
  })();
});

Deno.test("a non-loopback url is refused so the token stays here", async () => {
  await withEnv({ MXP_REST_URL: "http://example.com:80", MXP_REST_TOKEN: TOKEN }, async () => {
    const e = await assertRejects(() => status(), MxpError);
    assertStringIncludes(e.message, "loopback");
    assert(!e.message.includes(TOKEN));
  })();
});

Deno.test("a proxy in the environment is refused unless NO_PROXY lists 127.0.0.1", async () => {
  const keys = ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy", "NO_PROXY", "no_proxy"];
  const old = keys.map((k) => [k, Deno.env.get(k)] as const);
  keys.forEach((k) => Deno.env.delete(k));
  try {
    await withFake(async (f) => {
      Deno.env.set("HTTP_PROXY", "http://127.0.0.1:9");
      const e = await assertRejects(() => f.client().status(), MxpError);
      assertStringIncludes(e.message, "NO_PROXY");
      assertEquals(f.seen.length, 0);
      Deno.env.set("NO_PROXY", "example.com");
      await assertRejects(() => f.client().status(), MxpError);
    });
  } finally {
    for (const [k, v] of old) { if (v === undefined) Deno.env.delete(k); else Deno.env.set(k, v); }
  }
});

Deno.test("a redirect is not followed", async () => {
  const f = new Fake((_r) => new Response(null, { status: 302, headers: { location: "http://127.0.0.1:1/steal" } }));
  try {
    const e = await assertRejects(() => f.client().status(), MxpError);
    assertEquals(e.status, 302);
  } finally { await f.close(); }
});

Deno.test({
  name: "live: status and search against the running daemon (read-only)",
  ignore: Deno.env.get("MXP_LIVE") !== "1",
  fn: async () => {
    const s: any = await status();
    assert(typeof s.gateway.tools_known === "number");
    const r: any = await search("find", { limit: 3 });
    assert(r.hits.length <= 3);
  },
});
