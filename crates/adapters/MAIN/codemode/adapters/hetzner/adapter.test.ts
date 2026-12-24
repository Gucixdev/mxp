import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, throws, KEY } from "../test/t.ts";
import { dryRunAll } from "../test/conform.ts";
import * as hetzner from "./adapter.ts";

const fake = () => startFake({
  hetzner: (h) => {
    if (h.path === "/servers" && h.method === "GET") return { json: { servers: [{ id: 42, name: "web", status: "running", public_net: { ipv4: { ip: "1.2.3.4" } }, datacenter: { name: "fsn1-dc14" }, server_type: { name: "cx22" } }], meta: { pagination: { next_page: null } } } };
    if (h.path === "/server_types") return { json: { server_types: [{ name: "cx22", cores: 2, memory: 4, disk: 40, prices: [{ price_monthly: { gross: "4.51" } }] }, { name: "old", cores: 1, memory: 1, disk: 10, deprecated: true, prices: [{ price_monthly: { gross: "1" } }] }] } };
    if (h.path === "/servers" && h.method === "POST") return { status: 201, json: { server: { id: 43 } } };
    if (h.path === "/servers/42" && h.method === "DELETE") return { json: { action: { id: 1 } } };
    return { status: 404, text: "?" };
  },
});
const keys = { HCLOUD_TOKEN: KEY("hcloud") };

Deno.test("hetzner: servers in one shape, plans cheapest first with deprecated dropped", async () => {
  const f = fake(); useFake(f, keys);
  eq(await hetzner.servers(), [{ provider: "hetzner", id: "42", name: "web", status: "running", ip: "1.2.3.4", region: "fsn1-dc14", plan: "cx22" }]);
  eq((await hetzner.plans({})).map((p) => [p.plan, p.month]), [["cx22", 4.51]]);
  eq((await hetzner.plans({ min_ram: 8 })).length, 0);
  eq(f.sent("hetzner")[0].headers.get("authorization"), "Bearer " + KEY("hcloud"));
  await f.close();
});

Deno.test("hetzner: create and remove are dry-run plans until confirm=true", async () => {
  const f = fake(); useFake(f, keys);
  const spec = { name: "n", plan: "cx22", region: "fsn1", image: "debian-12" };
  const c = await hetzner.create(spec);
  eq((c as any).plan.action, "create server (bills monthly)");
  await dryRunAll("hetzner", f, { create: () => hetzner.create(spec), remove: () => hetzner.remove({ id: "42" }) });
  await hetzner.create({ ...spec, confirm: true });
  eq(JSON.parse(f.sent("hetzner", "POST")[0].body), { name: "n", server_type: "cx22", location: "fsn1", image: "debian-12" });
  await hetzner.remove({ id: "42", confirm: true });
  eq(f.sent("hetzner", "DELETE").length, 1);
  await throws(() => hetzner.remove({ id: "42; rm", confirm: true }), /number/);
  await f.close();
});
