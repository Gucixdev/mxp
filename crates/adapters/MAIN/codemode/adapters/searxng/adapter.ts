// A SearXNG instance that you run (format=json must be on). The host reads its address from SEARXNG_URL.
import { OmniError, http } from "../core.ts";
import { type Hit, type Q, count, query, recency, rows } from "../web.ts";

export async function search(a: Q): Promise<Hit[]> {
  const q = query("searxng", a), r = recency("searxng", a.recency);
  const x = await http({ adapter: "searxng", path: "/search", query: r ? { q, format: "json", time_range: r } : { q, format: "json" } });
  if (x.status === 403) throw new OmniError("searxng", 403, "searxng: 403, the instance may not allow format=json (search.formats in settings.yml)");
  if (!x.ok) throw new OmniError("searxng", x.status, `searxng: ${x.status} ${x.text.replace(/\s+/g, " ").slice(0, 120)}`);
  let j: { results?: { title?: string; url?: string; content?: string }[] };
  try { j = JSON.parse(x.text); } catch { throw new OmniError("searxng", x.status, "searxng: the answer is not JSON (format=json is off?)"); }
  return rows((j.results ?? []).map((v) => ({ title: v.title, url: v.url, snippet: v.content })), count(a.n, 10, 30));
}
