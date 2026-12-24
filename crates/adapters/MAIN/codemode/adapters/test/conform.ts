// Shared checks. Every adapter that writes lists the names in adapter.json `writes`; this proves each one is a dry-run
// plan without `confirm`: it returns `dry_run: true` and nothing but a GET (or a token refresh) reached the fake server.
import { manifests } from "./direct.ts";
import { eq, ok } from "./t.ts";
import type { Hit } from "./fake.ts";

export function writesOf(id: string): string[] {
  const m = manifests.find((x) => x.id === id);
  ok(m, `no adapter.json for ${id}`);
  return [...(m!.writes ?? [])].sort();
}

export async function dryRunAll(id: string, f: { log: Hit[] }, samples: Record<string, () => Promise<unknown>>, readPosts: string[] = []) {
  eq(Object.keys(samples).sort(), writesOf(id), `${id}: one sample per name in adapter.json writes`);
  for (const [name, call] of Object.entries(samples)) {
    const r = await call() as { dry_run?: boolean; plan?: unknown };
    ok(r && r.dry_run === true && r.plan, `${id}.${name} without confirm must return a dry-run plan, got ${JSON.stringify(r)}`);
  }
  const bad = f.log.filter((h) => h.method !== "GET" && !h.path.endsWith("/token") && !readPosts.includes(h.path));
  eq(bad.map((h) => `${h.method} ${h.path}`), [], `${id}: nothing that writes reached the server`);
}
