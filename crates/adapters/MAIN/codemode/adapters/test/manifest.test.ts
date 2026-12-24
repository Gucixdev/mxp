// Every adapter folder is checked the same way: adapter.json is complete and honest, the files exist, and
// adapters.list() shows each one with its licence line and never a key value.
import { eq, ok } from "./t.ts";
import { hostOf, manifests, useFake } from "./direct.ts";
import { startFake } from "./fake.ts";
import * as adapters from "../mod.ts";

const dir = new URL("../", import.meta.url);
const exists = (p: string) => Deno.stat(new URL(p, dir)).then(() => true, () => false);

Deno.test("every folder under adapters/ has adapter.json, adapter.ts and adapter.test.ts", async () => {
  const folders = [...Deno.readDirSync(dir)].filter((e) => e.isDirectory && e.name !== "test").map((e) => e.name).sort();
  eq(manifests.map((m) => m.id), folders, "one adapter.json per folder, id = folder name");
  for (const m of manifests) for (const f of ["adapter.ts", "adapter.test.ts", ...(m.files ?? [])]) ok(await exists(`${m.id}/${f}`), `${m.id}/${f} is missing`);
});

Deno.test("adapter.json: id, about, kind, hosts, licence with SPDX id and API terms, writes", () => {
  for (const m of manifests) {
    ok(/^[a-z][a-z0-9]*$/.test(m.id), `${m.id}: id is a-z0-9`);
    ok(typeof m.about === "string" && m.about.length > 10 && m.about.length < 260, `${m.id}: about`);
    ok(typeof m.kind === "string" && m.kind, `${m.id}: kind`);
    ok(Array.isArray(m.hosts) && Array.isArray(m.writes), `${m.id}: hosts and writes are lists`);
    ok(m.license?.spdx === "MIT" && typeof m.license.api_terms === "string" && m.license.api_terms.length > 3, `${m.id}: licence`);
    for (const w of m.writes) ok(/^[a-z]+$/.test(w), `${m.id}: write name ${w}`);
  }
});

Deno.test("adapter.json: the base URL host and the token URL host are in `hosts`; a guarded adapter says so", () => {
  for (const m of manifests) {
    if (m.base) { ok(m.base.startsWith("https://"), `${m.id}: https`); ok(m.hosts.includes(hostOf(m.base)), `${m.id}: ${hostOf(m.base)} not in hosts`); }
    if (m.auth?.token_url) ok(m.hosts.includes(hostOf(m.auth.token_url)), `${m.id}: token host not in hosts`);
    if (m.base_env) ok(m.hosts.includes("$" + m.base_env), `${m.id}: base_env needs "$${m.base_env}" in hosts`);
    if (!m.base && !m.base_env) eq(m.hosts, [], `${m.id}: no base, so no hosts`);
    if (m.writes.length && (m.base || m.base_env)) ok(m.guard === true, `${m.id}: writes over HTTP need guard`);
    if (m.guard) ok(m.base, `${m.id}: guard without a base`);
    // names of keys only: no value that looks like a secret
    for (const [k, v] of Object.entries(m.auth ?? {})) if (k.endsWith("env")) ok(/^[A-Z][A-Z0-9_]+$/.test(String(v)), `${m.id}: ${k} must be a variable name`);
  }
});

Deno.test("adapter.json: `uses` names adapters that exist; every name in `writes` is exported by adapter.ts", async () => {
  const ids = manifests.map((m) => m.id);
  for (const m of manifests) {
    for (const u of m.uses ?? []) ok(ids.includes(u), `${m.id} uses ${u}`);
    const mod = await import(new URL(`${m.id}/adapter.ts`, dir).href);
    for (const w of m.writes) ok(typeof mod[w] === "function", `${m.id}: adapter.ts must export ${w}()`);
    ok(Object.values(mod).some((v) => typeof v === "function"), `${m.id}: exports functions`);
  }
});

Deno.test("adapters.list(): every adapter with id, about, hosts, key names, writes and a licence line; no key value", async () => {
  const f = startFake({}); useFake(f, { GOOGLE_CLIENT_ID: "cid-0123456789", HCLOUD_TOKEN: ["FAKE", "KEY-hc-0123456789"].join("") });
  const l = await adapters.list();
  eq(l.map((x) => x.id), manifests.map((m) => m.id));
  const g = l.find((x) => x.id === "gmail")!;
  eq([g.keys.includes("GOOGLE_REFRESH_TOKEN"), g.writes, g.hosts.includes("gmail.googleapis.com")], [true, ["draft", "send"], true]);
  ok(g.licence.startsWith("MIT | https://developers.google.com"), g.licence);
  eq(l.find((x) => x.id === "hetzner")!.keyed, true);
  eq(l.find((x) => x.id === "gmail")!.keyed, false);
  eq(l.find((x) => x.id === "obsidian")!.keyed, true, "no key needed");
  ok(!JSON.stringify(l).includes("0123456789"), "no key value in the list");
  await f.close();
});

Deno.test("adapters/mod.ts exports every adapter folder as a namespace", () => {
  for (const m of manifests) ok(m.id in adapters, `mod.ts misses ${m.id}`);
});
