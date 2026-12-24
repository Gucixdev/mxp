import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, ok, throws, KEY } from "../test/t.ts";
import * as websearch from "./adapter.ts";

const page = await Deno.readTextFile(new URL("../ddg/fixture.html", import.meta.url));
const anomaly = await Deno.readTextFile(new URL("../ddg/anomaly.html", import.meta.url));
const sx = { results: [{ title: "SX", url: "https://sx.test/", content: "from searxng" }] };
const bv = { web: { results: [{ title: "BV", url: "https://bv.test/", description: "from brave" }] } };
const env = { SEARXNG_URL: "http://127.0.0.1:8888" };

Deno.test("websearch: ddg first, results plus a next line that points at mediactx.read for the first url", async () => {
  const f = startFake({ ddg: () => ({ text: page }), searxng: () => ({ json: sx }), brave: () => ({ json: bv }) });
  useFake(f, { BRAVE_API_KEY: KEY("brave") }, env);
  const r = await websearch.search({ query: "rust async", n: 2 });
  eq(r.backend, "ddg");
  eq(r.results.map((x) => x.url), ["https://rust-lang.github.io/async-book/?chapter=1#intro", "https://tokio.rs/tokio/tutorial?page=2"]);
  eq(r.next, 'next: mediactx.read {"source":"https://rust-lang.github.io/async-book/?chapter=1#intro"}');
  eq(f.sent("searxng").length + f.sent("brave").length, 0, "no later backend was asked");
  await f.close();
});

Deno.test("websearch: failover ddg -> searxng -> brave, every step is in `tried`", async () => {
  const f = startFake({ ddg: () => ({ status: 202, text: anomaly }), searxng: () => ({ status: 500, text: "boom" }), brave: () => ({ json: bv }) });
  useFake(f, { BRAVE_API_KEY: KEY("brave") }, env);
  const r = await websearch.search({ query: "x" });
  eq(r.backend, "brave");
  eq(r.tried.map((t) => [t.backend, t.ok]), [["ddg", false], ["searxng", false], ["brave", true]]);
  ok(/rate limit|bot check/.test(r.tried[0].error!) && /500/.test(r.tried[1].error!));
  await f.close();
});

Deno.test("websearch: a backend that is not configured is skipped without a request; brave stays off without a key", async () => {
  const f = startFake({ ddg: () => ({ text: "<html></html>" }), searxng: () => ({ json: sx }), brave: () => ({ json: bv }) });
  useFake(f, {});
  await throws(() => websearch.search({ query: "x" }), /ddg.*no result|no backend answered/s);
  eq(f.sent("searxng").length + f.sent("brave").length, 0);
  const s = await websearch.backends();
  eq(s.map((b) => [b.name, b.configured, b.cost]), [["ddg", true, "free, no key, scraping"], ["searxng", false, "self-hosted, free"], ["brave", false, "key, $5 per 1,000 requests, $5 of credit a month"]]);
  await f.close();
});

Deno.test("websearch: backend forces one, with no failover; an unknown backend is refused", async () => {
  const f = startFake({ ddg: () => ({ text: page }), searxng: () => ({ status: 500, text: "boom" }) });
  useFake(f, {}, env);
  await throws(() => websearch.search({ query: "x", backend: "searxng" }), /500/);
  eq(f.sent("ddg").length, 0);
  await throws(() => websearch.search({ query: "x", backend: "bing" as never }), /backend/);
  await f.close();
});

Deno.test("websearch: n defaults to 5, the query is capped, a 200-result page is cut to n", async () => {
  const many = { results: Array.from({ length: 30 }, (_, i) => ({ title: "t" + i, url: `https://x${i}.test/`, content: "c" })) };
  const f = startFake({ ddg: () => ({ text: "" }), searxng: () => ({ json: many }) });
  useFake(f, {}, env);
  const r = await websearch.search({ query: "q".repeat(900) });
  eq([r.backend, r.results.length], ["searxng", 5]);
  ok(f.sent("searxng")[0].query.get("q")!.length <= 400);
  eq(r.next, 'next: mediactx.read {"source":"https://x0.test/"}');
  await f.close();
});
