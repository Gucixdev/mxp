import { startFake } from "./fake.ts";
import { useFake } from "./direct.ts";
import { eq, ok, throws, KEY } from "./t.ts";
import * as notes from "../notes.ts";

async function vault() {
  const d = await Deno.makeTempDir({ prefix: "omni-vault-" });
  await Deno.mkdir(`${d}/sub`);
  await Deno.mkdir(`${d}/.obsidian`);
  await Deno.writeTextFile(`${d}/a.md`, "# A\nthe quick brown fox\n");
  await Deno.writeTextFile(`${d}/sub/b.md`, "other text\n");
  await Deno.writeTextFile(`${d}/.obsidian/x.md`, "fox in settings\n");
  return d;
}

Deno.test("obsidian: search finds notes and skips .obsidian, read returns the text", async () => {
  const v = await vault();
  const hits = await notes.obsidian.search({ vault: v, query: "FOX" });
  eq(hits.map((h) => h.path), ["a.md"]);
  ok(hits[0].snippet.includes("quick brown fox"));
  eq(await notes.obsidian.read({ vault: v, path: "sub/b" }), "other text\n");
});

Deno.test("obsidian: write without confirm changes nothing, with confirm it writes and appends", async () => {
  const v = await vault();
  const p = await notes.obsidian.write({ vault: v, path: "new/c", text: "hello" });
  eq(p.dry_run, true);
  await throws(() => Deno.stat(`${v}/new/c.md`), /No such file|not found/i);
  await notes.obsidian.write({ vault: v, path: "new/c", text: "hello", confirm: true });
  eq(await Deno.readTextFile(`${v}/new/c.md`), "hello\n");
  await notes.obsidian.write({ vault: v, path: "new/c", text: "more", append: true, confirm: true });
  eq(await Deno.readTextFile(`${v}/new/c.md`), "hello\n\nmore\n");
});

Deno.test("obsidian: no path leaves the vault (.., absolute, symlink)", async () => {
  const v = await vault();
  const outside = await Deno.makeTempDir({ prefix: "omni-outside-" });
  await Deno.writeTextFile(`${outside}/secret.md`, "secret");
  await Deno.symlink(outside, `${v}/link`);
  await throws(() => notes.obsidian.read({ vault: v, path: "../x" }), /leaves the vault/);
  await throws(() => notes.obsidian.read({ vault: v, path: "/etc/passwd" }), /leaves the vault/);
  await throws(() => notes.obsidian.read({ vault: v, path: "link/secret" }), /leaves the vault/);
  await throws(() => notes.obsidian.write({ vault: v, path: "link/evil", text: "x", confirm: true }), /leaves the vault/);
  await throws(() => Deno.stat(`${outside}/evil.md`), /No such file|not found/i);
});

const notionFake = () => startFake({
  notion: (h) => {
    if (h.path === "/search") return { json: { results: [{ id: "p1", object: "page", properties: { Name: { type: "title", title: [{ plain_text: "Plan" }] } } }] } };
    if (h.path === "/blocks/p1/children") return { json: { results: [{ type: "paragraph", paragraph: { rich_text: [{ plain_text: "line one" }] } }, { type: "heading_1", heading_1: { rich_text: [{ plain_text: "H" }] } }] } };
    if (h.path === "/pages") return { json: { id: "np1", url: "https://notion.test/np1" } };
    return { status: 404, text: "?" };
  },
});

Deno.test("notion: search (a POST that only reads) and read need no confirm", async () => {
  const f = notionFake(); useFake(f, { NOTION_API_KEY: KEY("notion") });
  eq(await notes.notion.search({ query: "plan" }), [{ id: "p1", type: "page", title: "Plan" }]);
  eq(await notes.notion.read({ id: "p1" }), "line one\nH");
  const hit = f.sent("notion", "POST")[0];
  eq(hit.headers.get("notion-version"), "2022-06-28");
  eq(hit.headers.get("authorization"), "Bearer " + KEY("notion"));
  await f.close();
});

Deno.test("notion: create is a dry-run plan until confirm=true", async () => {
  const f = notionFake(); useFake(f, { NOTION_API_KEY: KEY("notion") });
  const p = await notes.notion.create({ parent: "p1", title: "T", text: "a\n\nb" });
  eq(p.dry_run, true);
  eq(f.sent("notion", "POST").filter((h) => h.path === "/pages").length, 0);
  const r = await notes.notion.create({ parent: "p1", title: "T", text: "a\n\nb", confirm: true });
  eq((r as any).id, "np1");
  eq(JSON.parse(f.sent("notion", "POST").find((h) => h.path === "/pages")!.body).children.length, 2);
  await f.close();
});
