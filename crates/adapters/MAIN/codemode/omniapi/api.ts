// The generic REST door: any `rest:*` row of the table (20 services: CDN, domains, payments, error trackers, ...). The services
// that have their own adapter (mail, notes, hosting, CodeRabbit, ...) are in ../adapters/. GET runs at once; anything else is a
// dry-run plan until `confirm: true`.
import { type Plan, OmniError, brief, http, plan, providers } from "./core.ts";

const isRest = (k: string) => k.startsWith("rest:");

export async function services(): Promise<{ name: string; kind: string; keyed: boolean; docs: string }[]> {
  return (await providers()).filter((p) => isRest(p.kind)).map((p) => ({ name: p.name, kind: p.kind.replace("rest:", ""), keyed: p.keyed, docs: p.signup }));
}

export async function api(a: { service: string; path: string; method?: string; query?: Record<string, string | number | boolean>; json?: unknown; body?: string; confirm?: boolean }): Promise<unknown | Plan> {
  const svc = (await providers()).find((p) => p.name === a.service && isRest(p.kind));
  if (!svc) throw new OmniError(a.service, 0, `unknown service ${a.service} (services() lists them)`);
  if (!a.path.startsWith("/") || a.path.includes("..") || a.path.includes("?") || a.path.includes("#")) throw new OmniError(a.service, 0, `bad path ${a.path} (starts with /, no .., put the query in \`query\`)`);
  const method = (a.method ?? "GET").toUpperCase();
  if (!["GET", "HEAD"].includes(method) && !a.confirm) return plan(`${method} ${a.path}`, a.service, { query: a.query, json: a.json, body: a.body });
  const r = await http({ provider: a.service, method, path: a.path, query: a.query, json: a.json, body: a.body, confirm: a.confirm });
  if (!r.ok) throw new OmniError(a.service, r.status, `${a.service}: ${r.status} ${brief(r.text, 300)}`);
  try { return JSON.parse(r.text); } catch { return r.text; }
}
