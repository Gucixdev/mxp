// DigitalOcean. Servers and plans in one shape and, with `confirm: true`, create and remove. The key stays on the host.
import { type Done, type Plan, OmniError, json, plan } from "../core.ts";

export type Server = { provider: string; id: string; name: string; status: string; ip: string; region: string; plan: string };
export type PlanRow = { provider: string; plan: string; cpu: number; ram: number; disk: number; month: number };
const P = "digitalocean";
const S = (id: unknown, name: string, status: string, ip: string, region: string, plan: string): Server => ({ provider: P, id: String(id), name, status, ip, region, plan });
const R = (plan: string, cpu: number, ram: number, disk: number, month: number): PlanRow => ({ provider: P, plan, cpu, ram, disk, month });

async function pages(path: string, key: string, more: (j: any) => boolean): Promise<any[]> {
  const out: any[] = [];
  for (let page = 1; page < 50; page++) {
    const j = await json({ adapter: P, path, query: { page, per_page: 200 } });
    out.push(...(j[key] ?? []));
    if (!more(j)) break;
  }
  return out;
}

const filter = (rows: PlanRow[], a: { min_ram?: number; min_cpu?: number; limit?: number }) =>
  rows.filter((x) => x.ram >= (a.min_ram ?? 0) && x.cpu >= (a.min_cpu ?? 0)).sort((x, y) => x.month - y.month || y.ram - x.ram).slice(0, Math.max(1, a.limit ?? 10));
type Filter = { min_ram?: number; min_cpu?: number; limit?: number };

const ip4 = (x: any) => (x.networks?.v4 ?? []).find((n: any) => n.type === "public")?.ip_address ?? "";

export async function servers(): Promise<Server[]> {
  return (await pages("/droplets", "droplets", (j) => !!j.links?.pages?.next)).map((x) => S(x.id, x.name, x.status, ip4(x), x.region?.slug ?? "", x.size_slug ?? ""));
}

export async function plans(a: Filter = {}): Promise<PlanRow[]> {
  const rows = ((await json({ adapter: P, path: "/sizes", query: { per_page: 200 } })).sizes ?? []).filter((x: any) => x.available !== false).map((x: any) => R(x.slug, x.vcpus, x.memory / 1024, x.disk, Number(x.price_monthly)));
  return filter(rows, a);
}

/** Bills from the moment it exists. */
export async function create(a: { name: string; plan: string; region: string; image: string; confirm?: boolean }): Promise<Plan | Done<{ status: number; body: unknown }>> {
  const body = { name: a.name, size: a.plan, region: a.region, image: a.image };
  if (!a.confirm) return plan("create server (bills monthly)", P, { path: "/droplets", body });
  return { status: 200, body: await json({ adapter: P, method: "POST", path: "/droplets", json: body, confirm: true }) };
}

/** Not undoable. */
export async function remove(a: { id: string; confirm?: boolean }): Promise<Plan | Done<{ status: number; body: unknown }>> {
  if (!/^\d+$/.test(String(a.id))) throw new OmniError(P, 0, "server id is the number from servers()");
  const path = `/droplets/${a.id}`;
  if (!a.confirm) return plan("delete server (not undoable)", P, { path });
  return { status: 200, body: await json({ adapter: P, method: "DELETE", path, confirm: true }) };
}
