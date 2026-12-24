import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, throws, KEY } from "../test/t.ts";
import { dryRunAll } from "../test/conform.ts";
import * as digitalocean from "./adapter.ts";

const fake = () => startFake({
  digitalocean: (h) => {
    if (h.path === "/droplets" && h.method === "GET") return { json: { droplets: [{ id: 7, name: "d", status: "active", networks: { v4: [{ type: "private", ip_address: "10.0.0.1" }, { type: "public", ip_address: "5.6.7.8" }] }, region: { slug: "fra1" }, size_slug: "s-1vcpu-1gb" }], links: {} } };
    if (h.path === "/sizes") return { json: { sizes: [{ slug: "s-1vcpu-1gb", vcpus: 1, memory: 1024, disk: 25, price_monthly: 6, available: true }, { slug: "gone", vcpus: 1, memory: 1024, disk: 25, price_monthly: 1, available: false }] } };
    if (h.path === "/droplets" && h.method === "POST") return { status: 202, json: { droplet: { id: 8 } } };
    if (h.path === "/droplets/7" && h.method === "DELETE") return { status: 204, text: "" };
    return { status: 404, text: "?" };
  },
});
const keys = { DIGITALOCEAN_TOKEN: KEY("do") };

Deno.test("digitalocean: droplets in one shape (public ipv4), sizes that are available", async () => {
  const f = fake(); useFake(f, keys);
  eq(await digitalocean.servers(), [{ provider: "digitalocean", id: "7", name: "d", status: "active", ip: "5.6.7.8", region: "fra1", plan: "s-1vcpu-1gb" }]);
  eq((await digitalocean.plans({})).map((p) => [p.plan, p.ram, p.month]), [["s-1vcpu-1gb", 1, 6]]);
  await f.close();
});

Deno.test("digitalocean: create and remove are dry-run plans until confirm=true", async () => {
  const f = fake(); useFake(f, keys);
  const spec = { name: "n", plan: "s-1vcpu-1gb", region: "fra1", image: "debian-12-x64" };
  await dryRunAll("digitalocean", f, { create: () => digitalocean.create(spec), remove: () => digitalocean.remove({ id: "7" }) });
  await digitalocean.create({ ...spec, confirm: true });
  eq(JSON.parse(f.sent("digitalocean", "POST")[0].body), { name: "n", size: "s-1vcpu-1gb", region: "fra1", image: "debian-12-x64" });
  await digitalocean.remove({ id: "7", confirm: true });
  eq(f.sent("digitalocean", "DELETE").length, 1);
  await throws(() => digitalocean.remove({ id: "x", confirm: true }), /number/);
  await f.close();
});
