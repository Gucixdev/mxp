// The four VPS adapters asked together: hetzner, digitalocean, vultr, linode (those with a key). Plans cheapest first.
// create and remove cover hetzner and digitalocean and are dry-run plans until `confirm: true`.
import { type Done, type Plan, OmniError, adapterInfos } from "../core.ts";
import * as hetzner from "../hetzner/adapter.ts";
import * as digitalocean from "../digitalocean/adapter.ts";
import * as vultr from "../vultr/adapter.ts";
import * as linode from "../linode/adapter.ts";
import type { PlanRow, Server } from "../hetzner/adapter.ts";

export type { PlanRow, Server };
const MODS = { hetzner, digitalocean, vultr, linode } as const;
const NAMES = Object.keys(MODS) as (keyof typeof MODS)[];

async function which(provider?: string): Promise<{ have: (keyof typeof MODS)[]; skipped: string[] }> {
  const names: readonly string[] = !provider || provider === "all" ? NAMES : [provider];
  const bad = names.find((n) => !(NAMES as string[]).includes(n));
  if (bad) throw new OmniError(bad, 0, `unknown provider ${bad} (one of: ${NAMES.join(", ")}, all)`);
  const keyed = new Set((await adapterInfos()).filter((p) => p.keyed).map((p) => p.id));
  const have = names.filter((n) => keyed.has(n)) as (keyof typeof MODS)[], skipped = names.filter((n) => !keyed.has(n));
  if (!have.length) throw new OmniError("", 0, "no key set for " + names.join(", "));
  return { have, skipped };
}

export async function servers(a: { provider?: string } = {}): Promise<{ servers: Server[]; skipped: string[] }> {
  const { have, skipped } = await which(a.provider);
  return { servers: (await Promise.all(have.map((n) => MODS[n].servers()))).flat(), skipped };
}

export async function plans(a: { provider?: string; min_ram?: number; min_cpu?: number; limit?: number } = {}): Promise<{ plans: PlanRow[]; skipped: string[] }> {
  const { have, skipped } = await which(a.provider);
  const rows = (await Promise.all(have.map((n) => MODS[n].plans({ min_ram: a.min_ram, min_cpu: a.min_cpu, limit: 1000 })))).flat();
  rows.sort((x, y) => x.month - y.month || y.ram - x.ram);
  return { plans: rows.slice(0, Math.max(1, a.limit ?? 10)), skipped };
}

type Out = Plan | Done<{ status: number; body: unknown }>;
/** Bills from the moment it exists. */
export async function create(a: { provider: string; name: string; plan: string; region: string; image: string; confirm?: boolean }): Promise<Out> {
  if (a.provider !== "hetzner" && a.provider !== "digitalocean") throw new OmniError(a.provider, 0, "create covers hetzner or digitalocean; for others use omni.api()");
  const { provider, ...rest } = a;
  if (a.confirm) await which(provider);
  return MODS[provider].create(rest);
}

/** Not undoable. */
export async function remove(a: { provider: string; id: string; confirm?: boolean }): Promise<Out> {
  if (!/^\d+$/.test(String(a.id))) throw new OmniError(a.provider, 0, "server id is the number from servers()");
  if (a.provider !== "hetzner" && a.provider !== "digitalocean") throw new OmniError(a.provider, 0, "delete covers hetzner or digitalocean; for others use omni.api()");
  const { provider, ...rest } = a;
  if (a.confirm) await which(provider);
  return MODS[provider].remove(rest);
}
