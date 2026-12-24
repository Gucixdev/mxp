// Free LLM providers with failover. The table (providers.json) is the failover order: groq, gemini, openrouter,
// sambanova, cerebras, nvidia. Every request is a `provider:` request to the host (src/omni.rs), which adds the key
// from the environment or ~/.secrets and lets the request reach only that provider's base URL; a script never sees a key.
// What is kept between runs (counts, rest times, last rate-limit headers, model lists) is a small JSON file in the
// working directory of the run: the sandbox can write nowhere else. No key and no question text ever goes into it.
import { type Res, OmniError, brief, http, providers as hostProviders } from "../core.ts";
import { leaks } from "../privacy.ts";
import * as websearch from "../websearch/adapter.ts";
import data from "./providers.json" with { type: "json" };

const WHO = "models";
type Row = { name: string; base: string; env: string; free: string; api: string; prefer?: string[]; free_only?: boolean };
const ROWS: Row[] = data.providers as unknown as Row[];
const NAMES = ROWS.map((r) => r.name);
const TASKS = ["general", "code", "reason", "fast", "long"] as const;
export type Task = typeof TASKS[number];

const DEFAULT_FILE = ".mxp-models.json";
const DEFAULT_MAX = 12_000, MIN_MAX = 500, MAX_MAX = 100_000;
const CHAT_S = 60, LIST_S = 15;
const OUTAGE_S = 30, KEY_S = 3600, DAY_S = 3600, COOL_S = 60, RETRY_MAX_S = 600;
const LIST_TTL_MS = 3600_000;

const fail = (m: string, status = 0) => new OmniError(WHO, status, `${WHO}: ${m}`);
const hdr = (h: Record<string, string>, n: string) => Object.entries(h ?? {}).find(([k]) => k.toLowerCase() === n)?.[1];

// ---- state ---------------------------------------------------------------------------------------------------------

type Day = { day: string; calls: number; tokens: number };
type P = { calls: number; tokens: number; errors: number; rate_limited: number; last_error?: string; last_ok?: number; rest_until?: number; rest_why?: string; cap?: number | null; today?: Day; limits?: Record<string, string> };
type State = { v: 1; p: Record<string, P>; models: Record<string, { at: number; ids: string[] }> };

let cfg: { file: string | null; now: () => number } = { file: DEFAULT_FILE, now: () => Date.now() };
let st: State | null = null;
let fileOk = true;

/** Where the state is kept and what time it is. `state` is a file path, or null for memory only; tests set both. Resets what was loaded. */
export function configure(o: { state?: string | null; now?: () => number } = {}) {
  cfg = { file: o.state === undefined ? DEFAULT_FILE : o.state, now: o.now ?? (() => Date.now()) };
  st = null;
  fileOk = true;
}

function state(): State {
  if (st) return st;
  st = { v: 1, p: {}, models: {} };
  if (cfg.file) {
    try {
      const j = JSON.parse(Deno.readTextFileSync(cfg.file));
      if (j && j.v === 1 && typeof j.p === "object" && typeof j.models === "object") st = j;
    } catch { /* no file yet, or not ours: start empty */ }
  }
  return st!;
}

function save() {
  if (!cfg.file) return;
  try {
    const tmp = `${cfg.file}.tmp`;
    Deno.writeTextFileSync(tmp, JSON.stringify(state()));
    Deno.renameSync(tmp, cfg.file);
    fileOk = true;
  } catch { fileOk = false; }
}

const pOf = (name: string): P => (state().p[name] ??= { calls: 0, tokens: 0, errors: 0, rate_limited: 0 });
const today = (p: P): Day => {
  const day = new Date(cfg.now()).toISOString().slice(0, 10);
  if (!p.today || p.today.day !== day) p.today = { day, calls: 0, tokens: 0 };
  return p.today;
};
const todayOf = (p: P) => (p.today && p.today.day === new Date(cfg.now()).toISOString().slice(0, 10) ? p.today : { day: "", calls: 0, tokens: 0 });
const restLeft = (p: P) => Math.max(0, Math.ceil(((p.rest_until ?? 0) - cfg.now()) / 1000));
function rest(name: string, secs: number, why: string) {
  const p = pOf(name);
  p.rest_until = cfg.now() + secs * 1000;
  p.rest_why = why;
}
const capLeft = (p: P) => (typeof p.cap === "number" && todayOf(p).calls >= p.cap ? `daily cap ${p.cap} reached` : "");

