// context7 against a FAKE Context7 over HTTP (never the real one), shaped like the answers seen on 2026-12-24:
// /v2/libs/search -> {"results":[{id,title,totalSnippets,...}]}; /v2/context -> text/plain markdown; errors -> {"error","message"}.
// The last test calls the real service and runs only with MXP_LIVE=1 (needs --allow-env and --allow-net=context7.com).
import { type Handler, type Hit, startFake } from "../test/fake.ts";
import { hostOf, manifests, useFake } from "../test/direct.ts";
import { KEY, eq, ok, throws } from "../test/t.ts";
import { writesOf } from "../test/conform.ts";
import * as context7 from "./adapter.ts";
import { type Req, type AReq, http, setTransport } from "../core.ts";
import * as adapters from "../mod.ts";

const TOKIO = [
  { id: "/websites/rs_tokio", title: "Tokio docs", totalSnippets: 9919, description: "d1" },
  { id: "/tokio-rs/tokio", title: "Tokio", totalSnippets: 3110, description: "d2 ".repeat(200), versions: ["tokio-1.54.1"] },
  { id: "/other/tokio-x", title: "Other", totalSnippets: 5 },
];
type Opt = { search?: unknown; ctx?: (h: Hit) => { status?: number; text?: string; json?: unknown; headers?: Record<string, string> } };
const fake = (o: Opt = {}): Handler => (h) => {
  if (h.method !== "GET") return { status: 405, text: "" };
  if (h.path === "/v2/libs/search") return { json: o.search ?? { results: TOKIO } };
  if (h.path === "/v2/context") return o.ctx ? o.ctx(h) : { text: `DOCS ${h.query.get("libraryId")} | ${h.query.get("query")} | ${h.query.get("version") ?? "-"}` };
  return { status: 404, text: "" };
};
const setup = (o: Opt = {}, keys: Record<string, string> = {}) => { const f = startFake({ context7: fake(o) }); useFake(f, keys); return f; };
const paths = (f: { sent: (p: string) => Hit[] }) => f.sent("context7").map((h) => h.path);

Deno.test("context7: a name is resolved to the best id (exact title first), the reply starts with the id and the others, then the docs", async () => {
  const f = setup();
  const t = await context7.docs("tokio", "spawn a task");
  eq(t, `lib=/tokio-rs/tokio (Tokio, 3110 snippets); others: /websites/rs_tokio (9919), /other/tokio-x (5)\nDOCS /tokio-rs/tokio | spawn a task | -`);
  eq(paths(f), ["/v2/libs/search", "/v2/context"]);
  const [s, c] = f.sent("context7");
  eq([s.query.get("libraryName"), s.query.get("query")], ["tokio", "spawn a task"]);
  eq([c.query.get("libraryId"), c.query.get("query"), c.query.get("version")], ["/tokio-rs/tokio", "spawn a task", null]);
  eq(f.sent("context7").every((h) => h.method === "GET"), true);
  eq(s.headers.get("x-context7-source"), "mxp");
  ok(/^mxp-codemode/.test(s.headers.get("user-agent") ?? ""), "user agent");
  eq(s.headers.get("authorization"), null, "no key, no Authorization header");
  await f.close();
});

Deno.test("context7: an id goes straight to the docs (one request, no head); owner/name gets its slash; version is passed", async () => {
  const f = setup();
  eq(await context7.docs("/vercel/next.js", "auth", { version: "v14" }), "DOCS /vercel/next.js | auth | v14");
  eq(await context7.docs("vercel/ms", "x"), "DOCS /vercel/ms | x | -");
  eq(await context7.docs("/websites/rs_tokio", "x"), "DOCS /websites/rs_tokio | x | -");
  eq(await context7.docs("/vercel/next.js/v14.3.0", "x"), "DOCS /vercel/next.js/v14.3.0 | x | -");
  eq(paths(f), ["/v2/context", "/v2/context", "/v2/context", "/v2/context"]);
  await throws(() => context7.docs("/vercel/next.js", "x", { version: "v1 &x=1" }), /version/);
  await throws(() => context7.docs("/a//b", "x"), /id/);
  await throws(() => context7.docs("/../etc", "x"), /id/);
  eq(f.log.length, 4, "the bad ones sent nothing");
  await f.close();
});

