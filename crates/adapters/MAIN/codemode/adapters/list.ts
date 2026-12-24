// adapters.list(): every adapter of this build with what it may reach, which keys it reads (names only), which of its
// calls write, and its licence line "<SPDX of the code> | <the service's API terms>".
import { adapterInfos } from "./core.ts";

export type Listed = { id: string; about: string; kind: string; hosts: string[]; keys: string[]; keyed: boolean; enabled: boolean; writes: string[]; uses: string[]; licence: string; notes: string };

export async function list(): Promise<Listed[]> {
  return (await adapterInfos()).map((a) => ({ id: a.id, about: a.about, kind: a.kind, hosts: a.hosts, keys: a.keys, keyed: a.keyed, enabled: a.enabled !== false, writes: a.writes, uses: a.uses, licence: `${a.license.spdx} | ${a.license.api_terms}`, notes: a.notes }));
}
