// models against FAKE providers over HTTP (never the real ones, no real key). The shapes follow the providers' own docs
// as read on 2026-12-24: OpenAI-style POST /chat/completions -> {choices:[{message:{content},finish_reason}],usage},
// GET /models -> {data:[{id}]} (Gemini ids may start with "models/"; OpenRouter rows carry pricing), 429 with Retry-After
// and x-ratelimit-* headers. Time is a fake clock; the state file lives in a temp directory.
import { type Handler, type Hit, startFake } from "../test/fake.ts";
import { hostOf, manifests, useFake } from "../test/direct.ts";
import { KEY, eq, ok, throws } from "../test/t.ts";
import { writesOf } from "../test/conform.ts";
import * as models from "./adapter.ts";
import * as adapters from "../mod.ts";

const NAMES = ["groq", "gemini", "openrouter", "sambanova", "cerebras", "nvidia"];
const ENV: Record<string, string> = { groq: "GROQ_API_KEY", gemini: "GEMINI_API_KEY", openrouter: "OPENROUTER_API_KEY", sambanova: "SAMBANOVA_API_KEY", cerebras: "CEREBRAS_API_KEY", nvidia: "NVIDIA_API_KEY" };
const keysFor = (names: string[]) => Object.fromEntries(names.map((n) => [ENV[n], KEY(n)]));
const ALL = keysFor(NAMES);

type R = { status?: number; json?: unknown; text?: string; headers?: Record<string, string> };
type Opt = { list?: unknown; chat?: (h: Hit) => R | Promise<R>; text?: string };
/** A provider that lists `list` and answers every chat with `text` (or by `chat`). */
const prov = (o: Opt = {}): Handler => (h) => {
  if (h.method === "GET" && h.path === "/models") return { json: o.list ?? { data: [{ id: "model-a-70b" }, { id: "whisper-large-v3" }, { id: "small-8b" }, { id: "free-b-70b:free" }] } };
  if (h.method === "POST" && h.path === "/chat/completions") {
    if (o.chat) return o.chat(h);
    return { json: { choices: [{ message: { content: o.text ?? "hello" }, finish_reason: "stop" }], usage: { total_tokens: 42 } }, headers: { "x-ratelimit-remaining-requests": "99", "x-ratelimit-limit-requests": "100" } };
  }
  return { status: 404, text: "" };
};
const limited = (retry?: string) => prov({ chat: () => ({ status: 429, json: { error: { message: "rate limit" } }, headers: retry ? { "retry-after": retry } as Record<string, string> : {} as Record<string, string> }) });
const chatsTo = (f: { sent: (p: string, m?: string) => Hit[] }, p: string) => f.sent(p, "POST").length;

let clock = 1_700_000_000_000;
function setup(routes: Record<string, Handler>, keys: Record<string, string> = ALL, state: string | null = null) {
  const f = startFake(routes);
  useFake(f, keys);
  clock = 1_700_000_000_000;
  models.configure({ state, now: () => clock });
  return f;
}

Deno.test("models: the first provider in table order answers; the others get no request", async () => {
  const f = setup(Object.fromEntries(NAMES.map((n) => [n, prov({ text: `from ${n}` })])));
  const r = await models.ask("what is a monad?");
  eq([r.provider, r.text, r.tokens, r.truncated], ["groq", "from groq", 42, false]);
  eq(r.model, "model-a-70b", "whisper is not a chat model; the 70b one ranks above the 8b one");
  eq(f.log.map((h) => `${h.provider} ${h.method} ${h.path}`), ["groq GET /models", "groq POST /chat/completions"]);
  eq(r.tried, [{ provider: "groq", model: "model-a-70b", ok: true }]);
  const body = JSON.parse(f.sent("groq", "POST")[0].body);
  eq([body.model, body.messages], ["model-a-70b", [{ role: "user", content: "what is a monad?" }]]);
  eq(f.sent("groq", "POST")[0].headers.get("authorization"), `Bearer ${KEY("groq")}`);
  await f.close();
});