// ---- small helpers ---------------------------------------------------------------------------------------------------

function intIn(what: string, v: unknown, lo: number, hi: number, def: number, unit = ""): number {
  if (v === undefined) return def;
  if (typeof v !== "number" || !Number.isInteger(v) || v < lo || v > hi) throw fail(`${what} is a whole number${unit} from ${lo.toLocaleString("en-US")} to ${hi.toLocaleString("en-US")}`);
  return v;
}

/** The first `max` bytes of `text`, cut at a line; a last line says how many bytes there are and how to get more. */
function cap(text: string, max: number): string {
  const enc = new TextEncoder(), b = enc.encode(text);
  if (b.length <= max) return text;
  let head = new TextDecoder().decode(b.subarray(0, max)).replace(/\ufffd+$/, "");
  const nl = head.lastIndexOf("\n");
  if (nl > max / 2) head = head.slice(0, nl + 1);
  return `${head}${head.endsWith("\n") ? "" : "\n"}[cut: ${enc.encode(head).length} of ${b.length} bytes shown; pass {max: ${Math.min(b.length, MAX_MAX)}} (at most ${MAX_MAX}) or ask for a shorter answer]`;
}

function clean(what: string, text: string) {
  const bad = leaks(text);
  if (bad) throw fail(`the ${what} looks like it holds ${bad}; nothing was sent (it leaves your machine)`);
}

const rowOf = (name: string): Row => {
  const r = ROWS.find((x) => x.name === name);
  if (!r) throw fail(`${name} is not in the table (${NAMES.join(", ")})`);
  return r;
};

/** "auto" | "provider" | "provider/model" */
function spec(s: unknown): { row?: Row; model?: string } {
  const t = String(s ?? "auto").trim();
  if (!t || t === "auto") return {};
  const i = t.indexOf("/");
  const row = rowOf(i < 0 ? t : t.slice(0, i));
  const model = i < 0 ? "" : t.slice(i + 1);
  if (model && (!/^[\w.:/@+-]{1,120}$/.test(model))) throw fail("the model id is letters, digits and . : / @ + _ - of at most 120 characters");
  return { row, model: model || undefined };
}

async function keyedMap(): Promise<Map<string, boolean>> {
  return new Map((await hostProviders()).map((p) => [p.name, !!p.keyed]));
}

function withTimeout<T>(p: Promise<T>, who: string, s: number): Promise<T> {
  let t: ReturnType<typeof setTimeout> | undefined;
  const dead = new Promise<never>((_, rej) => { t = setTimeout(() => rej(new OmniError(who, 0, `timed out after ${s} s`)), s * 1000); });
  return Promise.race([p, dead]).finally(() => clearTimeout(t));
}

function errMsg(x: Res): string {
  let m = "";
  try {
    const j = JSON.parse(x.text);
    m = j?.error?.message ?? j?.message ?? (typeof j?.error === "string" ? j.error : "") ?? "";
  } catch { /* not JSON */ }
  return `HTTP ${x.status} ${brief(String(m || x.text), 160)}`.trim();
}

