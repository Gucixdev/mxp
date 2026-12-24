// Web search with failover: ddg (free, no key), then searxng (your instance), then brave (key). A backend that is not
// configured on the host is skipped without a request; `backend` asks one only. The answer carries a `next:` line.
import { adapterInfos } from "../core.ts";
import { type Hit, type Q, count } from "../web.ts";
import * as ddg from "../ddg/adapter.ts";
import * as searxng from "../searxng/adapter.ts";
import * as brave from "../brave/adapter.ts";

const BACKENDS = { ddg, searxng, brave } as const;
export type Backend = keyof typeof BACKENDS;
const ORDER: Backend[] = ["ddg", "searxng", "brave"];
const COST: Record<Backend, string> = { ddg: "free, no key, scraping", searxng: "self-hosted, free", brave: "key, $5 per 1,000 requests, $5 of credit a month" };

export type Tried = { backend: Backend; ok: boolean; error?: string };
export type Answer = { results: Hit[]; backend: Backend; tried: Tried[]; skipped: Backend[]; next: string };

/** Which backends are configured on the host (a key or an address is set) and what each costs. */
export async function backends(): Promise<{ name: Backend; configured: boolean; cost: string }[]> {
  const info = await adapterInfos();
  return ORDER.map((name) => ({ name, configured: !!info.find((i) => i.id === name)?.keyed, cost: COST[name] }));
}

export async function search(a: Q & { backend?: Backend }): Promise<Answer> {
  if (a.backend !== undefined && !ORDER.includes(a.backend)) throw new Error(`backend is one of ${ORDER.join(", ")}`);
  const n = count(a.n, 5, 20), q = { query: a.query, site: a.site, recency: a.recency, n };
  const tried: Tried[] = [], skipped: Backend[] = [];
  const answer = (results: Hit[], backend: Backend): Answer => ({ results, backend, tried, skipped, next: results.length ? `next: mediactx.read ${JSON.stringify({ source: results[0].url })}` : "" });
  if (a.backend) {
    const r = await BACKENDS[a.backend].search(q);
    tried.push({ backend: a.backend, ok: true });
    return answer(r, a.backend);
  }
  const conf = new Map((await backends()).map((b) => [b.name, b.configured]));
  for (const b of ORDER) {
    if (!conf.get(b)) { skipped.push(b); continue; }
    try {
      const r = await BACKENDS[b].search(q);
      if (!r.length) throw new Error("no result");
      tried.push({ backend: b, ok: true });
      return answer(r, b);
    } catch (e) { tried.push({ backend: b, ok: false, error: String((e as Error).message ?? e).slice(0, 200) }); }
  }
  throw new Error("no backend answered: " + (tried.map((t) => `${t.backend}: ${t.error}`).join("; ") || "none is configured") + (skipped.length ? ` (not configured: ${skipped.join(", ")})` : ""));
}
