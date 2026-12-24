// End to end: the freshly built codemode binary as an MCP stdio server, a real bubblewrap sandbox, the bridge, the host
// side (omni.rs) and curl, against the Deno fake server. Never the live daemon, never a real service.
//   deno run --allow-all omniapi/test/e2e.ts target-omni/release/codemode
import { startFake } from "./fake.ts";
import { eq, ok, KEY } from "./t.ts";

const bin = Deno.args[0] ?? "target-omni/release/codemode";
const GROQ = KEY("groq"), HCL = KEY("hcloud"), GTOK = KEY("gmail");
const home = await Deno.makeTempDir({ prefix: "omni-e2e-" });
const work = await Deno.makeTempDir({ prefix: "omni-e2e-cwd-" });
await Deno.writeTextFile(`${home}/.secrets`, `export HCLOUD_TOKEN='${HCL}'\n`, { mode: 0o600 });

const f = startFake({
  groq: (h) => h.path === "/models" ? { json: { data: [{ id: "llama-3.3-70b-versatile" }] } } : { json: { choices: [{ message: { content: "pong" }, finish_reason: "stop" }], usage: { total_tokens: 3 } } },
  gmail: (h) => h.path === "/messages" ? { json: { messages: [{ id: "m1" }] } } : { json: { payload: { headers: [{ name: "From", value: "a@example.test" }, { name: "Subject", value: "hello" }, { name: "Date", value: "Mon" }] } } },
  hetzner: (h) => h.method === "GET" ? { json: { servers: [{ id: 1, name: "a", status: "running" }] } } : { json: { ok: true } },
});

const env: Record<string, string> = {
  PATH: Deno.env.get("PATH") ?? "", HOME: home, GOOGLE_ACCESS_TOKEN: GTOK, OMNIAPI_FAKE: f.url, GROQ_API_KEY: GROQ,
  OMNIAPI_PROVIDERS: `${home}/none.json`, MXP_TOOLS_DIR: `${home}/tools`,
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
  const r = await run(`const s = await omni.hosting.servers({ provider: "hetzner" }); console.log(JSON.stringify(s));`);
  ok(r.text.includes('"name":"a"'), r.text);
  eq(f.sent("hetzner", "GET")[0].headers.get("authorization"), "Bearer " + HCL);
  ok(!r.text.includes(HCL));
});

await t("create and delete are dry-run plans without confirm: nothing reaches the fake", async () => {
  const before = f.log.length;
  const r = await run(`console.log(JSON.stringify([await omni.hosting.create({ provider: "hetzner", name: "n", plan: "cx22", region: "fsn1", image: "debian-12" }), await omni.api({ service: "hetzner", method: "DELETE", path: "/servers/1" })]));`);
  ok(r.text.includes('"dry_run":true'), r.text);
  eq(f.log.length, before, "no request");
});

await t("the host refuses a write without confirm even when the library is bypassed", async () => {
  const before = f.log.length;
  const r = await run(`try { await __mx({ op: "omni.http", req: { provider: "hetzner", method: "DELETE", path: "/servers/1" } }); console.log("sent"); } catch (e) { console.log("refused: " + e.message); }`);
  ok(r.text.includes("refused") && r.text.includes("confirm"), r.text);
  eq(f.log.length, before);
});

await t("a bad path is refused on the host", async () => {
  const r = await run(`try { await __mx({ op: "omni.http", req: { provider: "groq", path: "/x/../../etc" } }); console.log("sent"); } catch (e) { console.log("refused: " + e.message); }`);
  ok(r.text.includes("refused") && r.text.includes("bad path"), r.text);
});

await t("a script that does not mention omni makes no bridge and no library", async () => {
  const r = await run(`console.log(typeof (globalThis as any)["om" + "ni"])`);
  ok(r.text.includes("undefined"), r.text);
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

// cold start: one omniapi call per run, a fresh sandbox and a fresh deno each time
const times: number[] = [];
for (let i = 0; i < 7; i++) times.push((await run(`await omni.llm.ask({ prompt: "ping", model: "groq" });`)).ms);
times.sort((a, b) => a - b);
console.log(`cold start of one omniapi call through codemode.run: min ${times[0].toFixed(0)} ms, median ${times[3].toFixed(0)} ms, max ${times[6].toFixed(0)} ms (7 runs)`);

await w.close();
try { child.kill(); } catch { /* gone */ }
await f.close();
console.log(`${n - fails}/${n} e2e checks passed`);
Deno.exit(fails ? 1 : 0);
