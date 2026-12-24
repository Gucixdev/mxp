import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, throws } from "../test/t.ts";
import * as searxng from "./adapter.ts";

const body = { results: [
  { title: "Deno", url: "https://deno.com/?utm_source=x", content: "A runtime" },
  { title: "Two", url: "https://two.test/", content: "" },
  { title: "Three", url: "https://three.test/", content: "c" },
] };

Deno.test("searxng: JSON format, time range and n are mapped; the base URL comes from SEARXNG_URL on the host", async () => {
  const f = startFake({ searxng: () => ({ json: body }) });
  useFake(f, {}, { SEARXNG_URL: "http://127.0.0.1:8888" });
  const r = await searxng.search({ query: "deno", n: 2, recency: "month", site: "deno.com" });
  eq(r, [{ title: "Deno", url: "https://deno.com/", snippet: "A runtime" }, { title: "Two", url: "https://two.test/", snippet: "" }]);
  const h = f.sent("searxng")[0];
  eq(h.path, "/search");
  eq([h.query.get("format"), h.query.get("time_range"), h.query.get("q")], ["json", "month", "deno site:deno.com"]);
  await f.close();
});

Deno.test("searxng: without SEARXNG_URL it is not configured and nothing is sent", async () => {
  const f = startFake({ searxng: () => ({ json: body }) });
  useFake(f, {});
  await throws(() => searxng.search({ query: "x" }), /SEARXNG_URL/);
  eq(f.log.length, 0);
  await f.close();
});

Deno.test("searxng: an instance with JSON disabled (403) is an error that says so", async () => {
  const f = startFake({ searxng: () => ({ status: 403, text: "Forbidden" }) });
  useFake(f, {}, { SEARXNG_URL: "http://127.0.0.1:8888" });
  await throws(() => searxng.search({ query: "x" }), /403.*json|json.*403/i);
  await f.close();
});
