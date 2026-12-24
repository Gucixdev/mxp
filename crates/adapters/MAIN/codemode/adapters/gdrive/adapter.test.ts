import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, ok, throws, KEY } from "../test/t.ts";
import * as gdrive from "./adapter.ts";

const TOK = ["fa", "ke", "-gdrive-", "1"].join("");
const keys = { GOOGLE_CLIENT_ID: "cid", GOOGLE_CLIENT_SECRET: KEY("gsecret"), GOOGLE_REFRESH_TOKEN: KEY("grefresh") };
const META: Record<string, any> = {
  doc1: { id: "doc1", name: "Plan", mimeType: "application/vnd.google-apps.document" },
  sheet1: { id: "sheet1", name: "Budget", mimeType: "application/vnd.google-apps.spreadsheet" },
  fold1: { id: "fold1", name: "Stuff", mimeType: "application/vnd.google-apps.folder" },
  txt1: { id: "txt1", name: "notes.txt", mimeType: "text/plain", size: "12" },
  pdf1: { id: "pdf1", name: "scan.pdf", mimeType: "application/pdf", size: "500" },
  big1: { id: "big1", name: "dump.csv", mimeType: "text/csv", size: String(5 * 1024 * 1024) },
  long1: { id: "long1", name: "long.txt", mimeType: "text/plain", size: "20000" },
};
const fake = () => startFake({
  gdrive: (h) => {
    if (h.path === "/token") return { json: { access_token: TOK, expires_in: 3600 } };
    if (h.path === "/files") {
      if (h.query.get("q")!.includes("rate")) return { status: 429, headers: { "retry-after": "45" }, json: { error: { message: "User Rate Limit Exceeded" } } };
      return { json: { files: [{ id: "doc1", name: "Plan", mimeType: "application/vnd.google-apps.document", modifiedTime: "2026-12-20T10:11:12.000Z" }, { id: "txt1", name: "notes.txt", mimeType: "text/plain", modifiedTime: "2026-12-19T08:00:00.000Z", size: "12" }], nextPageToken: "n" } };
    }
    const m = /^\/files\/([^/]+)(\/export)?$/.exec(h.path);
    if (!m) return { status: 404, text: "?" };
    if (m[1] === "nope") return { status: 404, json: { error: { message: "File not found: nope." } } };
    const meta = META[m[1]];
    if (m[2]) return h.query.get("mimeType") === "text/csv" ? { text: "a,b\n1,2\n" } : { text: "Plan text" };
    if (h.query.get("alt") === "media") return { text: m[1] === "long1" ? "word ".repeat(4000) : "hello text" };
    return meta ? { json: { ...meta, modifiedTime: "2026-12-20T10:11:12.000Z", createdTime: "2026-12-01T00:00:00.000Z", owners: [{ displayName: "Ann" }], webViewLink: "https://drive.google.com/x" } } : { status: 404, json: { error: { message: "File not found" } } };
  },
});

Deno.test("gdrive: search and recent answer as short lines; the query is escaped and sent as a Drive query", async () => {
  const f = fake(); useFake(f, keys);
  const s = (await gdrive.search("it's a \\ plan")).split("\n");
  eq(s, ["id\tmodified\ttype\tsize\tname", "doc1\t2026-12-20T10:11\tg:document\t\tPlan", "txt1\t2026-12-19T08:00\ttext/plain\t12\tnotes.txt", "[more exist: raise limit or narrow the query]"]);
  eq(f.sent("gdrive").find((h) => h.path === "/files")!.query.get("q"), "fullText contains 'it\\'s a \\\\ plan' and trashed = false");
  await gdrive.recent({ limit: 3 });
  const r = f.sent("gdrive").filter((h) => h.path === "/files")[1].query;
  eq([r.get("orderBy"), r.get("pageSize"), r.get("q")], ["modifiedTime desc", "3", "trashed = false"]);
  ok(f.sent("gdrive", "GET").filter((h) => h.path !== "/token").every((h) => h.headers.get("authorization") === "Bearer " + TOK));
  eq(f.sent("gdrive").filter((h) => h.method !== "GET" && h.path !== "/token").length, 0, "reads only");
  await f.close();
});

Deno.test("gdrive: get and read: Docs as text, Sheets as CSV, text files as they are; binary, folders and big files are refused", async () => {
  const f = fake(); useFake(f, keys);
  ok((await gdrive.get("doc1")).startsWith("Plan\nid: doc1\ntype: application/vnd.google-apps.document\nmodified: 2026"));
  eq(await gdrive.read("doc1"), "Plan text");
  eq(await gdrive.read("sheet1"), "a,b\n1,2\n");
  eq(f.sent("gdrive").find((h) => h.path === "/files/sheet1/export")!.query.get("mimeType"), "text/csv");
  eq(await gdrive.read("txt1"), "hello text");
  await throws(() => gdrive.read("pdf1"), /^gdrive: scan.pdf is application\/pdf: a binary file is not read$/);
  await throws(() => gdrive.read("fold1"), /Stuff is a g:folder: it has no text export/);
  await throws(() => gdrive.read("big1"), /files above 4194304 bytes are not read/);
  await f.close();
});

Deno.test("gdrive: errors say what happened; no token names the variables; a long file is cut with a footer", async () => {
  const f = fake(); useFake(f, keys);
  await throws(() => gdrive.get("nope"), /^gdrive: HTTP 404: not found: File not found: nope\.$/);
  const t = (await gdrive.read("long1", { max: 600 })).split("\n");
  ok(/^\[cut: \d+ of 20000 bytes shown; pass \{max: 20000\} \(at most 100000\) or narrow the query\]$/.test(t.at(-1)!), t.at(-1));
  await f.close();
  const g = fake(); useFake(g, {});
  await throws(() => gdrive.recent(), /^gdrive: no token\. Set GOOGLE_ACCESS_TOKEN/);
  await g.close();
});

Deno.test("gdrive: a query that looks like a secret or an e-mail address is refused; 429 says how long to wait", async () => {
  const f = fake(); useFake(f, { GOOGLE_ACCESS_TOKEN: TOK });
  const secret = ["sk", "-", "abcdefghij0123456789ABCD"].join("");
  await throws(() => gdrive.search("find " + secret), /a secret/);
  await throws(() => gdrive.search("a@b.test"), /an e-mail address/);
  eq(f.log.length, 0);
  await throws(() => gdrive.search("rate"), /^gdrive: rate limited \(HTTP 429\): wait 45 s, then try again$/);
  await f.close();
});
