import { startFake } from "./fake.ts";
import { useFake } from "./direct.ts";
import { eq, ok, throws, KEY } from "./t.ts";
import * as omni from "../mod.ts";

Deno.test("api: GET goes through with the key in the right place, POST is a plan without confirm", async () => {
  const f = startFake({ coderabbit: () => ({ json: { users: [1, 2] } }), sentry: () => ({ json: { ok: true } }) });
  useFake(f, { CODERABBIT_API_KEY: KEY("cr"), SENTRY_AUTH_TOKEN: KEY("sentry") });
  eq(await omni.api({ service: "coderabbit", path: "/v1/users" }), { users: [1, 2] });
  eq(f.sent("coderabbit")[0].headers.get("x-coderabbitai-api-key"), KEY("cr"));
  const p = await omni.api({ service: "sentry", method: "POST", path: "/x", json: { a: 1 } });
  eq((p as any).dry_run, true);
  eq(f.sent("sentry").length, 0);
  await omni.api({ service: "sentry", method: "POST", path: "/x", json: { a: 1 }, confirm: true });
  eq(f.sent("sentry", "POST").length, 1);
  await f.close();
});

Deno.test("api: unknown service, bad path, and an LLM provider are refused", async () => {
  const f = startFake({}); useFake(f, { GROQ_API_KEY: KEY("groq") });
  await throws(() => omni.api({ service: "nope", path: "/x" }), /unknown service/);
  await throws(() => omni.api({ service: "coderabbit", path: "/v1/../admin" }), /path/);
  await throws(() => omni.api({ service: "groq", path: "/models" }), /unknown service/);
  await f.close();
});

Deno.test("services lists the REST rows with whether a key is set", async () => {
  const f = startFake({}); useFake(f, { CODERABBIT_API_KEY: KEY("cr") });
  const s = await omni.services();
  ok(s.length >= 20);
  eq(s.find((x) => x.name === "coderabbit")?.keyed, true);
  eq(s.find((x) => x.name === "stripe")?.keyed, false);
  await f.close();
});
