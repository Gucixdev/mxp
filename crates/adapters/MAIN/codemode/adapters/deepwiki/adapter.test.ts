// deepwiki against a FAKE MCP server over HTTP only (never the real one). The fake speaks MCP 2025-11-25 Streamable HTTP
// the way mcp.deepwiki.com was seen to answer (SSE, no session id) and the other forms the spec allows (plain JSON, a
// session id, a 404 for a dead session).
import { type Handler, type Hit, startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, ok, throws } from "../test/t.ts";
import { writesOf } from "../test/conform.ts";
import * as deepwiki from "./adapter.ts";
import { http } from "../core.ts";

type Opt = {
  sse?: boolean;                 // answer requests as an SSE stream (default) or as one JSON object
  session?: string;              // MCP-Session-Id minted at initialize
  version?: string;              // protocolVersion in the InitializeResult
  tool?: (name: string, args: Record<string, unknown>) => { text?: string; isError?: boolean; rpcError?: string; http?: number };
  dead?: { after: number };      // the session dies (404) after this many tools/call
};
const rpc = (h: Hit) => JSON.parse(h.body || "{}");

function mcp(o: Opt = {}) {
  let calls = 0;
  const fake: Handler = (h) => {
    if (h.method !== "POST" || h.path !== "/mcp") return { status: 405, text: "" };
    const m = rpc(h);
    const reply = (msg: unknown, headers: Record<string, string> = {}) => o.sse === false
      ? { json: msg, headers }
      : { text: `id: 0\ndata: \n\nevent: message\ndata: ${JSON.stringify({ jsonrpc: "2.0", method: "notifications/progress", params: {} })}\n\nevent: message\r\ndata: ${JSON.stringify(msg)}\r\n\r\n`, headers: { "content-type": "text/event-stream", ...headers } };
    if (m.method === "initialize") {
      return reply({ jsonrpc: "2.0", id: m.id, result: { protocolVersion: o.version ?? "2025-11-25", capabilities: { tools: {} }, serverInfo: { name: "Fake", version: "1" } } }, o.session ? { "mcp-session-id": o.session } : {});
    }
    if (o.session && h.headers.get("mcp-session-id") !== o.session) return { status: 400, text: "session required" };
    if (m.method === "notifications/initialized") return { status: 202, text: "" };
    if (m.method === "tools/call") {
      if (o.dead && calls++ >= o.dead.after) { o.dead = undefined; return { status: 404, text: "" }; }
      const dflt: NonNullable<Opt["tool"]> = (n, a) => ({ text: `${n}:${JSON.stringify(a)}` });
      const r = (o.tool ?? dflt)(m.params.name, m.params.arguments);
      if (r.rpcError) return reply({ jsonrpc: "2.0", id: m.id, error: { code: -32602, message: r.rpcError } });
      if (r.http) return { status: r.http, text: r.text };
      return reply({ jsonrpc: "2.0", id: m.id, result: { content: [{ type: "text", text: r.text ?? "" }], ...(r.isError ? { isError: true } : {}) } });
    }
    return reply({ jsonrpc: "2.0", id: m.id, error: { code: -32601, message: "method not found" } });
  };
  return fake;
}
const setup = (o: Opt = {}) => { const f = startFake({ deepwiki: mcp(o) }); useFake(f, {}); deepwiki.reset(); return f; };
const methods = (f: { sent: (p: string) => Hit[] }) => f.sent("deepwiki").map((h) => rpc(h).method);

Deno.test("deepwiki: structure over an SSE reply: initialize, initialized, tools/call with the spec headers", async () => {
  const f = setup();
  const t = await deepwiki.structure("denoland/deno");
  eq(t, `read_wiki_structure:{"repoName":"denoland/deno"}`);
  eq(methods(f), ["initialize", "notifications/initialized", "tools/call"]);
  const [i, n, c] = f.sent("deepwiki");
  eq(rpc(i).params.protocolVersion, "2025-11-25");
  eq(rpc(i).params.clientInfo.name, "mxp-codemode");
  ok(/application\/json/.test(i.headers.get("accept")!) && /text\/event-stream/.test(i.headers.get("accept")!), "Accept lists both");
  eq(n.headers.get("mcp-protocol-version"), "2025-11-25");
  eq(rpc(n).id, undefined, "a notification has no id");
  eq(c.headers.get("mcp-protocol-version"), "2025-11-25");
  eq(rpc(c).params.name, "read_wiki_structure");
  eq(i.headers.get("mcp-session-id"), null);
  eq(c.headers.get("mcp-session-id"), null, "no session id was minted, none is sent");
  eq(f.sent("deepwiki").every((h) => h.method === "POST" && h.path === "/mcp"), true, "only POST /mcp");
  await f.close();
});

