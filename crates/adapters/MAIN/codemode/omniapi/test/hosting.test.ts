import { startFake } from "./fake.ts";
import { useFake } from "./direct.ts";
import { eq, ok, throws, KEY } from "./t.ts";
import * as hosting from "../hosting.ts";

const fake = () => startFake({
  hetzner: (h) => {
    if (h.path === "/servers" && h.method === "GET") return { json: { servers: [{ id: 42, name: "web", status: "running", public_net: { ipv4: { ip: "1.2.3.4" } }, datacenter: { name: "fsn1-dc14" }, server_type: { name: "cx22" } }], meta: { pagination: { next_page: null } } } };
    if (h.path === "/server_types") return { json: { server_types: [{ name: "cx22", cores: 2, memory: 4, disk: 40, prices: [{ price_monthly: { gross: "4.51" } }] }, { name: "old", cores: 1, memory: 1, disk: 10, deprecated: true, prices: [{ price_monthly: { gross: "1" } }] }] } };
    if (h.path === "/servers" && h.method === "POST") return { status: 201, json: { server: { id: 43 } } };
    if (h.path === "/servers/42" && h.method === "DELETE") return { json: { action: { id: 1 } } };
    return { status: 404, text: "?" };
  },
  digitalocean: (h) => {
    if (h.path === "/sizes") return { json: { sizes: [{ slug: "s-1vcpu-1gb", vcpus: 1, memory: 1024, disk: 25, price_monthly: 6, available: true }] } };
    return { status: 404, text: "?" };
  },
});

Deno.test("servers: one shape for the providers that have a key, others are named as skipped", async () => {
  const f = fake(); useFake(f, { HCLOUD_TOKEN: KEY("hcloud") });
  const r = await hosting.servers({});
  eq(r.servers, [{ provider: "hetzner", id: "42", name: "web", status: "running", ip: "1.2.3.4", region: "fsn1-dc14", plan: "cx22" }]);
  ok(r.skipped.includes("digitalocean") && !r.skipped.includes("hetzner"));
  await f.close();
});

Deno.test("plans: cheapest first, deprecated dropped, filters apply", async () => {
  const f = fake(); useFake(f, { HCLOUD_TOKEN: KEY("hcloud"), DIGITALOCEAN_TOKEN: KEY("do") });
  const r = await hosting.plans({ min_ram: 0 });
  eq(r.plans.map((p) => [p.provider, p.plan, p.month]), [["hetzner", "cx22", 4.51], ["digitalocean", "s-1vcpu-1gb", 6]]);
  eq((await hosting.plans({ min_ram: 2 })).plans.map((p) => p.plan), ["cx22"]);
  await f.close();
});

Deno.test("create and delete are dry-run plans until confirm=true", async () => {
  const f = fake(); useFake(f, { HCLOUD_TOKEN: KEY("hcloud") });
  const c = await hosting.create({ provider: "hetzner", name: "n", plan: "cx22", region: "fsn1", image: "debian-12" });
  eq(c.dry_run, true);
  const d = await hosting.remove({ provider: "hetzner", id: "42" });
  eq(d.dry_run, true);
  eq(f.log.filter((h) => h.method === "POST" || h.method === "DELETE").length, 0, "nothing was created or deleted");
  await hosting.create({ provider: "hetzner", name: "n", plan: "cx22", region: "fsn1", image: "debian-12", confirm: true });
  eq(JSON.parse(f.sent("hetzner", "POST")[0].body), { name: "n", server_type: "cx22", location: "fsn1", image: "debian-12" });
  await hosting.remove({ provider: "hetzner", id: "42", confirm: true });
  eq(f.sent("hetzner", "DELETE").length, 1);
  await throws(() => hosting.remove({ provider: "hetzner", id: "42; rm", confirm: true }), /number/);
  await throws(() => hosting.create({ provider: "vultr", name: "n", plan: "p", region: "r", image: "i" }), /hetzner or digitalocean/);
  await f.close();
});
