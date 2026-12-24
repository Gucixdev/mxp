import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, throws, KEY } from "../test/t.ts";
import * as jev from "./adapter.ts";

Deno.test("jev: one POST that only reads, answers come back, key is a bearer on the host side", async () => {
  const f = startFake({ jev: () => ({ json: { answers: { urgent: { answer: "yes", p: 0.93 } } } }) });
  useFake(f, { TYPESAFE_API_KEY: KEY("jev") });
  const r = await jev.ask({ state: "the server is down", questions: { urgent: { type: "noul", instructions: "is it urgent?" } } });
  eq(r, { urgent: { answer: "yes", p: 0.93 } });
  const hit = f.sent("jev", "POST")[0];
  eq(hit.path, "/v1/systemone");
  eq(hit.headers.get("authorization"), "Bearer " + KEY("jev"));
  eq(JSON.parse(hit.body).model, "jev-latest");
  await f.close();
});

Deno.test("jev: empty state or questions are refused before any request, HTTP errors are short", async () => {
  const f = startFake({ jev: () => ({ status: 401, text: "no" }) });
  useFake(f, { TYPESAFE_API_KEY: KEY("jev") });
  await throws(() => jev.ask({ state: "", questions: { a: { type: "noul", instructions: "x" } } }), /state/);
  await throws(() => jev.ask({ state: "s", questions: {} }), /questions/);
  eq(f.log.length, 0);
  await throws(() => jev.ask({ state: "s", questions: { a: { type: "noul", instructions: "x" } } }), /401/);
  await f.close();
});