Deno.test("models: failover goes down the table in order and stops at the first answer", async () => {
  const f = setup({ groq: prov({ chat: () => ({ status: 500, text: "boom" }) }), gemini: limited(), openrouter: prov({ text: "third" }), sambanova: prov({ text: "never" }) });
  const r = await models.ask("q");
  eq([r.provider, r.text], ["openrouter", "third"]);
  eq(r.tried.map((t) => `${t.provider}:${t.ok}`), ["groq:false", "gemini:false", "openrouter:true"]);
  eq(f.log.filter((h) => h.method === "POST").map((h) => h.provider), ["groq", "gemini", "openrouter"]);
  eq(f.sent("sambanova").length, 0);
  await f.close();
});

Deno.test("models: a 429 moves to the next provider and rests the first for Retry-After seconds, without asking it again", async () => {
  const f = setup({ groq: limited("17"), gemini: prov({ text: "second" }) });
  const a = await models.ask("q");
  eq([a.provider, a.tried[0].ok, /429/.test(a.tried[0].error ?? "")], ["gemini", false, true]);
  const b = await models.budget();
  const g = b.providers.find((p) => p.provider === "groq")!;
  eq([g.ready, g.rest_s, g.rest_why], [false, 17, "rate limited (HTTP 429)"]);
  const hits = chatsTo(f, "groq");
  clock += 5_000;
  const c = await models.ask("q again");
  eq([c.provider, chatsTo(f, "groq")], ["gemini", hits]);
  eq(c.skipped.find((s) => s.provider === "groq")?.why, "resting 12 s (rate limited (HTTP 429))");
  clock += 13_000;
  await models.ask("q third");
  eq(chatsTo(f, "groq"), hits + 1, "after the rest it is asked again");
  await f.close();
});

Deno.test("models: no Retry-After rests 60 s, a day limit in the message 1 h, a huge Retry-After is cut to 600 s", async () => {
  const f = setup({
    groq: limited(), gemini: prov({ chat: () => ({ status: 429, json: { error: { message: "Quota exceeded: 50 requests per day" } } }) }),
    openrouter: limited("99999"), sambanova: prov(),
  });
  await models.ask("q");
  const rest = Object.fromEntries((await models.budget()).providers.map((p) => [p.provider, p.rest_s]));
  eq([rest.groq, rest.gemini, rest.openrouter], [60, 3600, 600]);
  await f.close();
});

Deno.test("models: a missing key skips the provider with a clear message and sends nothing to it", async () => {
  const f = setup({ groq: prov(), gemini: prov({ text: "g" }) }, keysFor(["gemini"]));
  const r = await models.ask("q");
  eq(r.provider, "gemini");
  eq(r.skipped.find((s) => s.provider === "groq"), { provider: "groq", why: "no key (set GROQ_API_KEY)" });
  eq(f.sent("groq").length, 0);
  await f.close();
  const g = setup({}, {});
  await throws(() => models.ask("q"), /no provider answered.*groq: no key \(set GROQ_API_KEY\).*nvidia: no key \(set NVIDIA_API_KEY\)/s);
  eq(g.log.length, 0);
  await g.close();
});

Deno.test("models: 401 and 402 rest the provider for an hour as key rejected, then the next one answers", async () => {
  const f = setup({ groq: prov({ chat: () => ({ status: 401, json: { error: { message: "invalid key" } } }) }), gemini: prov({ chat: () => ({ status: 402, text: "credits" }) }), openrouter: prov({ text: "ok" }) });
  const r = await models.ask("q");
  eq(r.provider, "openrouter");
  const b = (await models.budget()).providers;
  eq([b[0].rest_s, b[0].rest_why, b[1].rest_s, b[1].rest_why], [3600, "key rejected (HTTP 401)", 3600, "key rejected (HTTP 402)"]);
  await f.close();
});

Deno.test("models: a connection error or 5xx rests 30 s; an empty answer tries the next model of the same provider", async () => {
  let n = 0;
  const f = setup({
    groq: prov({ list: { data: [{ id: "big-120b" }, { id: "mid-70b" }] }, chat: () => (++n === 1 ? { json: { choices: [{ message: { content: "" }, finish_reason: "stop" }] } } : { json: { choices: [{ message: { content: "second model" }, finish_reason: "stop" }], usage: { prompt_tokens: 3, completion_tokens: 4 } } }) }),
    gemini: prov({ chat: () => ({ status: 503, text: "down" }) }),
  });
  const r = await models.ask("q");
  eq([r.provider, r.text, r.tokens], ["groq", "second model", 7]);
  eq(r.tried.map((t) => `${t.model}:${t.ok}`), ["big-120b:false", "mid-70b:true"]);
  eq(r.tried[0].error, "empty answer");
  await f.close();
  const g = setup({ groq: prov({ chat: () => ({ status: 503, text: "down" }) }), gemini: prov() });
  await models.ask("q");
  eq((await models.budget()).providers[0].rest_s, 30);
  await g.close();
});

