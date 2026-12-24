// Brave Search API (web search). Needs BRAVE_API_KEY on the host; costs money beyond the monthly credit (see adapter.json).
import { OmniError, http } from "../core.ts";
import { type Hit, type Q, count, query, recency, rows } from "../web.ts";

const FRESH = { day: "pd", week: "pw", month: "pm", year: "py" } as const;

export async function search(a: Q): Promise<Hit[]> {
  const q = query("brave", a), r = recency("brave", a.recency), n = count(a.n, 10, 20);
  const x = await http({ adapter: "brave", path: "/web/search", query: { q, count: n, text_decorations: false, ...(r ? { freshness: FRESH[r] } : {}) } });
  if (!x.ok) throw new OmniError("brave", x.status, `brave: ${x.status} ${x.text.replace(/\s+/g, " ").slice(0, 120)}`);
  const j = JSON.parse(x.text || "{}") as { web?: { results?: { title?: string; url?: string; description?: string }[] } };
  return rows((j.web?.results ?? []).map((v) => ({ title: v.title, url: v.url, snippet: v.description })), n);
}
