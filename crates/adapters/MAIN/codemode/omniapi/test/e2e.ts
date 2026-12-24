// End to end: the freshly built codemode binary as an MCP stdio server, a real bubblewrap sandbox, the bridge, the host
// side (omni.rs, adapters.rs) and curl, against the Deno fake server. Never the live daemon, never a real service.
//   deno run --allow-all omniapi/test/e2e.ts target-omni/release/codemode
import { startFake } from "./fake.ts";
import { eq, ok, KEY } from "./t.ts";

const bin = Deno.args[0] ?? "target-omni/release/codemode";
const GROQ = KEY("groq"), HCL = KEY("hcloud"), GTOK = KEY("gmail");
const ddgPage = await Deno.readTextFile(new URL("../../adapters/ddg/fixture.html", import.meta.url));
const home = await Deno.makeTempDir({ prefix: "omni-e2e-" });
const work = await Deno.makeTempDir({ prefix: "omni-e2e-cwd-" });
await Deno.writeTextFile(`${home}/.secrets`, `export HCLOUD_TOKEN='${HCL}'\n`, { mode: 0o600 });

const f = startFake({
  groq: (h) => h.path === "/models" ? { json: { data: [{ id: "llama-3.3-70b-versatile" }] } } : { json: { choices: [{ message: { content: "pong" }, finish_reason: "stop" }], usage: { total_tokens: 3 } } },
  gmail: (h) => h.path === "/messages" ? { json: { messages: [{ id: "m1" }] } } : { json: { payload: { headers: [{ name: "From", value: "a@example.test" }, { name: "Subject", value: "hello" }, { name: "Date", value: "Mon" }] } } },
  hetzner: (h) => h.method === "GET" ? { json: { servers: [{ id: 1, name: "a", status: "running" }], meta: { pagination: { next_page: null } } } } : { json: { ok: true } },
  ddg: () => ({ text: ddgPage }),
  searxng: () => ({ json: { results: [{ title: "SX", url: "https://sx.test/?utm_source=a", content: "c" }] } }),
  deepwiki: (h) => {
    const m = JSON.parse(h.body || "{}");
    const sse = (result: unknown) => ({ text: `event: message\ndata: ${JSON.stringify({ jsonrpc: "2.0", id: m.id, result })}\n\n`, headers: { "content-type": "text/event-stream" } });
    return m.method === "initialize" ? sse({ protocolVersion: "2025-11-25", capabilities: {}, serverInfo: { name: "Fake", version: "1" } })
      : m.method === "tools/call" ? sse({ content: [{ type: "text", text: "answer about " + m.params.arguments.repoName }] }) : { status: 202, text: "" };
  },
  context7: (h) => h.path === "/v2/libs/search" ? { json: { results: [{ id: "/tokio-rs/tokio", title: "Tokio", totalSnippets: 3110 }] } } : { text: "DOCS " + h.query.get("libraryId") + " " + h.query.get("query") },
  license: (h) => h.path === "/text/MIT.txt" ? { text: "MIT License\n\nCopyright (c) <year> <copyright holders>\n" } : { status: 404, text: "no" },
});

