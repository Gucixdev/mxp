import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, throws, KEY } from "../test/t.ts";
import { dryRunAll } from "../test/conform.ts";
import * as notion from "./adapter.ts";

const fake = () => startFake({
  notion: (h) => {
    if (h.path === "/search") return { json: { results: [{ id: "p1", object: "page", properties: { Name: { type: "title", title: [{ plain_text: "Plan" }] } } }] } };
    if (h.path === "/blocks/p1/children") return { json: { results: [{ type: "paragraph", paragraph: { rich_text: [{ plain_text: "line one" }] } }, { type: "heading_1", heading_1: { rich_text: [{ plain_text: "H" }] } }] } };
    if (h.path === "/pages") return { json: { id: "np1", url: "https://notion.test/np1" } };
    return { status: 404, text: "?" };
  },
});

Deno.test("notion: search (a POST that only reads) and read need no confirm", async () => {
  const f = fake(); useFake(f, { NOTION_API_KEY: KEY("notion") });
  eq(await notion.search({ query: "plan" }), [{ id: "p1", type: "page", title: "Plan" }]);
  eq(await notion.read({ id: "p1" }), "line one\nH");
  const hit = f.sent("notion", "POST")[0];
  eq(hit.headers.get("notion-version"), "2022-06-28");
  eq(hit.headers.get("authorization"), "Bearer " + KEY("notion"));
  await f.close();
});

Deno.test("notion: create is a dry-run plan until confirm=true", async () => {
  const f = fake(); useFake(f, { NOTION_API_KEY: KEY("notion") });
  const p = await notion.create({ parent: "p1", title: "T", text: "a\n\nb" });
  eq(p.dry_run, true);
  eq((p as any).plan.paragraphs, 2);
  // /search is a POST that only reads (read_post in adapter.json); only /pages would write
  await dryRunAll("notion", f, { create: () => notion.create({ parent: "p1", title: "T" }) }, ["/search"]);
  const r = await notion.create({ parent: "p1", title: "T", text: "a\n\nb", confirm: true });
  eq((r as any).id, "np1");
  eq(JSON.parse(f.sent("notion", "POST").find((h) => h.path === "/pages")!.body).children.length, 2);
  await f.close();
});

Deno.test("notion: a page id with a slash is refused before any request", async () => {
  const f = fake(); useFake(f, { NOTION_API_KEY: KEY("notion") });
  await throws(() => notion.read({ id: "../x" }), /bad page id/);
  eq(f.log.length, 0);
  await f.close();
});