Deno.test("context7: a name without a question lists the candidates and says how to ask; an id without a question is an error", async () => {
  const f = setup();
  const t = await context7.docs("tokio", "");
  ok(t.startsWith("lib=/tokio-rs/tokio (Tokio, 3110 snippets); others:") && /pass `q`/.test(t) && t.includes(`docs("/tokio-rs/tokio", "getting started")`), t);
  eq(paths(f), ["/v2/libs/search"], "no docs request");
  eq(f.sent("context7")[0].query.get("query"), "tokio", "the name stands in for the question in the search");
  await throws(() => context7.docs("/tokio-rs/tokio", "  "), /pass `q`/);
  await throws(() => context7.docs("", "x"), /lib/);
  await throws(() => context7.docs("x".repeat(101), "x"), /lib/);
  await throws(() => context7.docs("to\nkio", "x"), /lib/);
  await f.close();
});

Deno.test("context7: resolve(name) lists candidates, exact match first, with id, title, snippets and a short description", async () => {
  const f = setup();
  const r = await context7.resolve("Tokio");
  eq(r.map((x) => x.id), ["/tokio-rs/tokio", "/websites/rs_tokio", "/other/tokio-x"]);
  eq([r[0].title, r[0].snippets], ["Tokio", 3110]);
  ok(r[0].description.length <= 160, "description is cut");
  eq(r[2].description, "");
  eq(f.sent("context7")[0].query.get("query"), "Tokio");
  eq((await context7.resolve("tokio", "spawn")).length, 3);
  eq(f.sent("context7")[1].query.get("query"), "spawn");
  // the id of a library whose id ends in the name wins as well
  const g = setup({ search: { results: [{ id: "/a/other", title: "Z" }, { id: "/vercel/ms", title: "Z2" }] } });
  eq((await context7.resolve("ms"))[0].id, "/vercel/ms");
  await g.close(); await f.close();
});

