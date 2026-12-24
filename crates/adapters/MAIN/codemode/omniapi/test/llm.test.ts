import { startFake } from "./fake.ts";
import { useFake } from "./direct.ts";
import { eq, ok, throws, KEY } from "./t.ts";
import * as llm from "../llm.ts";

const chat = (text: string, finish = "stop") => ({ json: { choices: [{ message: { content: text }, finish_reason: finish }], usage: { total_tokens: 7 } } });
const models = (...ids: string[]) => ({ json: { data: ids.map((id) => ({ id })) } });

Deno.test("failover: a 429 provider is skipped, the next answers, and the key never shows", async () => {
  const f = startFake({
    groq: (h) => h.path === "/models" ? models("llama-3.3-70b-versatile") : { status: 429, text: `rate limit for ${KEY("groq")}` },
    cerebras: (h) => h.path === "/models" ? models("gpt-oss-120b") : chat("hello from cerebras"),
  });
  useFake(f, { GROQ_API_KEY: KEY("groq"), CEREBRAS_API_KEY: KEY("cerebras") });
  const a = await llm.ask({ prompt: "hi" });
  eq(a.text, "hello from cerebras"); eq(a.provider, "cerebras"); eq(a.model, "gpt-oss-120b");
  ok(a.tried.some((t) => t.startsWith("groq: 429")), "tried lists groq 429: " + a.tried);
  ok(!JSON.stringify(a).includes("FAKEKEY"), "no key in the answer");
  const chatCall = f.sent("cerebras", "POST")[0];
  eq(chatCall.headers.get("authorization"), "Bearer " + KEY("cerebras"));
  eq(JSON.parse(chatCall.body).messages, [{ role: "user", content: "hi" }]);
  await f.close();
});

Deno.test("keyed providers go before keyless ones, local last, paid only when asked", async () => {
  const f = startFake({});
  useFake(f, { GROQ_API_KEY: KEY("groq"), OPENAI_API_KEY: KEY("openai") });
  const order = (await llm.plan({})).map((p) => p.name);
  eq(order[0], "groq");
  ok(order.indexOf("pollinations") > order.indexOf("groq"), "keyless after keyed");
  ok(order.indexOf("ollama") > order.indexOf("pollinations"), "local after remote keyless");
  ok(!order.includes("openai"), "paid-only provider is left out");
  ok((await llm.plan({ paid: true })).map((p) => p.name).includes("openai"), "paid:true brings it back");
  await f.close();
});

Deno.test("model choice follows `prefer`, and drops embedding and speech models", () => {
  const ids = ["text-embedding-3", "whisper-large", "mixtral-8x7b", "llama-3.3-70b-versatile", "gpt-oss-120b"];
  eq(llm.rank(ids, ["llama-3.3-70b", "gpt-oss"], "general")[0], "llama-3.3-70b-versatile");
  ok(!llm.rank(ids, [], "general").includes("text-embedding-3") && !llm.rank(ids, [], "general").includes("whisper-large"));
  eq(llm.rank(["llama-70b", "qwen2.5-coder-32b"], [], "code")[0], "qwen2.5-coder-32b");
});

Deno.test("explicit provider/model: one provider only, no failover", async () => {
  const f = startFake({ groq: () => ({ status: 500, text: "boom" }), cerebras: () => chat("never asked") });
  useFake(f, { GROQ_API_KEY: KEY("groq"), CEREBRAS_API_KEY: KEY("cerebras") });
  await throws(() => llm.ask({ prompt: "x", model: "groq/llama-x" }), /groq.*500/);
  eq(f.sent("cerebras").length, 0);
  eq(JSON.parse(f.sent("groq", "POST")[0].body).model, "llama-x");
  await f.close();
});

Deno.test("an answer cut by the token limit is continued", async () => {
  let n = 0;
  const f = startFake({ groq: (h) => h.path === "/models" ? models("llama-3.3-70b") : (n++ === 0 ? chat("part one, ", "length") : chat("part two.")) });
  useFake(f, { GROQ_API_KEY: KEY("groq") });
  const a = await llm.ask({ prompt: "long", model: "groq" });
  eq(a.text, "part one, part two."); eq(a.parts, 2); eq(a.truncated, false); eq(a.tokens, 14);
  await f.close();
});

Deno.test("no usable provider is a clear error", async () => {
  const f = startFake({});
  useFake(f, {});
  await throws(() => llm.ask({ prompt: "x", model: "groq" }), /groq: no key/);
  await f.close();
});

Deno.test("council asks several and reports each", async () => {
  const f = startFake({ groq: (h) => h.path === "/models" ? models("llama") : chat("A"), cerebras: () => ({ status: 401, text: "bad key" }) });
  useFake(f, { GROQ_API_KEY: KEY("groq"), CEREBRAS_API_KEY: KEY("cerebras") });
  const r = await llm.council({ prompt: "q", models: ["groq", "cerebras/m"] });
  eq(r.map((x) => [x.model, x.ok]), [["groq", true], ["cerebras/m", false]]);
  eq(r[0].text, "A");
  await f.close();
});
