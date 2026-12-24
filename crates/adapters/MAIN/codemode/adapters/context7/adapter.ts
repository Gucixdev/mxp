// Library docs from Context7 (https://context7.com, Upstash) over its two public GET endpoints: /v2/libs/search (a name
// to ids) and /v2/context (an id and a question to docs text). Free without a key; CONTEXT7_API_KEY, when the host has
// one, is added by the host and raises the limit. This is the code of the old `docs` tool of mediactx, moved here.
// The library name and the question leave the machine: text that looks like a secret, a path or an address is refused.
import { OmniError, type Res, brief, http } from "../core.ts";
import { leaks } from "../privacy.ts";

const WHO = "context7";
/** The text of one answer is cut at this many bytes unless `max` says otherwise (the old tool: 10,000 characters). */
export const CAP = 10000;
const MIN_MAX = 500, MAX_MAX = 100000, MAX_QUESTION = 2000, MAX_NAME = 100;
// /owner/name or /owner/name/version; a segment is never only dots
const SEG = "(?!\\.+(?:/|$))[A-Za-z0-9._~-]+";
const ID = new RegExp(`^/${SEG}/${SEG}(?:/${SEG})?$`), OWNER_NAME = new RegExp(`^${SEG}/${SEG}$`);
const VERSION = /^[A-Za-z0-9._-]{1,60}$/;

export type Lib = { id: string; title: string; snippets: number | null; description: string; versions: string[] };
export type Opt = { version?: string; max?: number };

const fail = (status: number, m: string) => new OmniError(WHO, status, `${WHO}: ${m}`);

/** The `message` of a JSON error body ({"error": "...", "message": "..."}), or null. */
function problem(text: string): { error: string; message: string } | null {
  try {
    const j = JSON.parse(text);
    return j && typeof j === "object" && typeof j.message === "string" ? { error: String(j.error ?? ""), message: j.message } : null;
  } catch { return null; }
}

function httpFail(x: Res, what: { id?: string }): never {
  const p = problem(x.text);
  if (x.status === 429) {
    const s = x.headers["retry-after"];
    throw fail(429, `rate limited (HTTP 429)${s && /^\d{1,6}$/.test(s) ? `; try again in ${s} s` : "; wait and try again"}. A free key raises the limit: put CONTEXT7_API_KEY in ~/.secrets (made at context7.com/dashboard)`);
  }
  if (x.status === 401) throw fail(401, "the API key is not valid (CONTEXT7_API_KEY on the host); remove it to use the free anonymous tier, or make a new one at context7.com/dashboard");
  if (x.status === 404 && p?.error === "library_not_found" && what.id) throw fail(404, `no library with id ${what.id}. Pass the name instead to see the candidates, e.g. docs("next.js", "<question>")`);
  if (p) throw fail(x.status, brief(p.message, 200));
  throw fail(x.status, `HTTP ${x.status} ${brief(x.text, 160)}`);
}

/** Refuses text that looks like it holds a secret, a local path or an e-mail address: it is about to leave the machine. */
function clean(what: string, text: string) {
  const bad = leaks(text);
  if (bad) throw fail(0, `the ${what} looks like it holds ${bad}; nothing was sent (it leaves your machine)`);
}

const noMatch = (name: string) => fail(404, `no library matches ${JSON.stringify(name)}. Try the name as on its website, e.g. docs("next.js", "<question>")`);

/** Candidate libraries for a name, best first: an exact title or an id ending in /name comes before the rest. `q` (default: the name) refines the ranking on the server. */
export async function resolve(name: string, q?: string): Promise<Lib[]> {
  const n = String(name ?? "").trim();
  if (!n || n.length > MAX_NAME || /[\x00-\x1f]/.test(n)) throw fail(0, `lib is a name of at most ${MAX_NAME} characters on one line, or an id such as /vercel/next.js`);
  clean("library name", n);
  const question = String(q ?? "").trim() || n;
  if (question.length > MAX_QUESTION) throw fail(0, `the question is longer than ${MAX_QUESTION} characters`);
  if (question !== n) clean("question", question);
  const x = await http({ adapter: WHO, path: "/v2/libs/search", query: { libraryName: n, query: question } });
  let v: any;
  try { v = JSON.parse(x.text); } catch {
    if (!x.ok) httpFail(x, {});
    throw fail(x.status, `the reply is not JSON: ${brief(x.text, 120)}`);
  }
  if (v?.error === "no_libraries_found" || (x.status === 404 && v?.error)) throw noMatch(n);
  if (!x.ok || v?.error) httpFail(x, {});
  const rows: any[] = Array.isArray(v?.results) ? v.results.filter((r: any) => r && typeof r.id === "string") : [];
  if (!rows.length) throw noMatch(n);
  const low = n.toLowerCase();
  const libs: Lib[] = rows.map((r) => ({
    id: r.id, title: String(r.title ?? ""), snippets: typeof r.totalSnippets === "number" ? r.totalSnippets : null,
    description: brief(String(r.description ?? ""), 160), versions: Array.isArray(r.versions) ? r.versions.map(String).slice(0, 10) : [],
  }));
  const exact = (l: Lib) => l.title.toLowerCase() === low || l.id.toLowerCase().endsWith("/" + low);
  return [...libs.filter(exact), ...libs.filter((l) => !exact(l))];
}

