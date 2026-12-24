import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, KEY } from "../test/t.ts";
import { writesOf } from "../test/conform.ts";
import * as linode from "./adapter.ts";

Deno.test("linode: servers and plans in the common shape; read only", async () => {
  const f = startFake({ linode: (h) => h.path === "/linode/instances" ? { json: { data: [{ id: 11, label: "l", status: "running", ipv4: ["8.8.4.4"], region: "eu-west", type: "g6-nanode-1" }] } }
    : h.path === "/linode/types" ? { json: { data: [{ id: "g6-nanode-1", vcpus: 1, memory: 1024, disk: 25600, price: { monthly: 5 } }] } } : { status: 404, text: "?" } });
  useFake(f, { LINODE_TOKEN: KEY("linode") });
  eq(await linode.servers(), [{ provider: "linode", id: "11", name: "l", status: "running", ip: "8.8.4.4", region: "eu-west", plan: "g6-nanode-1" }]);
  eq(await linode.plans({}), [{ provider: "linode", plan: "g6-nanode-1", cpu: 1, ram: 1, disk: 25, month: 5 }]);
  eq(writesOf("linode"), [], "adapter.json declares no writes");
  await f.close();
});