const NOKEY = /: no key \(set /;

// ---- models: listing and ranking -------------------------------------------------------------------------------------

// Not chat models: embeddings, speech, images, safety classifiers, rerankers.
const EXCLUDE = /embed|whisper|tts|speech|audio|guard|moderat|rerank|ocr|image|diffusion|flux|sdxl|stable-|dall|imagen|veo|sora|transcrib|bge-|e5-|safety/i;

type Listed = { ids: string[] } | { status: number; msg: string; headers: Record<string, string> };

function parseList(row: Row, text: string): string[] {
  const j = JSON.parse(text);
  const arr: unknown[] = Array.isArray(j) ? j : Array.isArray(j?.data) ? j.data : Array.isArray(j?.models) ? j.models : [];
  const out: string[] = [];
  for (const m of arr) {
    const o = (typeof m === "string" ? { id: m } : m) as { id?: string; name?: string; pricing?: Record<string, unknown> };
    const id = String(o.id ?? o.name ?? "").replace(/^models\//, "");
    if (!id || EXCLUDE.test(id)) continue;
    if (row.free_only && !(id.endsWith(":free") || (o.pricing && Object.values(o.pricing).every((v) => Number(v) === 0)))) continue;
    out.push(id);
  }
  return out.slice(0, 400);
}

async function modelIds(row: Row, refresh = false): Promise<Listed> {
  const s = state(), c = s.models[row.name];
  if (!refresh && c && cfg.now() - c.at < LIST_TTL_MS) return { ids: c.ids };
  let x: Res;
  try {
    x = await withTimeout(http({ provider: row.name, path: "/models", timeout_s: LIST_S + 1 }), row.name, LIST_S);
  } catch (e) {
    return { status: (e as OmniError).status ?? 0, msg: brief(String((e as Error).message), 160), headers: {} };
  }
  if (!x.ok) return { status: x.status, msg: errMsg(x), headers: x.headers };
  let ids: string[];
  try { ids = parseList(row, x.text); } catch { return { status: 200, msg: `the model list is not JSON: ${brief(x.text, 80)}`, headers: x.headers }; }
  s.models[row.name] = { at: cfg.now(), ids };
  save();
  return { ids };
}

const sizeB = (id: string) => Math.max(0, ...[...id.matchAll(/(?:^|[^a-z0-9.])(\d+(?:\.\d+)?)b(?![a-z])/gi)].map((m) => Number(m[1])));

/** A name heuristic: family, size, task words, plus a flat 0.5 when the provider row prefers it. Not a benchmark. */
export function score(id: string, task: Task = "general", prefer: string[] = []): number {
  const n = id.toLowerCase();
  let s = 4;
  if (/gpt-oss-120b|gemini-\d(?:\.\d)?-pro|deepseek-(?:r1|v3)|kimi|qwen-?3-?(?:235|coder|max|480)|glm-4\.[5-9]|llama-?4/.test(n)) s = 9;
  else if (/gpt-oss|gemini[\w.-]*flash|llama-?3\.[1-3]|qwen|deepseek|glm|mistral-(?:large|medium)|mixtral/.test(n)) s = 7;
  else if (/llama|gemma|mistral|phi|nemotron|granite|command/.test(n)) s = 5.5;
  const b = sizeB(n);
  if (task === "fast") { if (b >= 70) s -= 1.5; } else if (b > 0) s += Math.min(2, Math.log10(b));
  if (/preview|exp|beta|alpha/.test(n)) s -= 0.5;
  if (task !== "fast" && /mini|nano|tiny/.test(n)) s -= 1;
  if (task === "code" && /coder|code|devstral/.test(n)) s += 3;
  if (task === "reason" && /r1|reason|think|gpt-oss|qwq|\bo[134]\b/.test(n)) s += 2;
  if (task === "fast" && /flash|instant|mini|small|nano|lite|\b[1-9]b\b|\b1[0-3]b\b/.test(n)) s += 2;
  if (task === "long" && /gemini|kimi|long|1m|128k|llama-?4/.test(n)) s += 1.5;
  if (prefer.some((h) => n.includes(h.toLowerCase()))) s += 0.5;
  return Math.round(s * 100) / 100;
}
const rank = (row: Row, ids: string[], task: Task) => ids.map((id, i) => ({ id, i, s: score(id, task, row.prefer) })).sort((a, b) => b.s - a.s || a.i - b.i);

// ---- one chat call -------------------------------------------------------------------------------------------------

type Out = { ok: true; text: string; tokens: number; finish: string; headers: Record<string, string> } | { ok: false; status: number; msg: string; headers: Record<string, string> };

function limits(h: Record<string, string>): Record<string, string> | undefined {
  const o: Record<string, string> = {};
  for (const k of Object.keys(h ?? {}).filter((k) => /^x-ratelimit-/i.test(k)).map((k) => k.toLowerCase()).sort().slice(0, 12)) o[k] = brief(String(hdr(h, k) ?? ""), 60);
  return Object.keys(o).length ? o : undefined;
}

async function chat(row: Row, model: string, messages: { role: string; content: string }[], max_tokens: number | undefined, timeout_s: number): Promise<Out> {
  const body: Record<string, unknown> = { model, messages };
  if (max_tokens !== undefined) body.max_tokens = max_tokens;
  let x: Res;
  try {
    x = await withTimeout(http({ provider: row.name, method: "POST", path: "/chat/completions", json: body, timeout_s: timeout_s + 1 }), row.name, timeout_s);
  } catch (e) {
    const m = brief(String((e as Error).message), 200);
    return { ok: false, status: NOKEY.test(m) ? -1 : 0, msg: m, headers: {} };
  }
  if (!x.ok) return { ok: false, status: x.status, msg: errMsg(x), headers: x.headers };
  let j: any;
  try { j = JSON.parse(x.text); } catch { return { ok: false, status: 200, msg: `the reply is not JSON: ${brief(x.text, 80)}`, headers: x.headers }; }
  const ch = j?.choices?.[0];
  const c = ch?.message?.content;
  const text = typeof c === "string" ? c : Array.isArray(c) ? c.map((p: any) => (typeof p === "string" ? p : String(p?.text ?? ""))).join("") : "";
  if (!text.trim()) return { ok: false, status: 200, msg: "empty answer", headers: x.headers };
  const u = j?.usage ?? {};
  const tokens = Number(u.total_tokens ?? (Number(u.prompt_tokens ?? 0) + Number(u.completion_tokens ?? 0))) || 0;
  return { ok: true, text, tokens, finish: String(ch?.finish_reason ?? ""), headers: x.headers };
}

function record(row: Row, o: { ok: boolean; status?: number; msg?: string; tokens?: number; headers: Record<string, string> }) {
  const p = pOf(row.name), t = today(p);
  p.calls++; t.calls++;
  if (o.ok) { p.tokens += o.tokens ?? 0; t.tokens += o.tokens ?? 0; p.last_ok = cfg.now(); } else {
    p.errors++;
    if (o.status === 429) p.rate_limited++;
    p.last_error = brief(o.msg ?? "", 160);
  }
  const l = limits(o.headers);
  if (l) p.limits = l;
}

/** Applies what a failed call says about the provider; true when the provider is out for now (go to the next one). */
function penalize(row: Row, status: number, msg: string, headers: Record<string, string>): boolean {
  if (status === 429) {
    const ra = hdr(headers, "retry-after");
    const secs = ra && /^\d{1,6}$/.test(ra) ? Math.min(RETRY_MAX_S, Math.max(1, Number(ra))) : /per day|daily|\bRPD\b|\bTPD\b/i.test(msg) ? DAY_S : COOL_S;
    rest(row.name, secs, "rate limited (HTTP 429)");
    return true;
  }
  if (status === 401 || status === 402 || status === 403) { rest(row.name, KEY_S, `key rejected (HTTP ${status})`); return true; }
  if (status === 0 || status >= 500) { rest(row.name, OUTAGE_S, status === 0 ? "no connection or timed out" : `server error (HTTP ${status})`); return true; }
  return false;
}

// ---- ask ----------------------------------------------------------------------------------------------------------------

export type AskOpt = {
  /** "auto" (default: the table in order), "provider", or "provider/model" */
  model?: string;
  system?: string;
  task?: Task;
  /** Cut the answer at this many bytes (default 12,000; 500 to 100,000) */
  max?: number;
  /** Asked of the provider as max_tokens */
  max_tokens?: number;
  /** Seconds one call may take (default 60; 1 to 120) */
  timeout_s?: number;
  /** Models tried on one provider before the next provider (default 2; 1 to 5) */
  tries?: number;
};
export type Tried = { provider: string; model?: string; ok: boolean; error?: string };
export type Skipped = { provider: string; why: string };
export type Answer = { text: string; provider: string; model: string; tokens: number; truncated: boolean; note?: string; tried: Tried[]; skipped: Skipped[] };

/**
 * Ask the free providers in table order and return the first answer. A provider without a key, resting after a 429, or at
 * its own daily cap is skipped with a reason; a 429, a 5xx, a timeout or a rejected key moves on to the next provider.
 * The question and `system` leave the machine: text that looks like a secret, a local path or an e-mail address is refused.
 */
export const ask = (q: string, opt: AskOpt = {}): Promise<Answer> => go(q, opt, true);

async function go(q: string, opt: AskOpt, check: boolean): Promise<Answer> {
  const question = String(q ?? "").trim();
  if (!question) throw fail("the question is empty");
  const max = intIn("max", opt.max, MIN_MAX, MAX_MAX, DEFAULT_MAX, " of bytes");
  const maxTokens = opt.max_tokens === undefined ? undefined : intIn("max_tokens", opt.max_tokens, 1, 32768, 1);
  const timeout = intIn("timeout_s", opt.timeout_s, 1, 120, CHAT_S, " of seconds");
  const tries = intIn("tries", opt.tries, 1, 5, 2);
  const task: Task = opt.task ?? "general";
  if (!TASKS.includes(task)) throw fail(`task is one of ${TASKS.join(", ")}`);
  const pin = spec(opt.model);
  if (opt.system !== undefined && typeof opt.system !== "string") throw fail("system is text");
  if (check) clean("question", question);
  if (opt.system) clean("system text", opt.system);
  const messages = [...(opt.system ? [{ role: "system", content: opt.system }] : []), { role: "user", content: question }];

  const keyed = await keyedMap();
  const tried: Tried[] = [], skipped: Skipped[] = [];
  for (const row of pin.row ? [pin.row] : ROWS) {
    const p = pOf(row.name);
    if (!keyed.get(row.name)) { skipped.push({ provider: row.name, why: `no key (set ${row.env})` }); continue; }
    if (restLeft(p) > 0) { skipped.push({ provider: row.name, why: `resting ${restLeft(p)} s (${p.rest_why})` }); continue; }
    const capped = capLeft(p);
    if (capped) { skipped.push({ provider: row.name, why: capped }); continue; }
    let ids: string[];
    if (pin.model) ids = [pin.model];
    else {
      const l = await modelIds(row);
      if (!("ids" in l)) {
        tried.push({ provider: row.name, ok: false, error: `model list: ${l.msg}` });
        penalize(row, l.status, l.msg, l.headers);
        continue;
      }
      ids = rank(row, l.ids, task).slice(0, tries).map((x) => x.id);
      if (!ids.length) { tried.push({ provider: row.name, ok: false, error: "no chat model in the list" }); continue; }
    }
    for (const id of ids) {
      const o = await chat(row, id, messages, maxTokens, timeout);
      if (!o.ok && o.status === -1) { skipped.push({ provider: row.name, why: o.msg.replace(/^.*?: (no key)/, "$1") }); break; }
      record(row, o);
      if (o.ok) {
        tried.push({ provider: row.name, model: id, ok: true });
        save();
        const cut = o.finish === "length";
        const a: Answer = { text: cap(o.text, max), provider: row.name, model: id, tokens: o.tokens, truncated: cut || new TextEncoder().encode(o.text).length > max, tried, skipped };
        if (cut) a.note = `the provider stopped at its token limit${maxTokens ? ` (max_tokens ${maxTokens})` : ""}`;
        return a;
      }
      tried.push({ provider: row.name, model: id, ok: false, error: o.msg });
      if (penalize(row, o.status, o.msg, o.headers)) break;
    }
  }
  save();
  const why = [...skipped.map((s) => `${s.provider}: ${s.why}`), ...tried.filter((t) => !t.ok).map((t) => `${t.provider}${t.model ? "/" + t.model : ""}: ${t.error}`)];
  throw fail(`no provider answered: ${why.join("; ")}`);
}

// ---- council ------------------------------------------------------------------------------------------------------------

export type CouncilOpt = Omit<AskOpt, "model" | "max"> & {
  /** "provider" or "provider/model" entries, at most 8; default: the first 3 keyed providers that are ready */
  models?: string[];
  /** Bytes of one member's answer (default 4,000) */
  max_each?: number;
  /** Bytes of the whole text (default 24,000) */
  max?: number;
};
export type Member = { spec: string; ok: boolean; provider?: string; model?: string; text?: string; tokens?: number; error?: string };

/** The same question to several providers at once; the answers come back as `## provider/model` blocks. One failing member does not fail the rest. */
export async function council(q: string, opt: CouncilOpt = {}): Promise<{ text: string; members: Member[]; ok: number; failed: number }> {
  const question = String(q ?? "").trim();
  if (!question) throw fail("the question is empty");
  const each = intIn("max_each", opt.max_each, MIN_MAX / 2, MAX_MAX, 4000, " of bytes");
  const total = intIn("max", opt.max, MIN_MAX, MAX_MAX, 24_000, " of bytes");
  clean("question", question);
  if (opt.system) clean("system text", opt.system);
  let specs = opt.models;
  if (specs === undefined) {
    const keyed = await keyedMap();
    specs = ROWS.filter((r) => keyed.get(r.name) && restLeft(pOf(r.name)) === 0 && !capLeft(pOf(r.name))).slice(0, 3).map((r) => r.name);
    if (!specs.length) throw fail("no provider is ready: no key set, or all are resting; see budget()");
  }
  if (!Array.isArray(specs) || !specs.length || specs.length > 8) throw fail("models is a list of 1 to 8 members (at most 8 members), each a provider or provider/model");
  for (const s of specs) spec(s);
  const members: Member[] = await Promise.all(specs.map(async (s): Promise<Member> => {
    try {
      const a = await ask(question, { ...opt, model: s, max: each });
      return { spec: s, ok: true, provider: a.provider, model: a.model, text: a.text, tokens: a.tokens };
    } catch (e) {
      return { spec: s, ok: false, error: brief(String((e as Error).message).replace(/^models: (no provider answered: )?/, ""), 240) };
    }
  }));
  const blocks = members.map((m) => (m.ok ? `## ${m.provider}/${m.model}\n${m.text}` : `## ${m.spec} (failed)\n${m.error}`));
  const n = members.filter((m) => m.ok).length;
  return { text: cap(blocks.join("\n\n"), total), members, ok: n, failed: members.length - n };
}

// ---- best, list ---------------------------------------------------------------------------------------------------------

/** The top `n` (default 5) chat models over the keyed providers, by the name heuristic of `score`. */
export async function best(opt: { task?: Task; n?: number } = {}): Promise<{ provider: string; model: string; score: number }[]> {
  const task: Task = opt.task ?? "general";
  if (!TASKS.includes(task)) throw fail(`task is one of ${TASKS.join(", ")}`);
  const n = intIn("n", opt.n, 1, 30, 5);
  const keyed = await keyedMap();
  const lists = await Promise.all(ROWS.filter((r) => keyed.get(r.name)).map(async (row) => ({ row, l: await modelIds(row) })));
  const all = lists.flatMap(({ row, l }) => ("ids" in l ? rank(row, l.ids, task).map((x) => ({ provider: row.name, model: x.id, score: x.s })) : []));
  return all.sort((a, b) => b.score - a.score).slice(0, n);
}

export type Listing = { provider: string; keyed: boolean; why?: string; models: string[]; error?: string };

/** The chat models each provider offers (cached for an hour; `refresh` asks again). Providers without a key are listed with the reason. */
export async function list(opt: { provider?: string; refresh?: boolean } = {}): Promise<Listing[]> {
  const rows = opt.provider === undefined ? ROWS : [rowOf(opt.provider)];
  const keyed = await keyedMap();
  const out = await Promise.all(rows.map(async (row): Promise<Listing> => {
    if (!keyed.get(row.name)) return { provider: row.name, keyed: false, why: `no key (set ${row.env})`, models: [] };
    const l = await modelIds(row, opt.refresh === true);
    if ("ids" in l) return { provider: row.name, keyed: true, models: l.ids };
    penalize(row, l.status, l.msg, l.headers);
    return { provider: row.name, keyed: true, models: [], error: l.msg };
  }));
  save();
  return out;
}

// ---- budget, stats ----------------------------------------------------------------------------------------------------

export type Budget = {
  provider: string; free: string; keyed: boolean; ready: boolean; rest_s: number; rest_why?: string; cap: number | null;
  today: { calls: number; tokens: number }; total: { calls: number; tokens: number }; limits: Record<string, string>;
  credit?: { usage: unknown; limit: unknown; remaining: unknown; free_tier: boolean }; credit_error?: string;
};

async function credit(row: Row) {
  for (const path of ["/key", "/auth/key"]) {
    const x = await http({ provider: row.name, path, timeout_s: 10 });
    if (x.status === 404) continue;
    if (!x.ok) throw new Error(errMsg(x));
    const d = JSON.parse(x.text)?.data ?? {};
    return { usage: d.usage ?? null, limit: d.limit ?? null, remaining: d.limit_remaining ?? null, free_tier: !!d.is_free_tier };
  }
  throw new Error("HTTP 404 no key endpoint");
}

/**
 * Per provider: ready or resting (and why), today's calls and tokens, totals, the last x-ratelimit headers, a daily cap you
 * set, and the OpenRouter credit. `limit: {groq: 100}` sets a daily call cap, `{groq: null}` removes it; the cap is kept.
 */
export async function budget(opt: { limit?: Record<string, number | null>; credit?: boolean } = {}): Promise<{ providers: Budget[]; state: "file" | "memory"; file?: string }> {
  for (const [name, v] of Object.entries(opt.limit ?? {})) {
    rowOf(name);
    if (v !== null && (typeof v !== "number" || !Number.isInteger(v) || v < 0 || v > 1_000_000)) throw fail("a cap is a whole number of calls a day (0 or more), or null to remove it");
    pOf(name).cap = v;
  }
  if (opt.limit) save();
  const keyed = await keyedMap();
  const providers = await Promise.all(ROWS.map(async (row): Promise<Budget> => {
    const p = pOf(row.name), t = todayOf(p), k = !!keyed.get(row.name);
    const left = restLeft(p), capped = capLeft(p);
    const why = !k ? `no key (set ${row.env})` : left > 0 ? p.rest_why : capped || undefined;
    const b: Budget = {
      provider: row.name, free: row.free, keyed: k, ready: k && left === 0 && !capped, rest_s: left, ...(why ? { rest_why: why } : {}), cap: p.cap ?? null,
      today: { calls: t.calls, tokens: t.tokens }, total: { calls: p.calls, tokens: p.tokens }, limits: p.limits ?? {},
    };
    if (k && row.name === "openrouter" && opt.credit !== false) {
      try { b.credit = await credit(row); } catch (e) { b.credit_error = brief(String((e as Error).message), 160); }
    }
    return b;
  }));
  return { providers, ...where() };
}

const where = (): { state: "file" | "memory"; file?: string } => (cfg.file && fileOk ? { state: "file", file: cfg.file } : { state: "memory" });

/** Calls, tokens, errors and 429s per provider since the state file began, and the last error. */
export async function stats(): Promise<{ providers: { provider: string; keyed: boolean; calls: number; tokens: number; errors: number; rate_limited: number; last_error?: string; last_ok?: string }[]; totals: { calls: number; tokens: number; errors: number }; state: "file" | "memory"; file?: string }> {
  const keyed = await keyedMap();
  const providers = ROWS.map((row) => {
    const p = pOf(row.name);
    return {
      provider: row.name, keyed: !!keyed.get(row.name), calls: p.calls, tokens: p.tokens, errors: p.errors, rate_limited: p.rate_limited,
      ...(p.last_error ? { last_error: p.last_error } : {}), ...(p.last_ok ? { last_ok: new Date(p.last_ok).toISOString() } : {}),
    };
  });
  const sum = (f: (x: typeof providers[number]) => number) => providers.reduce((a, x) => a + f(x), 0);
  return { providers, totals: { calls: sum((x) => x.calls), tokens: sum((x) => x.tokens), errors: sum((x) => x.errors) }, ...where() };
}

// ---- research -----------------------------------------------------------------------------------------------------------

/**
 * Searches the web (adapters.websearch, same failover) and asks a provider to answer from the snippets, citing [n].
 * The question goes to the search engine and to the provider, so it is checked first. If the search fails the question
 * is asked alone and `note` says so.
 */
export async function research(q: string, opt: AskOpt & { n?: number } = {}): Promise<Answer & { sources: { title: string; url: string }[] }> {
  const question = String(q ?? "").trim();
  if (!question) throw fail("the question is empty");
  clean("question", question);
  const n = intIn("n", opt.n, 1, 10, 5);
  let note: string | undefined;
  let hits: { title: string; url: string; snippet: string }[] = [];
  try {
    hits = (await websearch.search({ query: question, n })).results;
    if (!hits.length) note = "search found nothing; answered without sources";
  } catch (e) {
    note = `search failed (${brief(String((e as Error).message), 120)}); answered without sources`;
  }
  const { n: _n, ...ao } = opt;
  if (!hits.length) return { ...(await ask(question, ao)), sources: [], ...(note ? { note } : {}) };
  const src = hits.map((h, i) => `[${i + 1}] ${brief(h.title, 160)} - ${h.url}\n${brief(h.snippet, 400)}`).join("\n\n");
  const system = `Answer the question from the sources below and cite them as [n]. If they do not answer it, say so.${opt.system ? " " + opt.system : ""}`;
  const a = await go(`Sources:\n${src}\n\nQuestion: ${question}`, { ...ao, system }, false);
  return { ...a, sources: hits.map((h) => ({ title: h.title, url: h.url })) };
}
