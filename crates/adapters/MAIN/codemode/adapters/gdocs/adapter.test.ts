import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, ok, throws, KEY } from "../test/t.ts";
import { dryRunAll } from "../test/conform.ts";
import * as gdocs from "./adapter.ts";

const TOK = ["fa", "ke", "-gdocs-", "1"].join("");
const keys = { GOOGLE_CLIENT_ID: "cid", GOOGLE_CLIENT_SECRET: KEY("gsecret"), GOOGLE_REFRESH_TOKEN: KEY("grefresh") };
const D = "1AbCdEfGhIjKlMn";
const para = (t: string) => ({ paragraph: { elements: [{ textRun: { content: t } }] } });

const fake = () => startFake({
  gdocs: (h) => {
    if (h.path === "/token") return { json: { access_token: TOK, expires_in: 3600 } };
    if (h.path === "/documents" && h.method === "POST") return { json: { documentId: "newdoc12345", title: JSON.parse(h.body).title } };
    if (h.path === `/documents/${D}:batchUpdate`) return { json: { documentId: D, replies: [{}] } };
    if (h.path === `/documents/${D}`) return { json: { title: "Plan", body: { content: [{ sectionBreak: {} }, para("Hello\n"), { table: { tableRows: [{ tableCells: [{ content: [para("a\n")] }, { content: [para("b\n")] }] }] } }, para("Bye\n")] } } };
    if (h.path === "/documents/Long123456789") return { json: { title: "Long", body: { content: Array.from({ length: 300 }, (_, i) => para(`paragraph ${i} ${"y".repeat(40)}\n`)) } } };
    if (h.path === "/documents/Rate123456789") return { status: 429, headers: { "retry-after": "9" }, json: { error: { message: "quota" } } };
    if (h.path === "/documents/Gone123456789") return { status: 404, json: { error: { code: 404, message: "Requested entity was not found." } } };
    return { status: 404, text: "?" };
  },
});

Deno.test("gdocs: read gives the title and the plain text, tables cell by cell", async () => {
  const f = fake(); useFake(f, keys);
  eq(await gdocs.read(D), "Plan\n\nHello\na\tb\nBye\n");
  ok(f.sent("gdocs", "GET").filter((h) => h.path !== "/token").every((h) => h.headers.get("authorization") === "Bearer " + TOK));
  eq(f.sent("gdocs").filter((h) => h.method !== "GET" && h.path !== "/token").length, 0);
  await throws(() => gdocs.read("../x"), /id is the document id/);
  await f.close();
});

Deno.test("gdocs: errors say what happened, no token names the variables, a long document is cut with a footer, 429 gives the wait", async () => {
  const f = fake(); useFake(f, keys);
  await throws(() => gdocs.read("Gone123456789"), /^gdocs: HTTP 404: not found: Requested entity was not found\.$/);
  await throws(() => gdocs.read("Rate123456789"), /^gdocs: rate limited \(HTTP 429\): wait 9 s, then try again$/);
  const t = await gdocs.read("Long123456789", { max: 800 });
  ok(/\n\[cut: \d+ of \d+ bytes shown; pass \{max: \d+\} \(at most 100000\) or narrow the query\]$/.test(t), t.slice(-150));
  await f.close();
  const g = fake(); useFake(g, {});
  await throws(() => gdocs.read(D), /^gdocs: no token\. Set GOOGLE_ACCESS_TOKEN/);
  await g.close();
});

Deno.test("gdocs: create and append are plans without confirm and show the call; with confirm one POST each", async () => {
  const f = fake(); useFake(f, keys);
  const p: any = await gdocs.append({ id: D, text: "more" });
  eq([p.dry_run, p.plan.call, p.plan.chars], [true, `POST /documents/${D}:batchUpdate (insertText at the end)`, 4]);
  await dryRunAll("gdocs", f, { create: () => gdocs.create({ title: "T" }), append: () => gdocs.append({ id: D, text: "more" }) });
  eq(await gdocs.create({ title: "Notes", confirm: true }), { id: "newdoc12345", link: "https://docs.google.com/document/d/newdoc12345/edit" });
  eq(await gdocs.append({ id: D, text: "more", confirm: true }), { id: D, chars: 4 });
  const posts = f.sent("gdocs", "POST").filter((h) => h.path !== "/token");
  eq(posts.length, 2);
  eq(JSON.parse(posts[1].body), { requests: [{ insertText: { text: "more", endOfSegmentLocation: {} } }] });
  await f.close();
});

Deno.test("gdocs: text that looks like a secret, a local path or an e-mail address is refused before anything is sent", async () => {
  const f = fake(); useFake(f, keys);
  const secret = ["xo", "xb-", "1234567890-abcdefghij"].join("");
  await throws(() => gdocs.append({ id: D, text: "token " + secret, confirm: true }), /a secret/);
  await throws(() => gdocs.append({ id: D, text: "see /home/user/a.txt", confirm: true }), /a local path/);
  await throws(() => gdocs.create({ title: "to a@b.test", confirm: true }), /an e-mail address/);
  eq(f.log.length, 0);
  await f.close();
});
