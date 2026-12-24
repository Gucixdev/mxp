import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, KEY } from "../test/t.ts";
import { writesOf } from "../test/conform.ts";
import * as vultr from "./adapter.ts";

Deno.test("vultr: servers and plans in the common shape; read only", async () => {
  const f = startFake({ vultr: (h) => h.path === "/instances" ? { json: { instances: [{ id: "abc", label: "v", status: "active", main_ip: "9.9.9.9", region: "ams", plan: "vc2-1c-1gb" }] } }
    : h.path === "/plans" ? { json: { plans: [{ id: "vc2-1c-1gb", vcpu_count: 1, ram: 1024, disk: 25, monthly_cost: 5 }] } } : { status: 404, text: "?" } });
  useFake(f, { VULTR_API_KEY: KEY("vultr") });
  eq(await vultr.servers(), [{ provider: "vultr", id: "abc", name: "v", status: "active", ip: "9.9.9.9", region: "ams", plan: "vc2-1c-1gb" }]);
  eq(await vultr.plans({}), [{ provider: "vultr", plan: "vc2-1c-1gb", cpu: 1, ram: 1, disk: 25, month: 5 }]);
  eq(writesOf("vultr"), [], "adapter.json declares no writes");
  eq(f.log.every((h) => h.method === "GET"), true);
  await f.close();
});