Deno.test("deepwiki: a plain application/json reply works the same", async () => {
  const f = setup({ sse: false });
  eq(await deepwiki.ask("denoland/deno", "what is the runtime?"), `ask_wiki_question:{"repoName":"denoland/deno","question":"what is the runtime?"}`);
  eq(methods(f), ["initialize", "notifications/initialized", "tools/call"]);
  await f.close();
});

Deno.test("deepwiki: a session id is kept and sent; the handshake is made once per run; a dead session (404) starts a new one", async () => {
  const f = setup({ session: "sess-ABC-123", dead: { after: 2 } });
  await deepwiki.structure("denoland/deno");
  await deepwiki.contents("denoland/deno");
  eq(methods(f), ["initialize", "notifications/initialized", "tools/call", "tools/call"], "second call reuses the session");
  for (const h of f.sent("deepwiki").slice(1)) eq(h.headers.get("mcp-session-id"), "sess-ABC-123");
  // the next call gets 404: new initialize without the old id, then it works
  const before = f.log.length;
  eq((await deepwiki.ask("denoland/deno", "why?")).startsWith("ask_wiki_question"), true);
  eq(f.log.slice(before).map((h) => rpc(h).method), ["tools/call", "initialize", "notifications/initialized", "tools/call"]);
  eq(f.log[before + 1].headers.get("mcp-session-id"), null, "initialize carries no old id");
  await f.close();
});

Deno.test("deepwiki: errors are short and say what happened", async () => {
  let f = setup({ tool: () => ({ rpcError: "repo not indexed" }) });
  await throws(() => deepwiki.structure("denoland/deno"), /repo not indexed/);
  await f.close();
  f = setup({ tool: () => ({ text: "Repository not found: x/y", isError: true }) });
  await throws(() => deepwiki.contents("x/y"), /Repository not found/);
  await f.close();
  f = setup({ tool: () => ({ http: 429, text: "slow down" }) });
  await throws(() => deepwiki.ask("denoland/deno", "q?"), /rate limit.*429|429.*rate limit/i);
  await f.close();
  f = setup({ tool: () => ({ http: 500, text: "x".repeat(900) }) });
  try { await deepwiki.ask("denoland/deno", "q?"); throw new Error("no throw"); } catch (e) { ok(/500/.test(String((e as Error).message)) && (e as Error).message.length < 400, (e as Error).message); }
  await f.close();
  f = setup({ version: "1999-01-01" });
  await throws(() => deepwiki.structure("denoland/deno"), /1999-01-01/);
  eq(methods(f), ["initialize"], "stops after a version it does not speak");
  await f.close();
  f = setup({ session: "bad id with spaces" });
  await throws(() => deepwiki.structure("denoland/deno"), /session id/);
  await f.close();
});

Deno.test("deepwiki: repo is owner/name and nothing else; a bad one never reaches the network", async () => {
  const f = setup();
  const bad = ["", "deno", "denoland", "https://github.com/denoland/deno", "github.com/denoland/deno", "denoland/deno/extra", "denoland/deno?x=1", "denoland/deno#a", "../etc/passwd", "a/..", "a/.", " denoland/deno", "denoland/deno ", "denoland\\deno", "user@host/repo", "-bad/repo", "bad-/repo", "o/r\nx", "a".repeat(40) + "/r", "o/" + "r".repeat(101), "o/r%2e", "o/r;ls", "o/r name"];
  for (const r of bad) {
    await throws(() => deepwiki.structure(r), /owner\/name/, JSON.stringify(r));
    await throws(() => deepwiki.contents(r), /owner\/name/, JSON.stringify(r));
    await throws(() => deepwiki.ask(r, "what?"), /owner\/name/, JSON.stringify(r));
  }
  eq(f.log.length, 0);
  for (const r of ["denoland/deno", "facebook/react", "a/b", "o-1/r.js", "o/_x-y.z", "Some-Org/My_Repo.v2"]) await deepwiki.structure(r);
  await f.close();
});

