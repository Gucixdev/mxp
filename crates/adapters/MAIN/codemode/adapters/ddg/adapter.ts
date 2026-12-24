// DuckDuckGo through its HTML endpoint (html.duckduckgo.com/html/): no key. This is scraping: the page has no contract,
// it may answer with a bot check (HTTP 202 or 429) or change its markup. The parser is tolerant and has a fixture.
import { OmniError, http } from "../core.ts";
import { type Hit, type Q, count, decode, query, recency, rows } from "../web.ts";

const DF = { day: "d", week: "w", month: "m", year: "y" } as const;
const attrs = (s: string): Record<string, string> => {
  const o: Record<string, string> = {};
  for (const m of s.matchAll(/([\w:-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g)) o[m[1].toLowerCase()] = decode(m[2] ?? m[3] ?? "");
  return o;
};
/** The page behind a redirect link `//duckduckgo.com/l/?uddg=<url>`; a plain http(s) link is returned as it is. */
function target(href: string): string {
  const h = href.startsWith("//") ? "https:" + href : href;
  try {
    const u = new URL(h);
    const g = u.searchParams.get("uddg");
    if (g) return g;
    return u.hostname.endsWith("duckduckgo.com") ? "" : h;
  } catch { return ""; }
}

/** Results of a result page, in page order; ads are skipped. Tolerant: unknown markup gives fewer rows, not an exception. */
export function parse(html: string): Hit[] {
  const raw: { title: string; url: string; snippet: string }[] = [];
  let cur: { title: string; url: string; snippet: string } | null = null;
  for (const m of html.matchAll(/<a\b([^>]*)>([\s\S]*?)<\/a>/gi)) {
    const a = attrs(m[1]), cls = (a["class"] ?? "").split(/\s+/);
    if (cls.includes("result__a")) {
      const ad = /\/y\.js|ad_provider|ad_domain/.test(a["href"] ?? "");
      cur = ad ? null : { title: m[2], url: target(a["href"] ?? ""), snippet: "" };
      if (cur) raw.push(cur);
    } else if (cls.includes("result__snippet") && cur && !cur.snippet) cur.snippet = m[2];
  }
  return rows(raw, 1000);
}

export async function search(a: Q): Promise<Hit[]> {
  const q = query("ddg", a), r = recency("ddg", a.recency);
  const x = await http({ adapter: "ddg", path: "/html/", query: r ? { q, df: DF[r] } : { q } });
  if (/anomaly-modal|anomaly\.js/.test(x.text) || x.status === 202) throw new OmniError("ddg", x.status, "ddg: rate limit (bot check page); wait, or use searxng or brave");
  if (!x.ok) throw new OmniError("ddg", x.status, `ddg: ${x.status} ${x.text.replace(/\s+/g, " ").slice(0, 120)}`);
  return parse(x.text).slice(0, count(a.n, 10, 30));
}
