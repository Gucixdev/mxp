import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, ok, throws, KEY } from "../test/t.ts";
import { dryRunAll } from "../test/conform.ts";
import * as onedrive from "./adapter.ts";

const TOK = ["fa", "ke", "-onedrive-", "1"].join("");
const keys = { MS_CLIENT_ID: "cid", MS_REFRESH_TOKEN: KEY("msrefresh") };
const item = (i: number) => ({ id: "ID" + i, name: `file ${i} ` + "n".repeat(60), size: 100 + i, lastModifiedDateTime: "2026-12-20T10:11:12Z", file: { mimeType: "text/plain" } });

const fake = (tokenStatus = 200) => startFake({
  onedrive: (h) => {
    if (h.path === "/token") return tokenStatus === 200 ? { json: { access_token: TOK, expires_in: 3600 } } : { status: tokenStatus, json: { error: "invalid_grant" } };
    const p = decodeURIComponent(h.path);
    if (p === "/root/children") return { json: { value: [{ id: "F1", name: "Work", lastModifiedDateTime: "2026-12-01T00:00:00Z", folder: { childCount: 3 } }, { ...item(1), name: "a.txt" }], "@odata.nextLink": "https://graph.microsoft.com/next" } };
    if (p === "/root:/Docs/My Notes:/children") return { json: { value: [{ ...item(2), name: "n.md", file: { mimeType: "text/markdown" } }] } };
    if (p === "/root:/Big:/children") return { json: { value: Array.from({ length: 200 }, (_, i) => item(i)) } };
    if (p === "/root:/Slow:/children") return { status: 429, headers: { "retry-after": "120" }, json: { error: { code: "activityLimitReached", message: "The request has been throttled" } } };
    if (p.startsWith("/root/search(q='")) return { json: { value: [{ ...item(3), name: "it's.txt" }] } };
    if (p === "/items/ID1") return { json: { ...item(1), name: "a.txt", createdDateTime: "2026-12-01T00:00:00Z", webUrl: "https://onedrive.live.com/a", lastModifiedBy: { user: { displayName: "Ann" } } } };
    if (p === "/items/gone") return { status: 404, json: { error: { code: "itemNotFound", message: "The resource could not be found." } } };
    if (p === "/items/denied") return { status: 403, json: { error: { code: "accessDenied", message: "Access denied" } } };
    if (h.method === "PUT" && p.startsWith("/root:/")) {
      if (p.includes("exists") && h.query.get("@microsoft.graph.conflictBehavior") === "fail") return { status: 409, json: { error: { code: "nameAlreadyExists", message: "The specified item name already exists." } } };
      return { status: 201, json: { id: "NEW1", name: p.split("/").pop()!.replace(":", ""), size: h.body.length, webUrl: "https://onedrive.live.com/new" } };
    }
    return { status: 404, text: "?" };
  },
});

Deno.test("onedrive: list, search and get read with the refreshed token and answer as short lines", async () => {
  const f = fake(); useFake(f, keys);
  eq((await onedrive.list()).split("\n"), ["id\tmodified\ttype\tsize\tname", "F1\t2026-12-01T00:00\tfolder (3)\t\tWork", "ID1\t2026-12-20T10:11\ttext/plain\t101\ta.txt", "[more exist: raise limit or narrow the query]"]);
  ok((await onedrive.list({ path: "/Docs/My Notes/", limit: 5 })).includes("ID2\t2026-12-20T10:11\ttext/markdown\t102\tn.md"));
  eq(f.sent("onedrive").find((h) => h.path.includes("children") && h.path !== "/root/children")!.query.get("$top"), "5");
  ok((await onedrive.search("it's")).includes("ID3\t"));
  ok(f.sent("onedrive").some((h) => decodeURIComponent(h.path) === "/root/search(q='it''s')"));
  const g = await onedrive.get("ID1");
  ok(g.startsWith("a.txt\nid: ID1\ntype: text/plain\nsize: 101\n") && g.includes("modified by: Ann") && g.includes("link: https://onedrive.live.com/a"), g);
  ok(f.sent("onedrive", "GET").filter((h) => h.path !== "/token").every((h) => h.headers.get("authorization") === "Bearer " + TOK));
  eq(f.sent("onedrive", "POST").length, 1, "only the token request is a POST");
  await throws(() => onedrive.list({ path: "a/../b" }), /path is folders and a file name/);
  await throws(() => onedrive.list({ path: "a?b" }), /path is folders and a file name/);
  await f.close();
});

