// Shared by the web search adapters (ddg, searxng, brave, websearch): one result shape, the query cap, the site filter,
// the recency words, tracking parameters stripped from result URLs, HTML to plain text.
import { OmniError } from "./core.ts";

export type Hit = { title: string; url: string; snippet: string };
export type Recency = "day" | "week" | "month" | "year";
export type Q = { query: string; n?: number; site?: string; recency?: Recency };

export const MAX_CHARS = 400, MAX_WORDS = 50;
const RECENCY: Recency[] = ["day", "week", "month", "year"];

/** The query as sent: trimmed, at most 50 words and 400 characters, `site:` added. Throws on an empty query or a bad site. */
export function query(who: string, a: Q): string {
  let q = String(a.query ?? "").replace(/\s+/g, " ").trim();
  if (!q) throw new OmniError(who, 0, "query is empty");
  q = q.split(" ").slice(0, MAX_WORDS).join(" ").slice(0, MAX_CHARS).trim();
  if (a.site !== undefined) {
    if (!/^[a-z0-9][a-z0-9.-]*(\/[\w./~-]*)?$/i.test(a.site) || a.site.includes("..")) throw new OmniError(who, 0, `site is a host or a host/path, not ${String(a.site).slice(0, 40)}`);
    q += ` site:${a.site}`;
  }
  return q;
}

export function recency(who: string, r?: string): Recency | undefined {
  if (r === undefined) return undefined;
  if (!(RECENCY as string[]).includes(r)) throw new OmniError(who, 0, `recency is one of ${RECENCY.join(", ")}`);
  return r as Recency;
}

export const count = (n: number | undefined, dflt: number, max: number) => Math.max(1, Math.min(Math.floor(n ?? dflt), max));

const TRACKING = /^(utm_.*|fbclid|gclid|dclid|msclkid|yclid|igshid|mc_cid|mc_eid|_hsenc|_hsmi|mkt_tok|ref|ref_src|ref_url|spm|vero_.*|oly_.*|wickedid|cmpid)$/i;
/** A result URL without tracking parameters; "" when it is not an http(s) URL. */
export function clean(u: string): string {
  try {
    const x = new URL(u);
    if (x.protocol !== "https:" && x.protocol !== "http:") return "";
    for (const k of [...x.searchParams.keys()]) if (TRACKING.test(k)) x.searchParams.delete(k);
    return x.toString();
  } catch { return ""; }
}

const ENT: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " ", hellip: "\u2026", ndash: "\u2013", mdash: "\u2014", rsquo: "\u2019", lsquo: "\u2018", ldquo: "\u201c", rdquo: "\u201d" };
export const decode = (s: string) => s.replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (m, e: string) => {
  if (e[0] === "#") { const c = e[1].toLowerCase() === "x" ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10); return c > 0 && c < 0x110000 ? String.fromCodePoint(c) : m; }
  return ENT[e.toLowerCase()] ?? m;
});
/** HTML to one line of text: tags dropped, entities decoded, spaces collapsed. */
export const text = (html: string) => decode(html.replace(/<[^>]*>/g, "")).replace(/\s+/g, " ").trim();

/** The common cleaning of a backend's rows: http(s) URLs only, tracking parameters gone, text plain, at most `n`. */
export function rows(raw: { title?: unknown; url?: unknown; snippet?: unknown }[], n: number): Hit[] {
  const out: Hit[] = [];
  for (const r of raw) {
    const url = clean(String(r.url ?? ""));
    if (!url) continue;
    out.push({ title: text(String(r.title ?? "")) || url, url, snippet: text(String(r.snippet ?? "")) });
    if (out.length >= n) break;
  }
  return out;
}
