// Shared by the account adapters (slack, gcal, gdrive, gdocs, gsheets, mscal, onedrive): short error messages that say what
// happened, the 429 wait, the answer cap with a `[cut: ...]` footer, the privacy check on outgoing text, one text line per row.
// Nothing here sees a token: the host adds it and scrubs it from every answer.
import { type AReq, type Res, OmniError, brief, http } from "./core.ts";
import { leaks } from "./privacy.ts";

/** An answer is cut at this many bytes unless `max` says otherwise (500 to 100,000). */
export const CAP = 8000, MIN_MAX = 500, MAX_MAX = 100000;
/** `key` says what to set when there is no token; `scope` is named when the service answers 403. */
export type Hints = { key: string; scope?: string };

export const fail = (who: string, status: number, m: string) => new OmniError(who, status, `${who}: ${m}`);

/** `max`: whole bytes from 500 to 100,000, default 8,000. */
export function maxOf(who: string, v?: number): number {
  const m = v ?? CAP;
  if (!Number.isInteger(m) || m < MIN_MAX || m > MAX_MAX) throw fail(who, 0, `max is a whole number of bytes from ${MIN_MAX} to ${MAX_MAX}`);
  return m;
}
/** `limit`: a whole number from 1 to `top`, default `def`. */
export function limitOf(who: string, v: number | undefined, def = 20, top = 100): number {
  const n = v ?? def;
  if (!Number.isInteger(n) || n < 1 || n > top) throw fail(who, 0, `limit is a whole number from 1 to ${top}`);
  return n;
}

/** Refuses text that looks like a secret, a local path or an e-mail address: it is about to leave the machine. */
export function clean(who: string, what: string, text: string) {
  const bad = leaks(text);
  if (bad) throw fail(who, 0, `the ${what} looks like it holds ${bad}; nothing was sent`);
}
/** A value that is one line of at most `n` characters. */
export function oneLine(who: string, what: string, v: unknown, n = 300): string {
  const s = String(v ?? "");
  if (!s.trim() || s.length > n || /[\x00-\x1f]/.test(s)) throw fail(who, 0, `${what} is one line of 1 to ${n} characters`);
  return s;
}
/** A text of 1 to `n` characters (newlines are fine). */
export function textOf(who: string, what: string, v: unknown, n: number): string {
  const s = String(v ?? "");
  if (!s.trim() || s.length > n || /[\x00-\x08\x0b\x0c\x0e-\x1f]/.test(s)) throw fail(who, 0, `${what} is a text of 1 to ${n} characters`);
  return s;
}

/** One row of a text answer: tab separated, no tab or newline inside a column. */
export const line = (...c: unknown[]) => c.map((x) => String(x ?? "").replace(/[\t\r\n]+/g, " ").trim()).join("\t");

/** The first `max` bytes of `text`, cut at a line; a last line says how many bytes there are and how to get more. */
export function cap(text: string, max: number): string {
  const enc = new TextEncoder(), b = enc.encode(text);
  if (b.length <= max) return text;
  let head = new TextDecoder().decode(b.subarray(0, max)).replace(/\ufffd+$/, "");
  const nl = head.lastIndexOf("\n");
  if (nl > max / 2) head = head.slice(0, nl + 1);
  return `${head}${head.endsWith("\n") ? "" : "\n"}[cut: ${enc.encode(head).length} of ${b.length} bytes shown; pass {max: ${Math.min(b.length, MAX_MAX)}} (at most ${MAX_MAX}) or narrow the query]`;
}
/** A list answer: a header line, the rows, a cut footer, and a line when the service has more than was asked for. */
export function table(head: string, rows: string[], max: number, more = false): string {
  const body = rows.length ? cap([head, ...rows].join("\n"), max) : "(nothing found)";
  return more ? `${body}\n[more exist: raise limit or narrow the query]` : body;
}

/** What the service says in a JSON error body (Google and Graph: error.message), short. */
function said(text: string): string {
  try {
    const j = JSON.parse(text);
    const m = j?.error?.message ?? (typeof j?.error === "string" ? j.error : j?.message);
    if (typeof m === "string" && m) return brief(m, 160);
  } catch { /* not JSON */ }
  return brief(text, 120);
}
/** "wait 30 s" from a Retry-After header in seconds; otherwise "wait". */
export const waitOf = (x: Res) => { const s = x.headers["retry-after"]; return s && /^\d{1,6}$/.test(s) ? `wait ${s} s` : "wait"; };

export function httpFail(who: string, x: Res, h: Hints): never {
  const s = x.status;
  if (s === 429 || (s === 403 && /rateLimitExceeded|userRateLimitExceeded|RESOURCE_EXHAUSTED/.test(x.text))) throw fail(who, 429, `rate limited (HTTP ${s}): ${waitOf(x)}, then try again`);
  if (s === 401) throw fail(who, 401, `HTTP 401: the token was rejected or has expired. ${h.key}`);
  if (s === 403) throw fail(who, 403, `HTTP 403: access denied${h.scope ? ` (the token needs ${h.scope})` : ""}: ${said(x.text)}`);
  if (s === 404) throw fail(who, 404, `HTTP 404: not found: ${said(x.text)}`);
  if (s >= 500) throw fail(who, s, `HTTP ${s}: the service failed; try again later`);
  throw fail(who, s, `HTTP ${s}: ${said(x.text)}`);
}

/** One request that must succeed (2xx); a refusal of the host or an HTTP error is an error that says what happened. */
export async function call(who: string, r: Omit<AReq, "adapter">, h: Hints): Promise<Res> {
  let x: Res;
  try {
    x = await http({ ...r, adapter: who } as AReq);
  } catch (e) {
    const m = String((e as Error).message ?? e);
    if (/no key/.test(m)) throw fail(who, 0, `no token. ${h.key}`);
    const t = /token(?: endpoint answered)? (\d{3})/.exec(m);
    if (t) throw fail(who, 0, `the token endpoint refused the refresh (HTTP ${t[1]}). ${h.key}`);
    throw e;
  }
  if (!x.ok) httpFail(who, x, h);
  return x;
}
/** `call`, with the answer parsed as JSON ({} when empty). */
export async function jcall<T = any>(who: string, r: Omit<AReq, "adapter">, h: Hints): Promise<T> {
  const x = await call(who, r, h);
  try { return (x.text ? JSON.parse(x.text) : {}) as T; } catch { throw fail(who, x.status, `the reply is not JSON: ${brief(x.text, 80)}`); }
}