Deno.test("onedrive: errors say what happened (404, 403, bad refresh), no token names the variables", async () => {
  const f = fake(); useFake(f, keys);
  await throws(() => onedrive.get("gone"), /^onedrive: HTTP 404: not found: The resource could not be found\.$/);
  await throws(() => onedrive.get("denied"), /^onedrive: HTTP 403: access denied \(the token needs Files.ReadWrite\): Access denied$/);
  await f.close();
  const f2 = fake(401); useFake(f2, keys);
  await throws(() => onedrive.list(), /^onedrive: the token endpoint refused the refresh \(HTTP 401\)\. Set MS_ACCESS_TOKEN/);
  await f2.close();
  const f3 = fake(); useFake(f3, {});
  await throws(() => onedrive.list(), /^onedrive: no token\. Set MS_ACCESS_TOKEN, or MS_CLIENT_ID/);
  await f3.close();
});

Deno.test("onedrive: a long answer is cut with a [cut: ...] footer; 429 gives the wait", async () => {
  const f = fake(); useFake(f, { MS_ACCESS_TOKEN: TOK });
  const t = (await onedrive.list({ path: "Big", limit: 200, max: 1000 })).split("\n");
  ok(/^\[cut: \d+ of \d+ bytes shown; pass \{max: \d+\} \(at most 100000\) or narrow the query\]$/.test(t.at(-1)!), t.at(-1));
  await throws(() => onedrive.list({ path: "Slow" }), /^onedrive: rate limited \(HTTP 429\): wait 120 s, then try again$/);
  await f.close();
});

Deno.test("onedrive: text, path or query that looks like a secret, a local path or an e-mail address is refused", async () => {
  const f = fake(); useFake(f, { MS_ACCESS_TOKEN: TOK });
  const secret = ["sk", "-", "abcdefghij0123456789ABCD"].join("");
  await throws(() => onedrive.upload({ path: "a.txt", text: "key " + secret, confirm: true }), /a secret/);
  await throws(() => onedrive.upload({ path: "a.txt", text: "see /home/user/a.txt", confirm: true }), /a local path/);
  await throws(() => onedrive.upload({ path: "mail a@b.test.txt", text: "x", confirm: true }), /an e-mail address/);
  await throws(() => onedrive.search("a@b.test"), /an e-mail address/);
  eq(f.log.length, 0);
  await f.close();
});

Deno.test("onedrive: upload is a plan without confirm (it shows the call); with confirm one PUT that does not overwrite unless asked", async () => {
  const f = fake(); useFake(f, { MS_ACCESS_TOKEN: TOK });
  const p: any = await onedrive.upload({ path: "Docs/My Notes/n.txt", text: "héllo" });
  eq([p.dry_run, p.plan.call, p.plan.bytes, p.plan.replaces_existing], [true, "PUT /root:/Docs/My%20Notes/n.txt:/content?@microsoft.graph.conflictBehavior=fail", 6, false]);
  await dryRunAll("onedrive", f, { upload: () => onedrive.upload({ path: "n.txt", text: "x" }) });
  const r = await onedrive.upload({ path: "Docs/My Notes/n.txt", text: "héllo", confirm: true });
  eq([(r as any).id, (r as any).link], ["NEW1", "https://onedrive.live.com/new"]);
  const put = f.sent("onedrive", "PUT");
  eq(put.length, 1);
  eq([put[0].body, put[0].query.get("@microsoft.graph.conflictBehavior"), put[0].headers.get("content-type")], ["héllo", "fail", "text/plain; charset=utf-8"]);
  await throws(() => onedrive.upload({ path: "exists.txt", text: "x", confirm: true }), /^onedrive: exists\.txt already exists: pass replace: true to overwrite it$/);
  await onedrive.upload({ path: "exists.txt", text: "x", replace: true, confirm: true });
  eq(f.sent("onedrive", "PUT").at(-1)!.query.get("@microsoft.graph.conflictBehavior"), "replace");
  await f.close();
});