/** The first `max` bytes of `text`, cut at a line; a last line says how many bytes there are and how to get more. */
function cap(text: string, max: number): string {
  const enc = new TextEncoder(), b = enc.encode(text);
  if (b.length <= max) return text;
  let head = new TextDecoder().decode(b.subarray(0, max)).replace(/\ufffd+$/, "");
  const nl = head.lastIndexOf("\n");
  if (nl > max / 2) head = head.slice(0, nl + 1);
  return `${head}${head.endsWith("\n") ? "" : "\n"}[cut: ${enc.encode(head).length} of ${b.length} bytes shown; pass {max: ${Math.min(b.length, MAX_MAX)}} (at most ${MAX_MAX}) or ask a narrower question]`;
}

const count = (n?: number) => (n === undefined || n === null ? "?" : String(n));

/**
 * Current docs for a question. `lib` is an id (/vercel/next.js, or owner/name) or a name (tokio): a name is resolved to the
 * best id in the same call and the reply starts with `lib=<id> (<title>, <n> snippets); others: <id> (<n>), ...`.
 * Without `q` a name only lists the candidates. The question and the name leave the machine; text that looks like a
 * secret, a local path or an e-mail address is refused. At most `max` bytes (default 10,000, from 500 to 100,000).
 */
export async function docs(lib: string, q: string, opt: Opt = {}): Promise<string> {
  const l = String(lib ?? "").trim(), question = String(q ?? "").trim();
  const max = opt.max === undefined ? CAP : opt.max;
  if (!Number.isInteger(max) || max < MIN_MAX || max > MAX_MAX) throw fail(0, `max is a whole number of bytes from ${MIN_MAX} to ${MAX_MAX}`);
  if (opt.version !== undefined && !VERSION.test(String(opt.version))) throw fail(0, "version is letters, digits, . _ - of at most 60 characters, e.g. v14.3.0");
  if (!l || l.length > MAX_NAME || /[\x00-\x1f]/.test(l)) throw fail(0, `lib is a name of at most ${MAX_NAME} characters on one line, or an id such as /vercel/next.js`);
  clean("library name", l);
  if (question.length > MAX_QUESTION) throw fail(0, `the question is longer than ${MAX_QUESTION} characters`);
  if (question) clean("question", question);
  let id: string, head = "";
  if (l.startsWith("/") || OWNER_NAME.test(l)) {
    id = l.startsWith("/") ? l : "/" + l;
    if (!ID.test(id)) throw fail(0, `${JSON.stringify(l)} is not an id like /vercel/next.js (owner and name, optionally a version)`);
    if (!question) throw fail(0, `pass \`q\`, the question, e.g. docs(${JSON.stringify(id)}, "getting started")`);
  } else {
    const rs = await resolve(l, question);
    const [best, ...rest] = rs;
    id = best.id;
    const alt = rest.slice(0, 3).map((r) => `${r.id} (${count(r.snippets ?? undefined)})`).join(", ");
    head = `lib=${id} (${best.title || "?"}, ${count(best.snippets ?? undefined)} snippets)${alt ? `; others: ${alt}` : ""}\n`;
    if (!question) return `${head}pass \`q\`, the question, to get docs, e.g. docs(${JSON.stringify(id)}, "getting started")`;
  }
  const query: Record<string, string> = { libraryId: id, query: question };
  if (opt.version !== undefined) query.version = String(opt.version);
  const x = await http({ adapter: WHO, path: "/v2/context", query });
  if (!x.ok) httpFail(x, { id });
  if (!x.text.trim()) throw fail(x.status, `nothing for ${id} and this question. Make the question more specific, or pick another id: pass the name as lib to see the candidates`);
  return head + cap(x.text, max);
}