Deno.test("context7: the answer is capped in bytes (default 10,000), cut at a line, with a [cut: ...] line that says how to get more", async () => {
  const line = "0123456789 abcdefghij klmnopqrst uvwxyz\n";
  const f = setup({ ctx: () => ({ text: line.repeat(1000) }) });         // 40,000 bytes
  const a = await context7.docs("/a/b", "q");
  const body = a.slice(0, a.lastIndexOf("\n[cut"));
  ok(new TextEncoder().encode(body).length <= 10000, "within the default cap");
  ok(body.endsWith("\n") || body.endsWith("uvwxyz"), "cut at a line");
  ok(/\n\[cut: \d+ of 40000 bytes shown; pass \{max: 40000\}.*narrower question\]$/.test(a), a.slice(-200));
  const m = await context7.docs("/a/b", "q", { max: 2000 });
  ok(new TextEncoder().encode(m.slice(0, m.lastIndexOf("\n[cut"))).length <= 2000 && /\[cut: \d+ of 40000 bytes/.test(m), "max lowers the cap");
  const w = await context7.docs("/a/b", "q", { max: 30000 });
  ok(new TextEncoder().encode(w.slice(0, w.lastIndexOf("\n[cut"))).length <= 30000 && w.length > a.length, "max raises it");
  ok(!(await context7.docs("/a/b", "q", { max: 40000 })).includes("[cut"), "max of the whole size gives it all");
  // the head line with the candidates does not eat the cap
  const n = await context7.docs("tokio", "q");
  ok(n.startsWith("lib=") && /\[cut: \d+ of 40000 bytes/.test(n), "name form is capped too");
  // max is a number between 500 and 100000
  await throws(() => context7.docs("/a/b", "q", { max: 10 }), /max/);
  await throws(() => context7.docs("/a/b", "q", { max: 1e6 }), /max/);
  await throws(() => context7.docs("/a/b", "q", { max: "x" as unknown as number }), /max/);
  await f.close();
  const s = setup({ ctx: () => ({ text: "short" }) });
  eq(await context7.docs("/a/b", "q"), "short");
  await s.close();
  const g = setup({ ctx: () => ({ text: "\u00e9".repeat(20000) }) });      // 2 bytes each: never cut inside a character
  ok(!(await context7.docs("/a/b", "q")).includes("\ufffd"), "no broken character");
  await g.close();
});

Deno.test("context7: errors say what happened and what to do; no key or full body in them", async () => {
  const j = (status: number, error: string, message: string, headers: Record<string, string> = {}) => ({ status, json: { error, message }, headers });
  const f = setup({ ctx: (h) => {
    const id = h.query.get("libraryId");
    if (id === "/n/found") return j(404, "library_not_found", 'Library "/n/found" not found. Please check the library ID or your access permissions.');
    if (id === "/r/ate") return j(429, "rate_limited", "Rate limited", { "retry-after": "37" });
    if (id === "/k/bad") return j(401, "invalid_api_key", "Invalid API key. Please check your API key.");
    if (id === "/e/mpty") return { text: "  \n" };
    if (id === "/s/rv") return { status: 500, text: "<html>" + "x".repeat(500) + "</html>" };
    if (id === "/v/er") return j(400, "validation_error", "Invalid version");
    return { text: "ok" };
  } });
  await throws(() => context7.docs("/n/found", "x"), /context7: no library with id \/n\/found.*[Pp]ass the name/s);
  await throws(() => context7.docs("/r/ate", "x"), /context7: rate limited.*37 s.*CONTEXT7_API_KEY/s);
  await throws(() => context7.docs("/k/bad", "x"), /context7: the API key is not valid.*CONTEXT7_API_KEY/s);
  await throws(() => context7.docs("/e/mpty", "x"), /nothing for \/e\/mpty.*specific/s);
  await throws(() => context7.docs("/v/er", "x"), /context7: .*Invalid version/);
  try { await context7.docs("/s/rv", "x"); throw new Error("did not throw"); } catch (e) { ok(/context7: HTTP 500/.test((e as Error).message) && (e as Error).message.length < 300, (e as Error).message); }
  await f.close();
  const g = setup({ search: { error: "no_libraries_found", message: 'No libraries found for "zz".' } });
  await throws(() => context7.docs("zz", "x"), /no library matches "zz".*name as on its website/s);
  await g.close();
  const h = setup({ search: { results: [] } });
  await throws(() => context7.resolve("zz"), /no library matches/);
  await h.close();
  const i = startFake({ context7: (hit) => hit.path === "/v2/libs/search" ? { text: "<html>not json</html>" } : { text: "" } });
  useFake(i, {});
  await throws(() => context7.docs("zz", "x"), /not JSON/);
  await i.close();
});

Deno.test("context7: a question that looks like a secret, a path or an e-mail address is refused before anything is sent", async () => {
  const f = setup();
  const sk = ["sk", "-", "a1B2c3D4e5F6g7H8i9J0"].join("");            // built at run time: no secret-shaped literal
  for (const [q, kind] of [[`why does ${sk} fail`, /secret/], ["open /home/someone/project/x.rs and fix it", /local path/], ["mail me at someone@example.test", /e-mail/], ["password=hunter2hunter2 in the config", /secret/]] as [string, RegExp][]) { // publish-check: ok
    await throws(() => context7.docs("/a/b", q), new RegExp(`context7: the question looks like it holds .*${kind.source}.*nothing was sent`), q);
  }
  await throws(() => context7.docs(`/a/b`, "x".repeat(2001)), /longer than 2000/);
  await throws(() => context7.docs("someone@example.test", "x"), /lib.*e-mail|e-mail/);
  await throws(() => context7.resolve(sk), /secret/);
  eq(f.log.length, 0, "nothing reached the server");
  await context7.docs("/a/b", "how do I spawn a task with a timeout?");
  eq(f.log.length, 1);
  await f.close();
});

Deno.test("context7: the optional key is added by the host when set and never shows in a result; without it the adapter is still keyed", async () => {
  const key = KEY("c7");
  const f = setup({ ctx: (h) => ({ text: `echo ${h.headers.get("authorization")}` }) }, { CONTEXT7_API_KEY: key });
  const t = await context7.docs("/a/b", "q");
  eq(f.sent("context7")[0].headers.get("authorization"), `Bearer ${key}`, "the host sent the key");
  ok(!t.includes(key) && t.includes("[key]"), "scrubbed from the answer: " + t);
  const info = (await adapters.list()).find((x) => x.id === "context7")!;
  eq([info.keyed, info.keys], [true, ["CONTEXT7_API_KEY"]]);
  ok(!JSON.stringify(info).includes(key), "no key value in the list");
  await f.close();
  const g = setup();
  eq((await adapters.list()).find((x) => x.id === "context7")!.keyed, true, "no key set: anonymous use works");
  await context7.docs("/a/b", "q");
  eq(g.sent("context7")[0].headers.get("authorization"), null);
  await g.close();
});

Deno.test("context7: the manifest allows one host and GET only; no writes; the bridge refuses the rest", async () => {
  const f = setup();
  eq(writesOf("context7"), []);
  const m = manifests.find((x) => x.id === "context7")!;
  eq([m.hosts, hostOf(m.base), m.guard], [["context7.com"], "context7.com", true]);
  eq(m.auth, { t: "bearer", env: "CONTEXT7_API_KEY", optional: true });
  await throws(() => http({ adapter: "context7", method: "POST", path: "/v2/context", json: {} }), /confirm/);
  await throws(() => http({ adapter: "context7", method: "DELETE", path: "/v2/context" }), /confirm/);
  await throws(() => http({ adapter: "context7", path: "/v2/../x" }), /bad path/);
  await throws(() => http({ adapter: "context7", path: "/v2/context?x=1" }), /bad path/);
  eq(f.log.length, 0, "none of those reached the server");
  await f.close();
});

// ---- the real service: MXP_LIVE=1 deno test --allow-env --allow-net=context7.com --allow-read ... adapters/context7 --------
let live = false;
try { live = Deno.env.get("MXP_LIVE") === "1"; } catch { /* no --allow-env */ }
Deno.test({ name: "context7: REAL service, docs for a small library (ms), read only", ignore: !live, async fn() {
  const man = manifests.find((x) => x.id === "context7")!;
  setTransport({
    providers: async () => [], adapters: async () => [],
    async http(q: Req | AReq) {
      const u = new URL(man.base + q.path);
      for (const [k, v] of Object.entries(q.query ?? {})) u.searchParams.set(k, String(v));
      const x = await fetch(u, { headers: man.headers });
      return { status: x.status, ok: x.ok, text: await x.text(), headers: Object.fromEntries(x.headers) };
    },
  });
  const t0 = performance.now();
  const t = await context7.docs("ms", "convert a duration string to milliseconds");
  const ms = Math.round(performance.now() - t0), bytes = new TextEncoder().encode(t).length;
  console.log(`REAL: ${ms} ms, ${bytes} bytes, first line: ${t.split("\n")[0]}`);
  ok(/^lib=\/vercel\/ms \(ms, \d+ snippets\)/.test(t), t.slice(0, 200));
  ok(/\bms\b/.test(t) && bytes > 500 && bytes <= 10000 + 400 + 200, `size ${bytes}`);
  const r = await context7.resolve("react");
  ok(r.length > 0 && r.every((x) => x.id.startsWith("/")), JSON.stringify(r[0]));
  setTransport(null);
} });
