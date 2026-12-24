// Vultr. Servers and plans in one shape (read only). The key stays on the host.
import { json } from "../core.ts";

export type Server = { provider: string; id: string; name: string; status: string; ip: string; region: string; plan: string };
export type PlanRow = { provider: string; plan: string; cpu: number; ram: number; disk: number; month: number };
const P = "vultr";
const S = (id: unknown, name: string, status: string, ip: string, region: string, plan: string): Server => ({ provider: P, id: String(id), name, status, ip, region, plan });
const R = (plan: string, cpu: number, ram: number, disk: number, month: number): PlanRow => ({ provider: P, plan, cpu, ram, disk, month });

const filter = (rows: PlanRow[], a: { min_ram?: number; min_cpu?: number; limit?: number }) =>
  rows.filter((x) => x.ram >= (a.min_ram ?? 0) && x.cpu >= (a.min_cpu ?? 0)).sort((x, y) => x.month - y.month || y.ram - x.ram).slice(0, Math.max(1, a.limit ?? 10));
type Filter = { min_ram?: number; min_cpu?: number; limit?: number };

export async function servers(): Promise<Server[]> {
  return ((await json({ adapter: P, path: "/instances", query: { per_page: 500 } })).instances ?? []).map((x: any) => S(x.id, x.label ?? "", x.status ?? "", x.main_ip ?? "", x.region ?? "", x.plan ?? ""));
}

export async function plans(a: Filter = {}): Promise<PlanRow[]> {
  return filter(((await json({ adapter: P, path: "/plans", query: { per_page: 500 } })).plans ?? []).map((x: any) => R(x.id, x.vcpu_count, x.ram / 1024, x.disk, Number(x.monthly_cost))), a);
}
