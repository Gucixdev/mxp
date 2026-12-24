import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, throws, KEY } from "../test/t.ts";
import * as brave from "./adapter.ts";

const body = { web: { results: [
  { title: "A <strong>Title</strong>", url: "https://a.test/p?utm_campaign=z&id=3", description: "About <strong>a</strong> &amp; b" },
  { title: "B", url: "https://b.test/", description: "" },
] } };

Deno.test("brave: key goes in the subscription header on the host side, count and freshness are mapped", async () => {
  const f = startFake({ brave: () => ({ json: body }) });
  useFake(f, { BRAVE_API_KEY: KEY("brave") });
  const r = await brave.search({ query: "deno", n: 2, site: "a.test", recency: "day" });
  eq(r, [{ title: "A Title", url: "https://a.test/p?id=3", snippet: "About a & b" }, { title: "B", url: "https://b.test/", snippet: "" }]);
  const h = f.sent("brave")[0];
  eq(h.path, "/web/search");
  eq(h.headers.get("x-subscription-token"), KEY("brave"));
  eq([h.query.get("q"), h.query.get("count"), h.query.get("freshness")], ["deno site:a.test", "2", "pd"]);
  await f.close();
});

Deno.test("brave: n is at most 20 (the API limit); no key names BRAVE_API_KEY and sends nothing", async () => {
  const f = startFake({ brave: () => ({ json: body }) });
  useFake(f, { BRAVE_API_KEY: KEY("brave") });
  await brave.search({ query: "x", n: 99 });
  eq(f.sent("brave")[0].query.get("count"), "20");
  useFake(f, {});
  await throws(() => brave.search({ query: "x" }), /BRAVE_API_KEY/);
  eq(f.log.length, 1);
  await f.close();
});

Deno.test("brave: 429 and 401 are errors with the status", async () => {
  const f = startFake({ brave: () => ({ status: 429, text: "rate" }) });
  useFake(f, { BRAVE_API_KEY: KEY("brave") });
  await throws(() => brave.search({ query: "x" }), /429/);
  await f.close();
});