Deno.test("models: a per-call timeout moves on to the next provider", async () => {
  const f = setup({ groq: prov({ chat: async () => { await new Promise((r) => setTimeout(r, 1300)); return { json: { choices: [{ message: { content: "late" } }] } }; } }), gemini: prov({ text: "fast" }) });
  const t0 = performance.now();
  const r = await models.ask("q", { timeout_s: 1 });
  eq([r.provider, r.text], ["gemini", "fast"]);
  ok(/timed out after 1 s/.test(r.tried[0].error ?? ""), String(r.tried[0].error));
  const dt = performance.now() - t0;
  ok(dt < 1250, `did not wait for the slow answer (${Math.round(dt)} ms)`);
  await new Promise((r) => setTimeout(r, 500)); // let the abandoned request finish before the server closes
  await f.close();
  await throws(() => models.ask("q", { timeout_s: 0 }), /timeout_s/);
});

Deno.test("models: the answer is cut at 12,000 bytes by default with a [cut: ...] footer; max raises or lowers it", async () => {
  const long = Array.from({ length: 600 }, (_, i) => `line ${i} ${"x".repeat(30)}`).join("\n");
  const f = setup({ groq: prov({ text: long }) });
  const r = await models.ask("q");
  const size = new TextEncoder().encode(long).length;
  ok(r.text.length < 12_300 && /\n\[cut: \d+ of \d+ bytes shown; pass \{max: \d+\} \(at most 100000\) or ask for a shorter answer\]$/.test(r.text), r.text.slice(-120));
  const m = r.text.match(/\[cut: (\d+) of (\d+) bytes/)!;
  eq(Number(m[2]), size);
  ok(Number(m[1]) <= 12_000 && Number(m[1]) > 6_000, m[1]);
  eq(r.truncated, true);
  const small = await models.ask("q", { max: 600 });
  ok(/^line 0[\s\S]*\[cut: \d+ of \d+ bytes shown/.test(small.text) && small.text.length < 900, small.text.length.toString());
  const all = await models.ask("q", { max: 100_000 });
  eq([all.text, all.truncated], [long, false]);
  await throws(() => models.ask("q", { max: 10 }), /max is a whole number of bytes from 500 to 100,000/);
  await f.close();
});

Deno.test("models: finish_reason length is reported as truncated, array content chunks are joined, max_tokens is passed", async () => {
  const f = setup({ groq: prov({ chat: () => ({ json: { choices: [{ message: { content: [{ type: "text", text: "part one " }, { type: "text", text: "part two" }] }, finish_reason: "length" }] } }) }) });
  const r = await models.ask("q", { max_tokens: 50, system: "be short" });
  eq([r.text, r.truncated, r.note], ["part one part two", true, "the provider stopped at its token limit (max_tokens 50)"]);
  const body = JSON.parse(f.sent("groq", "POST")[0].body);
  eq([body.max_tokens, body.messages[0]], [50, { role: "system", content: "be short" }]);
  await f.close();
});

Deno.test("models: a question or system text that looks like a secret, a path or an address is refused before anything is sent", async () => {
  const f = setup(Object.fromEntries(NAMES.map((n) => [n, prov()])));
  const secret = ["sk", "-"].join("") + "a1B2c3D4e5F6g7H8i9J0k1L2";
  await throws(() => models.ask(`use ${secret} for this`), /looks like it holds a secret.*nothing was sent/);
  await throws(() => models.ask("fine", { system: `read ${["", "home", "x", "notes.txt"].join("/")}` }), /system.*local path/);
  await throws(() => models.ask("mail me at " + ["a", "b.test"].join("@")), /e-mail address/);
  await throws(() => models.council(`use ${secret}`), /secret/);
  await throws(() => models.research(`use ${secret}`), /secret/);
  try { await models.ask(`use ${secret}`); } catch (e) { ok(!String((e as Error).message).includes(secret), "the refusal does not echo the match"); }
  eq(f.log.length, 0, "nothing reached any provider");
  await throws(() => models.ask("  "), /question is empty/);
  await f.close();
});

Deno.test("models: model pins a provider or a provider/model; the model id is sent as given", async () => {
  const f = setup(Object.fromEntries(NAMES.map((n) => [n, prov({ text: `from ${n}` })])));
  const a = await models.ask("q", { model: "cerebras" });
  eq([a.provider, f.sent("groq").length], ["cerebras", 0]);
  const b = await models.ask("q", { model: "nvidia/meta/llama-3.3-70b-instruct" });
  eq([b.provider, b.model], ["nvidia", "meta/llama-3.3-70b-instruct"]);
  eq(JSON.parse(f.sent("nvidia", "POST")[0].body).model, "meta/llama-3.3-70b-instruct");
  eq(f.sent("nvidia", "GET").length, 0, "a pinned model needs no listing");
  await throws(() => models.ask("q", { model: "mistral" }), /mistral is not in the table/);
  await throws(() => models.ask("q", { model: "groq", task: "magic" as never }), /task is one of/);
  await f.close();
});

Deno.test("models: lists drop non-chat models, Gemini loses its models/ prefix, OpenRouter keeps only free ones", async () => {
  const f = setup({
    groq: prov({ list: { data: [{ id: "llama-3.3-70b-versatile" }, { id: "whisper-large-v3" }, { id: "playai-tts" }, { id: "llama-guard-4-12b" }] } }),
    gemini: prov({ list: { data: [{ id: "models/gemini-2.5-flash" }, { id: "models/text-embedding-004" }, { id: "models/imagen-4" }] } }),
    openrouter: prov({ list: { data: [{ id: "a/paid-70b", pricing: { prompt: "0.0001", completion: "0.0002" } }, { id: "b/free-70b:free", pricing: { prompt: "0", completion: "0" } }, { id: "c/zero-8b", pricing: { prompt: "0", completion: "0", request: "0" } }] } }),
  }, keysFor(["groq", "gemini", "openrouter"]));
  const l = await models.list();
  eq(l.find((x) => x.provider === "groq")!.models, ["llama-3.3-70b-versatile"]);
  eq(l.find((x) => x.provider === "gemini")!.models, ["gemini-2.5-flash"]);
  eq(l.find((x) => x.provider === "openrouter")!.models, ["b/free-70b:free", "c/zero-8b"]);
  eq(l.find((x) => x.provider === "sambanova"), { provider: "sambanova", keyed: false, why: "no key (set SAMBANOVA_API_KEY)", models: [] });
  eq((await models.list({ provider: "groq" })).length, 1);
  await f.close();
});

Deno.test("models: best ranks models across the keyed providers; the task changes the order", async () => {
  const f = setup({
    groq: prov({ list: { data: [{ id: "llama-3.1-8b-instant" }, { id: "llama-3.3-70b-versatile" }] } }),
    gemini: prov({ list: { data: [{ id: "models/gemini-2.5-flash" }, { id: "models/gemma-3-4b-it" }] } }),
    cerebras: prov({ list: { data: [{ id: "qwen-3-coder-480b" }, { id: "gpt-oss-120b" }] } }),
  }, keysFor(["groq", "gemini", "cerebras"]));
  const g = await models.best({ n: 3 });
  eq(g.length, 3);
  ok(g[0].score >= g[1].score && g[1].score >= g[2].score, "sorted by score");
  ok(!g.some((x) => x.model === "gemma-3-4b-it"), "the small gemma is not in the top 3");
  const c = await models.best({ task: "code", n: 1 });
  eq([c[0].provider, c[0].model], ["cerebras", "qwen-3-coder-480b"]);
  const fast = await models.best({ task: "fast", n: 1 });
  ok(/flash|instant/.test(fast[0].model), fast[0].model);
  await f.close();
});

Deno.test("models: council asks every member and puts the answers under ## headings; a failed member is reported, not fatal", async () => {
  const f = setup({ groq: prov({ text: "answer groq" }), gemini: prov({ text: "answer gemini" }), openrouter: limited() });
  const c = await models.council("compare tabs and spaces", { models: ["groq", "gemini/gemini-2.5-flash", "openrouter"] });
  eq(c.members.map((m) => [m.spec, m.ok]), [["groq", true], ["gemini/gemini-2.5-flash", true], ["openrouter", false]]);
  ok(c.text.includes("## groq/model-a-70b\nanswer groq") && c.text.includes("## gemini/gemini-2.5-flash\nanswer gemini"), c.text);
  ok(/## openrouter \(failed\)\n.*429/.test(c.text), c.text);
  eq([c.ok, c.failed], [2, 1]);
  eq(chatsTo(f, "groq"), 1, "a member asks its own provider only, no failover to others");
  eq(chatsTo(f, "sambanova"), 0);
  await f.close();
});

Deno.test("models: council without members asks up to 3 keyed providers in table order; each answer is cut, and so is the whole", async () => {
  const f = setup(Object.fromEntries(NAMES.map((n) => [n, prov({ text: "w".repeat(5000) })])), keysFor(["gemini", "cerebras", "nvidia", "sambanova"]));
  const c = await models.council("q", { max_each: 700, max: 2000 });
  eq(c.members.map((m) => m.spec), ["gemini", "sambanova", "cerebras"]);
  ok(/\[cut: \d+ of 5000 bytes shown/.test(c.members[0].text ?? ""), "each member is cut");
  ok(/\[cut: \d+ of \d+ bytes shown; pass \{max:/.test(c.text.slice(-200)) || c.text.length < 2200, "the whole is capped");
  eq(c.text.length < 2400, true);
  await throws(() => models.council("q", { models: ["a", "b", "c", "d", "e", "f", "g", "h", "i"] }), /at most 8 members/);
  await f.close();
});

Deno.test("models: stats count calls, tokens, errors and rate limits per provider, and the state file keeps them", async () => {
  const dir = await Deno.makeTempDir();
  const file = `${dir}/state.json`;
  const f = setup({ groq: limited("20"), gemini: prov({ text: "ok" }) }, ALL, file);
  await models.ask("first secret-free question about mondays");
  clock += 30_000;
  await models.ask("second");
  const s = await models.stats();
  const g = s.providers.find((p) => p.provider === "groq")!, m = s.providers.find((p) => p.provider === "gemini")!;
  eq([g.calls, g.errors, g.rate_limited, g.tokens], [2, 2, 2, 0]);
  eq([m.calls, m.errors, m.tokens], [2, 0, 84]);
  ok(/429/.test(g.last_error ?? ""), String(g.last_error));
  eq([s.totals.calls, s.totals.tokens, s.state], [4, 84, "file"]);
  // a second run: a fresh module state read from the same file
  models.configure({ state: file, now: () => clock });
  const s2 = await models.stats();
  eq(s2.providers.find((p) => p.provider === "gemini")!.calls, 2, "counts survive a new run");
  const text = await Deno.readTextFile(file);
  ok(!text.includes("mondays") && !text.includes(KEY("groq")) && !text.includes("Bearer"), "no question text, no key in the state file");
  ok(JSON.parse(text).v === 1);
  await f.close();
  await Deno.remove(dir, { recursive: true });
});

Deno.test("models: a state file that cannot be written leaves the counts in memory and says so", async () => {
  const f = setup({ groq: prov() }, ALL, "/nonexistent-dir-for-test/state.json");
  await models.ask("q");
  const s = await models.stats();
  eq([s.state, s.providers.find((p) => p.provider === "groq")!.calls], ["memory", 1]);
  await f.close();
});

Deno.test("models: budget shows ready or resting, today's use, the last x-ratelimit headers and a self-set daily cap", async () => {
  const f = setup({ groq: prov(), gemini: prov({ text: "g" }) });
  await models.ask("q");
  let b = await models.budget({ limit: { groq: 1 } });
  const g = b.providers.find((p) => p.provider === "groq")!;
  eq([g.ready, g.today.calls, g.today.tokens, g.cap], [false, 1, 42, 1]);
  eq(g.rest_why, "daily cap 1 reached");
  eq(g.limits, { "x-ratelimit-limit-requests": "100", "x-ratelimit-remaining-requests": "99" });
  const r = await models.ask("again");
  eq([r.provider, r.skipped[0]], ["gemini", { provider: "groq", why: "daily cap 1 reached" }]);
  clock += 24 * 3600 * 1000;
  b = await models.budget();
  const g2 = b.providers.find((p) => p.provider === "groq")!;
  eq([g2.ready, g2.today.calls, g2.total.calls], [true, 0, 1], "the day rolls over, the cap stays");
  b = await models.budget({ limit: { groq: null } });
  eq(b.providers.find((p) => p.provider === "groq")!.cap, null);
  await throws(() => models.budget({ limit: { groq: -1 } }), /cap is a whole number/);
  await throws(() => models.budget({ limit: { mistral: 5 } }), /mistral is not in the table/);
  await f.close();
});

Deno.test("models: budget reads the OpenRouter credit from /key, falls back to /auth/key, and never fails the call", async () => {
  const f = setup({ openrouter: (h) => h.path === "/key" ? { status: 404, text: "" } : h.path === "/auth/key" ? { json: { data: { usage: 1.5, limit: 10, limit_remaining: 8.5, is_free_tier: true } } } : prov()(h) }, keysFor(["openrouter"]));
  const b = await models.budget();
  const o = b.providers.find((p) => p.provider === "openrouter")!;
  eq(o.credit, { usage: 1.5, limit: 10, remaining: 8.5, free_tier: true });
  eq(f.sent("openrouter").map((h) => h.path), ["/key", "/auth/key"]);
  await f.close();
  const g = setup({ openrouter: () => ({ status: 500, text: "x" }) }, keysFor(["openrouter"]));
  const c = (await models.budget()).providers.find((p) => p.provider === "openrouter")!;
  ok(/500/.test(c.credit_error ?? ""), String(c.credit_error));
  await g.close();
});

Deno.test("models: research searches first and answers from the snippets; if the search fails it asks alone and says so", async () => {
  const f = setup({
    brave: () => ({ json: { web: { results: [{ title: "Deno 3", url: "https://a.test/deno", description: "Deno 3 ships" }] } } }),
    groq: prov({ text: "Deno 3 ships [1]" }),
  }, { ...keysFor(["groq"]), BRAVE_API_KEY: KEY("brave") });
  const r = await models.research("what is new in deno");
  eq([r.text, r.provider, r.sources], ["Deno 3 ships [1]", "groq", [{ title: "Deno 3", url: "https://a.test/deno" }]]);
  const sent = JSON.parse(f.sent("groq", "POST")[0].body).messages;
  ok(sent[0].role === "system" && /sources/.test(sent[0].content) && sent[1].content.includes("[1] Deno 3 - https://a.test/deno\nDeno 3 ships") && sent[1].content.includes("what is new in deno"), JSON.stringify(sent));
  await f.close();
  const g = setup({ groq: prov({ text: "alone" }) }, keysFor(["groq"]));
  const a = await models.research("q");
  eq([a.text, a.sources, /search failed/.test(a.note ?? "")], ["alone", [], true]);
  await g.close();
});

Deno.test("models: the table agrees with omniapi/providers.json (name, base, key variable) and the reach is these six hosts", () => {
  const rows = JSON.parse(Deno.readTextFileSync(new URL("./providers.json", import.meta.url))).providers as Record<string, any>[];
  const host = JSON.parse(Deno.readTextFileSync(new URL("../../omniapi/providers.json", import.meta.url))).providers as Record<string, any>[];
  eq(rows.map((r) => r.name), NAMES, "failover order");
  for (const r of rows) {
    const h = host.find((x) => x.name === r.name);
    ok(h, `${r.name} is a row of omniapi/providers.json`);
    eq([h!.base, h!.auth.env, h!.auth.t, h!.kind], [r.base, r.env, "bearer", "llm"], r.name);
    ok(r.base.startsWith("https://") && ["tier", "trial"].includes(r.free) && r.api === "chat", `${r.name}: https, free, api`);
    ok(Object.values(ENV).includes(r.env));
  }
  eq(rows.map((r) => hostOf(r.base)).sort(), ["api.cerebras.ai", "api.groq.com", "api.sambanova.ai", "generativelanguage.googleapis.com", "integrate.api.nvidia.com", "openrouter.ai"]);
  eq(new Set(rows.map((r) => r.name)).size, rows.length);
  const m = manifests.find((x) => x.id === "models")!;
  eq([m.hosts, m.base, writesOf("models"), m.shared, m.uses], [[], undefined, [], ["privacy.ts"], ["websearch"]]);
  for (const r of rows) ok(String(m.notes).includes(hostOf(r.base)), `the manifest notes name ${hostOf(r.base)}`);
});

Deno.test("models: the adapter is reachable as adapters.models and exports the surface", () => {
  for (const n of ["ask", "council", "best", "list", "budget", "stats", "research", "configure"]) eq(typeof (adapters.models as Record<string, unknown>)[n], "function", n);
});
