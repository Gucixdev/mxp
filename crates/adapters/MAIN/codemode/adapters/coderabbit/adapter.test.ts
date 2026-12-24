import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, throws, KEY } from "../test/t.ts";
import { writesOf } from "../test/conform.ts";
import * as coderabbit from "./adapter.ts";

Deno.test("coderabbit: GET /v1/users with the key in the CodeRabbit header, read only", async () => {
  const f = startFake({ coderabbit: () => ({ json: { users: [1, 2] } }) });
  useFake(f, { CODERABBIT_API_KEY: KEY("cr") });
  eq(await coderabbit.get({}), { users: [1, 2] });
  eq(f.sent("coderabbit")[0].path, "/v1/users");
  eq(f.sent("coderabbit")[0].headers.get("x-coderabbitai-api-key"), KEY("cr"));
  eq(await coderabbit.get({ path: "/v1/metrics/reviews", query: { from: "2026-01-01" } }), { users: [1, 2] });
  eq(f.sent("coderabbit")[1].query.get("from"), "2026-01-01");
  eq(writesOf("coderabbit"), []);
  await f.close();
});

Deno.test("coderabbit: only /v1/ paths, no .., no key is a clear error, HTTP errors are short", async () => {
  const f = startFake({ coderabbit: () => ({ status: 403, text: "x".repeat(900) }) });
  useFake(f, { CODERABBIT_API_KEY: KEY("cr") });
  await throws(() => coderabbit.get({ path: "/admin" }), /\/v1\//);
  await throws(() => coderabbit.get({ path: "/v1/../admin" }), /\/v1\//);
  await throws(() => coderabbit.get({ path: "/v1/users" }), /403/);
  eq(f.log.length, 1, "only the last call reached the server");
  useFake(f, {});
  await throws(() => coderabbit.get({}), /CODERABBIT_API_KEY/);
  await f.close();
});
