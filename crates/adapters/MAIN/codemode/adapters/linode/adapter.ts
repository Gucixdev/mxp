// Linode (Akamai). Servers and plans in one shape (read only). The key stays on the host.
import { json } from "../core.ts";

export type Server = { provider: string; id: string; name: string; status: string; ip: string; region: string; plan: string };
export type PlanRow = { provider: string; plan: string; cpu: number; ram: number; disk: number; month: number };
const P = "linode";
const S = (id: unknown, name: string, status: string, ip: string, region: string, plan: string): Server => ({ provider: P, id: String(id), name, status, ip, region, plan });
const R = (plan: string, cpu: number, ram: number, disk: number, month: number): PlanRow => ({ provider: P, plan, cpu, ram, disk, month });

const filter = (rows: PlanRow[], a: { min_ram?: number; min_cpu?: number; limit?: number }) =>
  rows.filter((x) => x.ram >= (a.min_ram ?? 0) && x.cpu >= (a.min_cpu ?? 0)).sort((x, y) => x.month - y.month || y.ram - x.ram).slice(0, Math.max(1, a.limit ?? 10));
type Filter = { min_ram?: number; min_cpu?: number; limit?: number };

export async function servers(): Promise<Server[]> {
  return ((await json({ adapter: P, path: "/linode/instances", query: { page_size: 500 } })).data ?? []).map((x: any) => S(x.id, x.label ?? "", x.status ?? "", (x.ipv4 ?? [""])[0], x.region ?? "", x.type ?? ""));
}

export async function plans(a: Filter = {}): Promise<PlanRow[]> {
  return filter(((await json({ adapter: P, path: "/linode/types", query: { page_size: 500 } })).data ?? []).map((x: any) => R(x.id, x.vcpus, x.memory / 1024, x.disk / 1024, Number(x.price.monthly))), a);
}