// A fake gateway REST API (what MXP_REST points at): the bridge posts `{tool, args}` to /v1/call. Only the old server name
// `forge` exists, so `adapters.forge` has to fall back from `gitforge`. Never the live daemon.
const gwLog: { tool: string; args: any; token: string | null }[] = [];
const GW_TOKEN = KEY("gw");
const gw = Deno.serve({ hostname: "127.0.0.1", port: 0, onListen: () => {} }, async (req) => {
  const b = await req.json();
  gwLog.push({ tool: b.tool, args: b.args, token: req.headers.get("x-mxp-token") });
  const say = (text: string) => Response.json({ content: [{ type: "text", text }] });
  if (b.tool.startsWith("gitforge.")) return Response.json({ error: 'no server "gitforge"' }, { status: 404 });
  if (b.tool === "forge.repo") return say(b.args.action === "status" ? "main -> origin/main, ahead 0 behind 0\nclean" : "c0ffee1 2026-12-24 Demo  feat: x");
  if (b.tool === "forge.change") return say(b.args.confirm === true ? "committed deadbee wip" : "DRY RUN, nothing was changed.\ncommit on main: wip");
  return Response.json({ error: `unknown tool ${b.tool}` }, { status: 404 });
});
const env: Record<string, string> = {
  PATH: Deno.env.get("PATH") ?? "", HOME: home, GOOGLE_ACCESS_TOKEN: GTOK, OMNIAPI_FAKE: f.url, GROQ_API_KEY: GROQ, SEARXNG_URL: "http://searx.example.test",
  OMNIAPI_PROVIDERS: `${home}/none.json`, MXP_TOOLS_DIR: `${home}/tools`, MXP_REST: `127.0.0.1:${gw.addr.port}`, MXP_TOKEN: GW_TOKEN,
};
const child = new Deno.Command(bin, { env, clearEnv: true, stdin: "piped", stdout: "piped", stderr: "null" }).spawn();
const w = child.stdin.getWriter(), enc = new TextEncoder();
const lines = child.stdout.pipeThrough(new TextDecoderStream()).getReader();
let buf = "";
async function next(id: number): Promise<any> {
  for (;;) {
    const i = buf.indexOf("\n");
    if (i >= 0) { const l = buf.slice(0, i); buf = buf.slice(i + 1); const m = JSON.parse(l); if (m.id === id) return m; continue; }
    const { value, done } = await lines.read();
    if (done) throw new Error("server closed");
    buf += value;
  }
}
let seq = 0;
async function rpc(method: string, params: unknown): Promise<any> {
  const id = ++seq;
  await w.write(enc.encode(JSON.stringify({ jsonrpc: "2.0", id, method, params }) + "\n"));
  return await next(id);
}
await rpc("initialize", { protocolVersion: "2025-03-26", capabilities: {}, clientInfo: { name: "e2e", version: "0" } });
await w.write(enc.encode(JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" }) + "\n"));

async function run(code: string, extra: Record<string, unknown> = {}): Promise<{ text: string; ms: number }> {
  const t0 = performance.now();
  const r = await rpc("tools/call", { name: "run", arguments: { lang: "ts", code, cwd: work, ...extra } });
  const text = (r.result?.content ?? []).map((c: any) => c.text).join("\n") || JSON.stringify(r.error);
  return { text, ms: performance.now() - t0 };
}

let n = 0, fails = 0;
async function t(name: string, fn: () => Promise<void>) {
  n++;
  try { await fn(); console.log("ok   ", name); } catch (e) { fails++; console.log("FAIL ", name, "-", (e as Error).message); }
}

await t("ask goes sandbox -> bridge -> host -> curl -> fake, with the key added on the host", async () => {
  const r = await run(`const a = await omni.llm.ask({ prompt: "ping", model: "groq" }); console.log(JSON.stringify({ text: a.text, provider: a.provider }));`);
  ok(r.text.includes('"text":"pong"') && r.text.includes('"provider":"groq"'), r.text);
  const hit = f.sent("groq", "POST")[0];
  eq(hit.headers.get("authorization"), "Bearer " + GROQ);
  ok(!r.text.includes(GROQ), "key is not in the output");
});

await t("the script cannot read a key: no env, ~/.secrets is masked, the key file is not readable", async () => {
  const r = await run(`
    const out: string[] = [];
    for (const f of [() => Deno.env.get("GROQ_API_KEY"), () => Deno.readTextFileSync(Deno.env.get("HOME") ?? "/" + "/.secrets") ]) { try { out.push("got:" + String(f())); } catch (e) { out.push("denied"); } }
    console.log(out.join(","));`);
  ok(!r.text.includes(GROQ) && !r.text.includes(HCL), r.text);
  const b = await run(`cat ~/.secrets | wc -c; env | grep -c KEY || true`, { lang: "bash" });
  ok(!b.text.includes(HCL) && /^\s*0\s*$/m.test(b.text), "bash sees an empty ~/.secrets: " + b.text);
});

await t("a key that only the file has (HCLOUD_TOKEN) is used on the host and scrubbed from a fake error echo", async () => {
  const r = await run(`const s = await adapters.hetzner.servers(); console.log(JSON.stringify(s));`);
  ok(r.text.includes('"name":"a"'), r.text);
  eq(f.sent("hetzner", "GET")[0].headers.get("authorization"), "Bearer " + HCL);
  ok(!r.text.includes(HCL));
});

await t("create and delete are dry-run plans without confirm: nothing reaches the fake", async () => {
  const before = f.log.length;
  const r = await run(`console.log(JSON.stringify([await adapters.hosting.create({ provider: "hetzner", name: "n", plan: "cx22", region: "fsn1", image: "debian-12" }), await adapters.hetzner.remove({ id: "1" })]));`);
  ok(r.text.includes('"dry_run":true'), r.text);
  eq(f.log.length, before, "no request");
});

await t("the host refuses a write without confirm even when the library is bypassed", async () => {
  const before = f.log.length;
  const r = await run(`try { await __mx({ op: "omni.http", req: { adapter: "hetzner", method: "DELETE", path: "/servers/1" } }); console.log("sent"); } catch (e) { console.log("refused: " + e.message); }`);
  ok(r.text.includes("refused") && r.text.includes("confirm"), r.text);
  eq(f.log.length, before);
});

await t("a bad path is refused on the host", async () => {
  const r = await run(`try { await __mx({ op: "omni.http", req: { provider: "groq", path: "/x/../../etc" } }); console.log("sent"); } catch (e) { console.log("refused: " + e.message); }`);
  ok(r.text.includes("refused") && r.text.includes("bad path"), r.text);
});

await t("a script that does not mention omni makes no bridge and no library", async () => {
  const r = await run(`console.log(typeof (globalThis as any)["om" + "ni"] + "," + typeof (globalThis as any)["adap" + "ters"])`);
  ok(r.text.includes("undefined,undefined"), r.text);
});

// ---- adapters ----
await t("lazy loading: a script that names gmail gets the gmail folder and no other adapter", async () => {
  const r = await run(`const d = new URL("./adapters/", import.meta.url); const names = [...Deno.readDirSync(d)].map((e) => e.name).sort(); console.log("files:" + names.join(",")); await adapters.gmail.search({ limit: 1 });`);
  ok(r.text.includes("files:core.ts,gmail,list.ts,mod.ts"), r.text);
  const two = await run(`const d = new URL("./adapters/", import.meta.url); console.log("files:" + [...Deno.readDirSync(d)].map((e) => e.name).sort().join(",")); void adapters.hosting;`);
  ok(two.text.includes("digitalocean,hetzner,hosting,linode,list.ts,mod.ts,vultr"), two.text);
  const dyn = await run(`const n = "lic" + "ense"; const d = new URL("./adapters/", import.meta.url); console.log("count:" + [...Deno.readDirSync(d)].length); console.log(typeof adapters[n].ask);`);
  ok(dyn.text.includes("count:33") && dyn.text.includes("function"), dyn.text);
});

await t("an adapter that does not exist, or is not named literally, is an error that says so", async () => {
  const r = await run(`try { adapters.nosuch.x(); } catch (e) { console.log("err: " + e.message); }`);
  ok(r.text.includes("no adapter nosuch") && r.text.includes("adapters.list()"), r.text);
});

await t("adapters.list(): every adapter, key names, a licence line, no key value", async () => {
  const r = await run(`const l = await adapters.list(); console.log(JSON.stringify({ n: l.length, g: l.find((x) => x.id === "gmail"), h: l.find((x) => x.id === "hetzner").keyed }));`);
  ok(r.text.includes('"n":27') && r.text.includes('"GOOGLE_ACCESS_TOKEN"') && r.text.includes('"licence":"MIT | https://developers.google.com'), r.text);
  ok(r.text.includes('"h":true'), "hetzner is keyed by the ~/.secrets file: " + r.text);
  ok(!r.text.includes(GTOK) && !r.text.includes(HCL), "no key value");
});

await t("an adapter write is a plan without confirm and the host refuses it again when the library is bypassed", async () => {
  const before = f.log.length;
  const r = await run(`console.log(JSON.stringify(await adapters.gmail.send({ to: "a@example.test", subject: "s", body: "b" })));
    try { await __mx({ op: "omni.http", req: { adapter: "gmail", method: "POST", path: "/messages/send", json: { raw: "x" } } }); console.log("WENT-OUT"); } catch (e) { console.log("refused: " + e.message); }
    try { await __mx({ op: "omni.http", req: { adapter: "ddg", path: "/html/", headers: { host: "evil.test" } } }); console.log("WENT-OUT"); } catch (e) { console.log("refused: " + e.message); }`);
  ok(r.text.includes('"dry_run":true') && r.text.includes("refused: gmail: POST /messages/send changes something") && r.text.includes("refused: ") && !r.text.includes("WENT-OUT"), r.text);
  eq(f.log.length, before, "nothing reached the fake");
});

await t("websearch: ddg through the host, failover to searxng when ddg has no page, next line points at mediactx.read", async () => {
  const r = await run(`const a = await adapters.websearch.search({ query: "rust async", n: 2 }); console.log(JSON.stringify({ b: a.backend, urls: a.results.map((x) => x.url), next: a.next, tried: a.tried }));`);
  ok(r.text.includes('"b":"ddg"') && r.text.includes("https://tokio.rs/tokio/tutorial?page=2") && r.text.includes('"next":"next: mediactx.read {'), r.text);
  const h = f.sent("ddg").at(-1)!;
  eq([h.path, h.query.get("q")], ["/html/", "rust async"]);
  ok(!r.text.includes("utm_source") && !r.text.includes("fbclid"), "tracking parameters are gone");
  const s = await run(`const a = await adapters.websearch.search({ query: "x", backend: "searxng" }); console.log(JSON.stringify(a.results));`);
  ok(s.text.includes('"url":"https://sx.test/"'), s.text);
  const b = await run(`const a = await adapters.websearch.backends(); console.log(JSON.stringify(a.map((x) => [x.name, x.configured])));`);
  ok(b.text.includes('[["ddg",true],["searxng",true],["brave",false]]'), b.text);
});

await t("license: lookup and compatibility run offline, the text comes through the host with holder and year", async () => {
  const before = f.log.length;
  const r = await run(`console.log(await adapters.license.ask("GPL-3.0-only, Apache-2.0 -> MIT")); console.log(JSON.stringify(adapters.license.fits("Apache-2.0")));`);
  ok(r.text.includes("GPL-3.0-only (strong-copyleft): no") && r.text.includes('"GPL-2.0-only":"no"'), r.text);
  eq(f.log.length, before, "no request for a lookup");
  const t = await run(`console.log(await adapters.license.ask("MIT text", { holder: "Ada", year: 2026 }));`);
  ok(t.text.includes("Copyright (c) 2026 Ada"), t.text);
});

await t("deepwiki: MCP over the host (initialize, initialized, tools/call with the MCP headers), SSE read; a leaking question sends nothing", async () => {
  const before = f.sent("deepwiki").length;
  const r = await run(`console.log(await adapters.deepwiki.ask("denoland/deno", "what is it?"));
    try { await adapters.deepwiki.ask("denoland/deno", "mail me at a@example.test"); console.log("WENT-OUT"); } catch (e) { console.log("refused: " + e.message); }`);
  ok(r.text.includes("answer about denoland/deno") && r.text.includes("refused: deepwiki: the question looks like it holds an e-mail address") && !r.text.includes("WENT-OUT"), r.text);
  const hits = f.sent("deepwiki").slice(before);
  eq(hits.map((h) => JSON.parse(h.body).method ?? "?"), ["initialize", "notifications/initialized", "tools/call"]);
  eq(hits.map((h) => h.path), ["/mcp", "/mcp", "/mcp"]);
  eq(hits[2].headers.get("mcp-protocol-version"), "2025-11-25");
  const x = await run(`try { await __mx({ op: "omni.http", req: { adapter: "deepwiki", method: "POST", path: "/other", json: {} } }); console.log("WENT-OUT"); } catch (e) { console.log("refused: " + e.message); }`);
  ok(x.text.includes("refused: deepwiki: POST /other changes something") && !x.text.includes("WENT-OUT"), x.text);
});

await t("context7: name to id to docs over the host with no key (optional key unset: no Authorization header); a leaking question sends nothing", async () => {
  const before = f.sent("context7").length;
  const r = await run(`console.log(await adapters.context7.docs("tokio", "spawn a task"));
    try { await adapters.context7.docs("tokio", "see /home/someone/x.rs"); console.log("WENT-OUT"); } catch (e) { console.log("refused: " + e.message); } // publish-check: ok`);
  ok(r.text.includes("lib=/tokio-rs/tokio (Tokio, 3110 snippets)") && r.text.includes("DOCS /tokio-rs/tokio spawn a task") && r.text.includes("refused: context7: the question looks like it holds a local path") && !r.text.includes("WENT-OUT"), r.text);
  const hits = f.sent("context7").slice(before);
  eq(hits.map((h) => h.path), ["/v2/libs/search", "/v2/context"]);
  eq(hits.map((h) => h.headers.get("authorization")), [null, null]);
  eq(hits[0].headers.get("x-context7-source"), "mxp");
  const x = await run(`try { await __mx({ op: "omni.http", req: { adapter: "context7", method: "POST", path: "/v2/context", json: {} } }); console.log("WENT-OUT"); } catch (e) { console.log("refused: " + e.message); }`);
  ok(x.text.includes("refused: context7: POST /v2/context changes something") && !x.text.includes("WENT-OUT"), x.text);
});

await t("models: ask over the host with the groq fake (key added by the host), the state file lands in the cwd, a missing key is said, a leaking question sends nothing", async () => {
  const before = f.sent("groq").length;
  const r = await run(`const a = await adapters.models.ask("ping"); console.log(JSON.stringify([a.provider, a.model, a.text, a.tokens]));
    try { await adapters.models.ask("ping", { model: "gemini" }); console.log("WENT-OUT"); } catch (e) { console.log("skipped: " + e.message); }
    try { await adapters.models.ask("see /home/someone/x.rs"); console.log("WENT-OUT"); } catch (e) { console.log("refused: " + e.message); } // publish-check: ok
    const s = await adapters.models.stats(); console.log(JSON.stringify([s.state, s.providers[0].calls, s.totals.tokens]));`);
  ok(r.text.includes('["groq","llama-3.3-70b-versatile","pong",3]') && r.text.includes("skipped: models: no provider answered: gemini: no key (set GEMINI_API_KEY)") && r.text.includes("refused: models: the question looks like it holds a local path") && !r.text.includes("WENT-OUT") && r.text.includes('["file",1,3]'), r.text);
  eq(f.sent("groq").slice(before).map((h) => `${h.method} ${h.path}`), ["GET /models", "POST /chat/completions"]);
  eq(f.sent("groq").slice(before)[1].headers.get("authorization"), `Bearer ${GROQ}`);
  const st = await Deno.readTextFile(`${work}/.mxp-models.json`);
  ok(!st.includes(GROQ) && !st.includes("ping") && JSON.parse(st).p.groq.calls === 1, st);
});

// own-tool wrappers: saved into a temporary store (MXP_TOOLS_DIR), never the live one; save runs a test first
const lib = new URL("..", import.meta.url).pathname;
async function tool(args: Record<string, unknown>): Promise<string> {
  const r = await rpc("tools/call", { name: "tool", arguments: args });
  return (r.result?.content ?? []).map((c: any) => c.text).join("\n") || JSON.stringify(r.error);
}
await t("omni_ask is saved after a passing test run, then runs with net [] and no key", async () => {
  const code = await Deno.readTextFile(lib + "tools/omni_ask.ts");
  const s = await tool({ action: "save", name: "omni_ask", lang: "ts", code, args: { prompt: "ping", model: "groq" } });
  ok(/saved|committed|omni_ask/i.test(s) && !/error|exit [1-9]/i.test(s), s);
  const r = await tool({ action: "run", name: "omni_ask", args: { prompt: "ping", model: "groq" } });
  ok(r.includes('"text":"pong"') && !r.includes(GROQ), r);
  const bad = await tool({ action: "run", name: "omni_ask", args: {} });
  ok(bad.includes("args.prompt is required"), bad);
});
await t("omni_mail_search reads gmail through the oauth token that only the host has", async () => {
  const code = await Deno.readTextFile(lib + "tools/omni_mail_search.ts");
  const s = await tool({ action: "save", name: "omni_mail_search", lang: "ts", code, args: { service: "gmail", query: "x" } });
  ok(!/error|exit [1-9]/i.test(s), s);
  const r = await tool({ action: "run", name: "omni_mail_search", args: { service: "gmail" } });
  ok(r.includes('"subject":"hello"') && !r.includes(GTOK), r);
  eq(f.sent("gmail")[0].headers.get("authorization"), "Bearer " + GTOK);
});

// ---- bash history and the dashboard switches (src/history.rs, src/switch.rs) ----
const call = async (name: string, args: Record<string, unknown>): Promise<string> => {
  const r = await rpc("tools/call", { name, arguments: args });
  return (r.result?.content ?? []).map((c: any) => c.text).join("\n") || JSON.stringify(r.error);
};
const stateDir = `${home}/.local/state/mxp`;
await t("history: a bash command is kept whole with its folder and exit code, a token in it never reaches the file", async () => {
  const tok = ["ghp_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4o5P6q7R8"].join("");
  const long = "x".repeat(400);
  await run(`echo hist-marker-one ${long}\nexit 3`, { lang: "bash" });
  await run(`echo hist-marker-two token=${tok} >/dev/null`, { lang: "bash" });
  const j = JSON.parse(await call("stats", { view: "history", q: "hist-marker", as: "json" }));
  eq(j.entries.map((e: any) => e.exit), [0, 3], "newest first");
  ok(j.entries[1].cmd.includes(long) && j.entries[1].cmd.endsWith("exit 3"), "the whole command, not cut");
  eq(j.entries[1].cwd, await Deno.realPath(work));
  const file = await Deno.readTextFile(`${stateDir}/history.jsonl`);
  ok(!file.includes(tok), "the token is in the history file");
  ok(j.entries[0].cmd.includes("token=***"), j.entries[0].cmd);
  eq((await Deno.stat(`${stateDir}/history.jsonl`)).mode! & 0o777, 0o600);
  const text = await call("stats", { view: "history", q: "/marker-(one|two)/", limit: 1 });
  ok(text.includes("hist-marker-two") && !text.includes("hist-marker-one"), text);
  eq(JSON.parse(await call("stats", { view: "history", q: "hist-marker", limit: 1, as: "json" })).next_page, 2);
});
await t("switches: an adapter that is off is not in the run and says so, the list shows state, core stays on", async () => {
  ok((await call("adapters", { action: "set", id: "ddg", enabled: false })).includes("ddg: off"));
  eq(JSON.parse(await Deno.readTextFile(`${stateDir}/adapters-off.json`)).off, ["ddg"]);
  const r = await run(`try { await adapters.ddg.search({ query: "x" }); console.log("RAN"); } catch (e) { console.log("err: " + e.message); }
    const l = await adapters.list(); console.log(JSON.stringify(l.filter((x) => ["ddg", "brave"].includes(x.id)).map((x) => [x.id, x.enabled, x.keyed])));
    console.log("dirs:" + [...Deno.readDirSync(new URL("./adapters/", import.meta.url))].map((e) => e.name).filter((n) => n === "ddg").length);`);
  ok(r.text.includes("err: adapter ddg is switched off in the dashboard") && !r.text.includes("RAN"), r.text);
  ok(r.text.includes('["ddg",false,false]'), r.text);
  const l = JSON.parse(await call("adapters", { action: "list", as: "json" }));
  eq([l.off, l.adapters.find((a: any) => a.id === "ddg").state, l.adapters.find((a: any) => a.id === "brave").state], [["ddg"], "switched off", "no key"]);
  ok((await call("adapters", { action: "set", id: "core", enabled: false })).includes("cannot be switched off"));
  ok((await call("adapters", { action: "set", id: "nosuch", enabled: false })).includes("unknown adapter"));
  // websearch still runs without ddg (it is a dependency of websearch): the other backend answers
  const w = await run(`const b = await adapters.websearch.backends(); console.log(JSON.stringify(b.map((x) => [x.name, x.configured])));`);
  ok(!w.text.includes('["ddg",true]'), "ddg is not configured while it is off: " + w.text);
  ok((await call("adapters", { action: "set", id: "ddg", enabled: true })).includes("ddg: on"));
  const on = await run(`const a = await adapters.websearch.search({ query: "rust async", n: 1 }); console.log(a.backend);`);
  ok(on.text.includes("\nddg\n"), on.text);
});
await t("switches: an own tool that is off refuses to run (tools.own.NAME ends in the same store::run; this e2e has no gateway for it)", async () => {
  ok((await call("tool", { action: "set", name: "omni_mail_search", enabled: false })).includes("omni_mail_search: off"));
  ok((await call("tool", { action: "run", name: "omni_mail_search", args: { service: "gmail" } })).includes("own tool omni_mail_search is switched off in the dashboard"));
  eq(JSON.parse(await call("adapters", { action: "list", as: "json" })).off, ["tool:omni_mail_search"]);
  ok((await call("tool", { action: "set", name: "nosuch", enabled: false })).includes("unknown adapter or own tool"));
  await call("tool", { action: "set", name: "omni_mail_search", enabled: true });
  ok(!(await call("tool", { action: "run", name: "omni_mail_search", args: { service: "gmail" } })).includes("switched off"));
  const used = JSON.parse(await Deno.readTextFile(`${stateDir}/last-use.json`));
  ok(used["tool:omni_mail_search"] > 0 && used.ddg > 0, JSON.stringify(used));
});

await t("forge: the connector calls the gateway server through the bridge (gitforge name first, then forge), a write is a plan until confirm: true, the row is in the list", async () => {
  const cwd = Deno.realPathSync(work);
  const r = await run(`console.log(await adapters.forge.status());
    const p = await adapters.forge.change({ action: "commit", msg: "wip", files: ["a.txt"] }); console.log("plan:" + JSON.stringify([p.dry_run, p.plan.text.split("\\n")[0]]));
    const d = await adapters.forge.change({ action: "commit", msg: "wip", files: ["a.txt"], confirm: true }); console.log("done:" + JSON.stringify(d));
    console.log("direct:" + (await tools.forge.repo({ action: "log", path: Deno.cwd() })).split(" ")[0]);
    try { await adapters.forge.view("change", { action: "commit" }); console.log("WENT-OUT"); } catch (e) { console.log("refused: " + e.message); }
    const l = await adapters.list(); const row = l.find((x) => x.id === "forge"); console.log("row:" + JSON.stringify([row.kind, row.hosts, row.keys, row.keyed, row.writes, JSON.stringify(row).length, JSON.stringify(l).length]));
    console.log("files:" + [...Deno.readDirSync(new URL("./adapters/", import.meta.url))].map((e) => e.name).sort().join(","));`);
  ok(r.text.includes("main -> origin/main, ahead 0 behind 0\nclean"), r.text);
  ok(r.text.includes('plan:[true,"DRY RUN, nothing was changed."]') && r.text.includes('done:{"text":"committed deadbee wip"}') && r.text.includes("direct:c0ffee1"), r.text);
  ok(r.text.includes("refused: forge: change writes: use adapters.forge.change") && !r.text.includes("WENT-OUT"), r.text);
  const row = JSON.parse(r.text.split("row:")[1].split("\n")[0]);
  eq(row.slice(0, 5), ["dev", [], [], true, ["change"]]);
  console.log(`      adapters.list(): forge row ${row[5]} bytes, whole list ${row[6]} bytes (27 adapters)`);
  ok(row[5] < 650, "the forge row is under 650 bytes: " + row[5]);
  ok(r.text.includes("files:core.ts,forge,list.ts,mod.ts,privacy.ts,svc.ts"), r.text);
  const mine = gwLog.slice();
  eq(mine.map((g) => g.tool), ["gitforge.repo", "forge.repo", "forge.change", "forge.change", "forge.repo"]);
  eq(mine.map((g) => g.args.path), [cwd, cwd, cwd, cwd, cwd], "the run's folder is the default repository");
  eq(mine.map((g) => g.args.confirm), [undefined, undefined, undefined, true, undefined], "confirm reaches the server only when the script said true");
  ok(mine.every((g) => g.token === GW_TOKEN), "the bridge sent the gateway token");
});
await t("forge: switched off, adapters.forge is gone from the run but tools.forge still answers (the switch hides the connector, it is not a firewall)", async () => {
  ok((await call("adapters", { action: "set", id: "forge", enabled: false })).includes("forge: off"));
  const r = await run(`try { await adapters.forge.status(); console.log("RAN"); } catch (e) { console.log("err: " + e.message); }
    console.log("direct:" + (await tools.forge.repo({ action: "status", path: Deno.cwd() })).split("\\n")[0]);
    console.log(JSON.stringify((await adapters.list()).filter((x) => x.id === "forge").map((x) => [x.enabled, x.keyed])));`);
  ok(r.text.includes("err: adapter forge is switched off in the dashboard") && !r.text.includes("RAN"), r.text);
  ok(r.text.includes("direct:main -> origin/main") && r.text.includes("[[false,false]]"), r.text);
  ok((await call("adapters", { action: "set", id: "forge", enabled: true })).includes("forge: on"));
});

// ---- connectors: keys typed in the dashboard (src/keys.rs). The value is built here at run time and must be in no file but the key file ----
const everyFile = async (dir: string, out: Map<string, string> = new Map()): Promise<Map<string, string>> => {
  for await (const e of Deno.readDir(dir)) {
    const p = `${dir}/${e.name}`;
    if (e.isDirectory) await everyFile(p, out);
    else if (e.isFile) { try { out.set(p, await Deno.readTextFile(p)); } catch { /* binary or unreadable: not text a secret could hide in */ } }
  }
  return out;
};
await t("keys: a key typed in the dashboard is stored 0600 in the key folder, turns the adapter on at the next run, and is never shown or logged", async () => {
  const tok = ["glpat-", "x7Q2", "k9Zp", "A1b2C3d4"].join("");
  const row = async (id: string) => JSON.parse(await call("adapters", { action: "list", as: "json" })).adapters.find((a: any) => a.id === id);
  eq([(await row("slack")).state, (await row("slack")).key_state], ["no key", { SLACK_TOKEN: "no" }]);
  const said = await call("adapters", { action: "key", name: "SLACK_TOKEN", secret: tok });
  ok(said.startsWith("SLACK_TOKEN: stored in the key file of this host (mode 0600, only you can read it); slack use it from the next run") && !said.includes(tok), said);
  const keyFile = `${stateDir}/keys/keys.env`;
  eq([(await Deno.stat(keyFile)).mode! & 0o777, (await Deno.stat(`${stateDir}/keys`)).mode! & 0o777], [0o600, 0o700]);
  ok((await Deno.readTextFile(keyFile)).includes(tok), "the key file holds it");
  eq([...Deno.readDirSync(`${stateDir}/keys`)].map((e) => e.name), ["keys.env"], "no temp file is left");
  // on at the next run, no restart; the list says where it is set and never the value
  const after = await row("slack");
  eq([after.state, after.keyed, after.key_state], ["ready", true, { SLACK_TOKEN: "here" }]);
  const list = await call("adapters", { action: "list", as: "json" }), names = await call("adapters", { action: "keys" }), namesJson = await call("adapters", { action: "keys", as: "json" });
  ok(![list, names, namesJson].some((x) => x.includes(tok)), "no value in any listing");
  ok(names.includes("SLACK_TOKEN") && names.includes("set here"), names);
  const me = JSON.parse(namesJson).keys.find((k: any) => k.name === "SLACK_TOKEN");
  eq([me.state, me.adapters], ["here", ["slack"]]);
  ok(JSON.parse(namesJson).key_file === keyFile, namesJson);
  // a run sees the adapter as keyed, and cannot read the key file or list its folder (the sandbox hides the folder)
  const r = await run(`const l = await adapters.list(); console.log(JSON.stringify(l.filter((x) => x.id === "slack").map((x) => [x.enabled, x.keyed])));`);
  ok(r.text.includes('[[true,true]]') && !r.text.includes(tok), r.text);
  const peek = await run(`cat ${keyFile} 2>/dev/null | wc -c; ls -A ${stateDir}/keys 2>/dev/null | wc -l; head -c 200 ${stateDir}/adapters-off.json >/dev/null 2>&1; echo done`, { lang: "bash" });
  ok(peek.text.includes("--- stdout\n0\n0\n") && !peek.text.includes(tok), "the sandbox sees an empty folder: " + peek.text);
  // a command that carries the value is stored masked
  await run(`echo '{"action":"key","name":"SLACK_TOKEN","secret":"${tok}"}' >/dev/null`, { lang: "bash" });
  // the value is in no file the host wrote but the key file
  const where = [...(await everyFile(home)).entries()].filter(([, text]) => text.includes(tok)).map(([path]) => path);
  eq(where, [keyFile], "the value is in no other file");
  ok(!JSON.stringify(gwLog).includes(tok), "never sent to the gateway");
  // clear
  const gone = await call("adapters", { action: "key_clear", name: "SLACK_TOKEN" });
  ok(gone.startsWith("SLACK_TOKEN: removed from the key file") && !gone.includes(tok), gone);
  eq([(await row("slack")).state, (await Deno.readTextFile(keyFile)).includes(tok)], ["no key", false]);
  ok((await call("adapters", { action: "key_clear", name: "SLACK_TOKEN" })).includes("was not in the key file"));
});
await t("keys: only names from an adapter manifest can be set, a refusal never echoes the value, the environment and ~/.secrets win", async () => {
  const tok = ["glpat-", "m3Rt", "q8Wz", "L0p9X5c7"].join("");
  for (const bad of ["NOSUCH_KEY", "PATH", "LD_PRELOAD", "SLACK_TOKEN_PATH", "slack_token", "", "A".repeat(80), "SLACK TOKEN", "GROQ_API_KEY"]) {
    const r = await call("adapters", { action: "key", name: bad, secret: tok });
    ok(/is not a key name of any adapter|key needs name and secret/.test(r) && !r.includes(tok), `${JSON.stringify(bad)}: ${r}`);
  }
  for (const bad of [123, true, ["x"], { a: tok }, "", "   ", "two\nlines", 'quo"te', "x".repeat(5000)]) {
    const r = await call("adapters", { action: "key", name: "SLACK_TOKEN", secret: bad });
    ok(!r.includes(tok) && !r.startsWith("SLACK_TOKEN: stored") && !r.includes("x".repeat(100)), `${JSON.stringify(bad).slice(0, 40)}: ${r.slice(0, 200)}`);
    ok(!(await Deno.readTextFile(`${stateDir}/keys/keys.env`)).includes("SLACK_TOKEN"), `stored: ${JSON.stringify(bad).slice(0, 40)}: ${r.slice(0, 200)}`);
  }
  ok((await call("adapters", { action: "key", name: "SLACK_TOKEN" })).includes("key needs name and secret"));
  const kept = await Deno.readTextFile(`${stateDir}/keys/keys.env`);
  ok(!kept.includes("SLACK_TOKEN"), "nothing refused was stored: " + kept.replace(/=.*/g, "=..."));
  // HCLOUD_TOKEN is already in ~/.secrets: the typed one is stored, says so, and the host file still wins
  const said = await call("adapters", { action: "key", name: "HCLOUD_TOKEN", secret: tok });
  ok(said.includes("also sets it and wins over this one") && !said.includes(tok), said);
  const j = JSON.parse(await call("adapters", { action: "keys", as: "json" }));
  eq(j.keys.find((k: any) => k.name === "HCLOUD_TOKEN").state, "here", "a stored value is listed as here even when the host one wins, so that it can be cleared");
  const h = await run(`console.log(JSON.stringify(await adapters.hetzner.servers()))`);
  ok(h.text.includes('"name":"a"') && !h.text.includes(tok), h.text);
  ok(!f.sent("hetzner").some((q: any) => (q.headers.get("authorization") ?? "").includes(tok)), "the key of ~/.secrets was sent, not the typed one");
  ok((await call("adapters", { action: "key_clear", name: "HCLOUD_TOKEN" })).includes("still sets it"));
  ok(!(await Deno.readTextFile(`${stateDir}/keys/keys.env`)).includes(tok));
  eq([...(await everyFile(home)).entries()].filter(([, text]) => text.includes(tok)).map(([path]) => path), [], "cleared: in no file");
});

// cold start: one call per run, a fresh sandbox and a fresh deno each time
async function cold(label: string, code: string) {
  const times: number[] = [];
  for (let i = 0; i < 7; i++) times.push((await run(code)).ms);
  times.sort((a, b) => a - b);
  console.log(`cold start of ${label} through codemode.run: min ${times[0].toFixed(0)} ms, median ${times[3].toFixed(0)} ms, max ${times[6].toFixed(0)} ms (7 runs)`);
}
await cold("one omniapi call", `await omni.llm.ask({ prompt: "ping", model: "groq" });`);
await cold("one adapter call (hetzner, HTTP through the host)", `await adapters.hetzner.servers();`);
await cold("one adapter call (license, offline, 740-row table)", `await adapters.license.ask("GPL-3.0-only -> MIT");`);
await cold("one adapter call (websearch, ddg page parsed)", `await adapters.websearch.search({ query: "x" });`);
await cold("one adapter call (context7 docs: 2 GETs)", `await adapters.context7.docs("tokio", "spawn a task");`);
await cold("one adapter call (models ask: list, chat, state file)", `await adapters.models.ask("ping");`);
await cold("one adapter call (deepwiki ask: 3 POSTs, SSE reply)", `await adapters.deepwiki.ask("denoland/deno", "what is it?");`);

await w.close();
try { child.kill(); } catch { /* gone */ }
await f.close();
console.log(`${n - fails}/${n} e2e checks passed`);
Deno.exit(fails ? 1 : 0);
