import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, ok, throws } from "../test/t.ts";
import * as ddg from "./adapter.ts";

const page = await Deno.readTextFile(new URL("./fixture.html", import.meta.url));
const anomaly = await Deno.readTextFile(new URL("./anomaly.html", import.meta.url));

Deno.test("ddg: the parser reads title, real url and snippet, skips ads, strips tracking parameters", () => {
  eq(ddg.parse(page), [
    { title: "Asynchronous Programming in Rust & friends", url: "https://rust-lang.github.io/async-book/?chapter=1#intro", snippet: "Introduction to async in Rust: futures, \"await\" and executors\u2026 it's a guide." },
    { title: "Tokio tutorial", url: "https://tokio.rs/tokio/tutorial?page=2", snippet: "Tokio is an event-driven, non-blocking I/O platform." },
    { title: "A result without a snippet", url: "https://example.org/no-snippet", snippet: "" },
  ]);
});

Deno.test("ddg: the parser is tolerant: empty, a different page, attributes in another order", () => {
  eq(ddg.parse(""), []);
  eq(ddg.parse("<html><body>No results.</body></html>"), []);
  eq(ddg.parse(`<a href="https://a.test/x" class='result__a'>One</a><a class="result__snippet" href="u">Two</a>`), [{ title: "One", url: "https://a.test/x", snippet: "Two" }]);
});

Deno.test("ddg: search is a GET on html.duckduckgo.com with no key; site, recency and n are applied", async () => {
  const f = startFake({ ddg: () => ({ text: page }) });
  useFake(f, {});
  const r = await ddg.search({ query: "rust async", site: "rust-lang.github.io", recency: "week", n: 1 });
  eq(r.length, 1);
  const h = f.sent("ddg")[0];
  eq([h.method, h.path], ["GET", "/html/"]);
  eq(h.query.get("q"), "rust async site:rust-lang.github.io");
  eq(h.query.get("df"), "w");
  eq(h.headers.get("authorization"), null);
  await f.close();
});

Deno.test("ddg: the query is capped and must not be empty; a bad site is refused", async () => {
  const f = startFake({ ddg: () => ({ text: page }) }); useFake(f, {});
  await throws(() => ddg.search({ query: "   " }), /query/);
  await throws(() => ddg.search({ query: "x", site: "a.test/../b" }), /site/);
  await ddg.search({ query: "word ".repeat(200) });
  const q = f.sent("ddg")[0].query.get("q")!;
  ok(q.length <= 400 && q.split(/\s+/).length <= 50, `${q.length} chars`);
  await f.close();
});

Deno.test("ddg: the anomaly (bot check) page and HTTP 429 are named as rate limits, not as an empty result", async () => {
  let f = startFake({ ddg: () => ({ status: 202, text: anomaly }) }); useFake(f, {});
  await throws(() => ddg.search({ query: "x" }), /rate limit|bot check/);
  await f.close();
  f = startFake({ ddg: () => ({ status: 429, text: "slow down" }) }); useFake(f, {});
  await throws(() => ddg.search({ query: "x" }), /429/);
  await f.close();
});
