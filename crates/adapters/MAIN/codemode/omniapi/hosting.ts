// VPS providers asked the same way: servers, plans (cheapest first), create and delete (hetzner, digitalocean).
// Money is the provider's own currency, monthly, as listed. create and remove are dry-run plans until `confirm: true`.
import { type Done, type Plan, OmniError, json, plan, providers } from "./core.ts";

const NAMES = ["hetzner", "digitalocean", "vultr", "linode"] as const;
export type Server = { provider: string; id: string; name: string; status: string; ip: string; region: string; plan: string };
export type PlanRow = { provider: string; plan: string; cpu: number; ram: number; disk: number; month: number };

async function which(provider?: string): Promise<{ have: string[]; skipped: string[] }> {
  const names: readonly string[] = !provider || provider === "all" ? NAMES : [provider];
  const bad = names.find((n) => !(NAMES as readonly string[]).includes(n));
  if (bad) throw new OmniError(bad, 0, `unknown provider ${bad} (one of: ${NAMES.join(", ")}, all)`);
  const keyed = new Set((await providers("hosting")).filter((p) => p.keyed).map((p) => p.name));
  const have = names.filter((n) => keyed.has(n)), skipped = names.filter((n) => !keyed.has(n));
  if (!have.length) throw new OmniError("", 0, "no key set for " + names.join(", "));
  return { have, skipped };
}

async function pages(provider: string, path: string, key: string, more: (j: any) => boolean): Promise<any[]> {
  const out: any[] = [];
  for (let page = 1; page < 50; page++) {
    const j = await json({ provider, path, query: { page, per_page: 200 } });
    out.push(...(j[key] ?? []));
    if (!more(j)) break;
  }
  return out;
}

const ip4 = (x: any) => (x.networks?.v4 ?? []).find((n: any) => n.type === "public")?.ip_address ?? "";

async function listServers(p: string): Promise<Server[]> {
  const S = (id: unknown, name: string, status: string, ip: string, region: string, plan: string): Server => ({ provider: p, id: String(id), name, status, ip, region, plan });
  if (p === "hetzner") return (await pages(p, "/servers", "servers", (j) => !!j.meta?.pagination?.next_page)).map((x) => S(x.id, x.name, x.status, x.public_net?.ipv4?.ip ?? "", x.datacenter?.name ?? "", x.server_type?.name ?? ""));
  if (p === "digitalocean") return (await pages(p, "/droplets", "droplets", (j) => !!j.links?.pages?.next)).map((x) => S(x.id, x.name, x.status, ip4(x), x.region?.slug ?? "", x.size_slug ?? ""));
  if (p === "vultr") return ((await json({ provider: p, path: "/instances", query: { per_page: 500 } })).instances ?? []).map((x: any) => S(x.id, x.label ?? "", x.status ?? "", x.main_ip ?? "", x.region ?? "", x.plan ?? ""));
  return ((await json({ provider: p, path: "/linode/instances", query: { page_size: 500 } })).data ?? []).map((x: any) => S(x.id, x.label ?? "", x.status ?? "", (x.ipv4 ?? [""])[0], x.region ?? "", x.type ?? ""));
}

async function listPlans(p: string): Promise<PlanRow[]> {
  const R = (plan: string, cpu: number, ram: number, disk: number, month: number): PlanRow => ({ provider: p, plan, cpu, ram, disk, month });
  if (p === "hetzner") return ((await json({ provider: p, path: "/server_types", query: { per_page: 200 } })).server_types ?? []).filter((x: any) => !x.deprecated).flatMap((x: any) => {
    const m = (x.prices ?? []).filter((q: any) => q.price_monthly).map((q: any) => Number(q.price_monthly.gross));
    return m.length ? [R(x.name, x.cores, Number(x.memory), x.disk, Math.min(...m))] : [];
  });
  if (p === "digitalocean") return ((await json({ provider: p, path: "/sizes", query: { per_page: 200 } })).sizes ?? []).filter((x: any) => x.available !== false).map((x: any) => R(x.slug, x.vcpus, x.memory / 1024, x.disk, Number(x.price_monthly)));
  if (p === "vultr") return ((await json({ provider: p, path: "/plans", query: { per_page: 500 } })).plans ?? []).map((x: any) => R(x.id, x.vcpu_count, x.ram / 1024, x.disk, Number(x.monthly_cost)));
  return ((await json({ provider: p, path: "/linode/types", query: { page_size: 500 } })).data ?? []).map((x: any) => R(x.id, x.vcpus, x.memory / 1024, x.disk / 1024, Number(x.price.monthly)));
}

export async function servers(a: { provider?: string }): Promise<{ servers: Server[]; skipped: string[] }> {
  const { have, skipped } = await which(a.provider);
  return { servers: (await Promise.all(have.map(listServers))).flat(), skipped };
}

export async function plans(a: { provider?: string; min_ram?: number; min_cpu?: number; limit?: number }): Promise<{ plans: PlanRow[]; skipped: string[] }> {
  const { have, skipped } = await which(a.provider);
  const rows = (await Promise.all(have.map(listPlans))).flat().filter((x) => x.ram >= (a.min_ram ?? 0) && x.cpu >= (a.min_cpu ?? 0));
  rows.sort((x, y) => x.month - y.month || y.ram - x.ram);
  return { plans: rows.slice(0, Math.max(1, a.limit ?? 10)), skipped };
}

/** Bills from the moment it exists. */
export async function create(a: { provider: string; name: string; plan: string; region: string; image: string; confirm?: boolean }): Promise<Plan | Done<{ status: number; body: unknown }>> {
  const spec = a.provider === "hetzner" ? { path: "/servers", body: { name: a.name, server_type: a.plan, location: a.region, image: a.image } }
    : a.provider === "digitalocean" ? { path: "/droplets", body: { name: a.name, size: a.plan, region: a.region, image: a.image } } : null;
  if (!spec) throw new OmniError(a.provider, 0, "create covers hetzner or digitalocean; for others use api()");
  if (!a.confirm) return plan("create server (bills monthly)", a.provider, { path: spec.path, body: spec.body });
  await which(a.provider);
  return { status: 200, body: await json({ provider: a.provider, method: "POST", path: spec.path, json: spec.body, confirm: true }) };
}

/** Not undoable. */
export async function remove(a: { provider: string; id: string; confirm?: boolean }): Promise<Plan | Done<{ status: number; body: unknown }>> {
  if (!/^\d+$/.test(String(a.id))) throw new OmniError(a.provider, 0, "server id is the number from servers()");
  const path = a.provider === "hetzner" ? `/servers/${a.id}` : a.provider === "digitalocean" ? `/droplets/${a.id}` : "";
  if (!path) throw new OmniError(a.provider, 0, "delete covers hetzner or digitalocean; for others use api()");
  if (!a.confirm) return plan("delete server (not undoable)", a.provider, { path });
  await which(a.provider);
  return { status: 200, body: await json({ provider: a.provider, method: "DELETE", path, confirm: true }) };
}