Deno.test("deepwiki: a question that looks like a secret, a local path or an e-mail is refused before anything is sent", async () => {
  const f = setup();
  const AKIA = "AK" + "IA" + "ABCDEFGHIJKLMNOP";            // built at run time: no secret-shaped literal in the file
  const GH = "gh" + "p_" + "a1B2c3D4e5F6g7H8i9J0k1L2m3N4";
  const SK = "sk" + "-" + "proj1234567890abcdefghij";
  const cases: [string, RegExp][] = [
    [`how is ${AKIA} used?`, /secret/],
    [`my token ${GH} fails`, /secret/],
    [`key ${SK} here`, /secret/],
    ["pass" + "word = " + "hunter2hunter2 does not work", /secret/],
    ["api_" + "key: " + "abcdef123456", /secret/],
    ["-----BEGIN RSA PRIVATE " + "KEY----- MIIE", /secret/],
    ["Authorization: Bearer " + "abcdefghijklmnopqrstuvwxyz0123", /secret/],
    ["why does " + ["Zx9Qm2Lp7Rt4Vb8N", "c1Hd6Jf3Sg5Wk0Ya"].join("") + " fail", /secret/],
    ["see " + "/ho" + "me/someone/project/src/main.rs", /local path/],
    ["see ~/dev/project", /local path/],
    ["file C:\\Users\\someone\\x.txt", /local path/],
    ["mail me at someone@example.com", /e-mail/],
  ];
  for (const [q, re] of cases) await throws(() => deepwiki.ask("denoland/deno", q), re, q.slice(0, 30));
  eq(f.log.length, 0, "nothing was sent");
  // clean text with look-alikes passes: repo-relative paths, a commit hash, snake_case names, a version
  for (const q of ["How does src/runtime/mod.rs load ext/node/polyfills? commit 3f2a9c1d4b5e6f708192a3b4c5d6e7f8091a2b3c", "what does very_long_function_name_for_the_parser_step_two do in v1.2.3?"]) await deepwiki.ask("denoland/deno", q);
  await throws(() => deepwiki.ask("denoland/deno", "   "), /question/);
  await throws(() => deepwiki.ask("denoland/deno", "x".repeat(2001)), /2000/);
  await f.close();
});

Deno.test("deepwiki: the answer is capped, cut at a line, and says how to get more", async () => {
  const line = "0123456789 abcdefghij klmnopqrst uvwxyz\n";
  const big = line.repeat(1000);                                          // 40,000 bytes
  const f = setup({ tool: (n) => ({ text: n === "read_wiki_contents" ? "# Page: A\n" + big + "# Page: B\nsmall b\n" : big }) });
  const a = await deepwiki.ask("denoland/deno", "q?");
  const body = a.slice(0, a.lastIndexOf("\n[cut"));
  ok(new TextEncoder().encode(body).length <= deepwiki.CAP, "body within the cap");
  ok(body.endsWith("\n") || body.endsWith("uvwxyz"), "cut at a line");
  ok(/\n\[cut: \d+ of 4\d{4} bytes shown;.*narrower question/.test(a), a.slice(-200));
  const c = await deepwiki.contents("denoland/deno");
  ok(/\[cut:.*contents\(repo, "<topic>"\)/.test(c), c.slice(-200));
  eq((await deepwiki.structure("denoland/deno")).includes("[cut"), true);
  const s = setup({ tool: () => ({ text: "short" }) });
  eq(await deepwiki.ask("denoland/deno", "q?"), "short");
  await s.close();
  // multi-byte text is not cut inside a character
  const g = setup({ tool: () => ({ text: "\u00e9".repeat(20000) }) });
  const u = await deepwiki.ask("denoland/deno", "q?");
  ok(!u.includes("\ufffd"), "no broken character");
  await g.close();
  await f.close();
});

Deno.test("deepwiki: contents with a topic returns the matching sections only", async () => {
  const wiki = "# Page: Overview\nthe overview\n\n# Page: Runtime Architecture\nruntime text\n## Event loop\nloop text\n\n# Page: Testing\ntest text\n";
  const f = setup({ tool: () => ({ text: wiki }) });
  const r = await deepwiki.contents("denoland/deno", "runtime");
  ok(r.includes("runtime text") && r.includes("loop text") && !r.includes("test text") && !r.includes("the overview"), r);
  eq((await deepwiki.contents("denoland/deno", "TESTING")).includes("test text"), true, "case does not matter");
  await throws(() => deepwiki.contents("denoland/deno", "nope"), /no section.*Overview.*Runtime Architecture.*Testing/s);
  await throws(() => deepwiki.contents("denoland/deno", "x".repeat(201)), /topic/);
  eq((await deepwiki.contents("denoland/deno")).includes("the overview"), true);
  await f.close();
});

Deno.test("deepwiki: the manifest limits it to one host and POST /mcp; no writes; the bridge refuses the rest", async () => {
  const f = setup();
  eq(writesOf("deepwiki"), []);
  await throws(() => http({ adapter: "deepwiki", method: "POST", path: "/other", json: {} }), /confirm/);
  await throws(() => http({ adapter: "deepwiki", method: "PUT", path: "/other", json: {} }), /confirm/);
  await throws(() => http({ adapter: "deepwiki", path: "/mcp/../x" }), /bad path/);
  eq(f.log.length, 0, "none of those reached the server");
  await f.close();
});
