import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, ok, throws, KEY } from "../test/t.ts";
import { dryRunAll } from "../test/conform.ts";
import * as gsheets from "./adapter.ts";

const TOK = ["fa", "ke", "-gsheets-", "1"].join("");
const keys = { GOOGLE_CLIENT_ID: "cid", GOOGLE_CLIENT_SECRET: KEY("gsecret"), GOOGLE_REFRESH_TOKEN: KEY("grefresh") };
const S = "1AbCdEfGhIjKlMn";

const fake = () => startFake({
  gsheets: (h) => {
    if (h.path === "/token") return { json: { access_token: TOK, expires_in: 3600 } };
    const p = decodeURIComponent(h.path);
    if (p === `/spreadsheets/${S}`) return { json: { properties: { title: "Budget" }, sheets: [{ properties: { title: "Sheet1", gridProperties: { rowCount: 1000, columnCount: 26 } } }, { properties: { title: "Notes", gridProperties: { rowCount: 10, columnCount: 4 } } }] } };
    if (p === `/spreadsheets/${S}/values/Sheet1!A1:B2` && h.method === "GET") return { json: { range: "Sheet1!A1:B2", majorDimension: "ROWS", values: [["name", "cost"], ["tea\tbag", 3]] } };
    if (p === `/spreadsheets/${S}/values/Empty!A1:B2`) return { json: { range: "Empty!A1:B2" } };
    if (p === `/spreadsheets/${S}/values/Big!A1:Z400`) return { json: { range: "Big!A1:Z400", values: Array.from({ length: 300 }, (_, i) => [`row ${i}`, "z".repeat(60)]) } };
    if (p === `/spreadsheets/${S}/values/Sheet1!A1:B2:append`) return { json: { updates: { updatedRange: "Sheet1!A3:B3", updatedCells: 2 } } };
    if (p === `/spreadsheets/${S}/values/Sheet1!A1:B2` && h.method === "PUT") return { json: { updatedRange: "Sheet1!A1:B2", updatedCells: 4 } };
    if (p.includes("Rate!")) return { status: 429, headers: { "retry-after": "60" }, json: { error: { message: "Quota exceeded for quota metric 'Read requests'" } } };
    if (p.includes("Locked!")) return { status: 403, json: { error: { message: "The caller does not have permission" } } };
    return { status: 404, json: { error: { message: "Requested entity was not found." } } };
  },
});

Deno.test("gsheets: info and read answer as tab separated lines with the refreshed token", async () => {
  const f = fake(); useFake(f, keys);
  eq(await gsheets.info(S), "Budget\ntab\trows\tcolumns\nSheet1\t1000\t26\nNotes\t10\t4");
  eq(await gsheets.read(S, "Sheet1!A1:B2"), "Sheet1!A1:B2\nname\tcost\ntea bag\t3");
  eq(await gsheets.read(S, "Empty!A1:B2"), "Empty!A1:B2\n(empty)");
  ok(f.sent("gsheets", "GET").filter((h) => h.path !== "/token").every((h) => h.headers.get("authorization") === "Bearer " + TOK));
  eq(f.sent("gsheets").filter((h) => h.method !== "GET" && h.path !== "/token").length, 0);
  await throws(() => gsheets.read("x", "A1"), /id is the spreadsheet id/);
  await f.close();
});

Deno.test("gsheets: errors say what happened, no token names the variables, a big range is cut with a footer, 429 gives the wait", async () => {
  const f = fake(); useFake(f, keys);
  await throws(() => gsheets.read(S, "Nope!A1"), /^gsheets: HTTP 404: not found: Requested entity was not found\.$/);
  await throws(() => gsheets.read(S, "Locked!A1"), /^gsheets: HTTP 403: access denied \(the token needs https:\/\/www.googleapis.com\/auth\/spreadsheets\): The caller does not have permission$/);
  await throws(() => gsheets.read(S, "Rate!A1"), /^gsheets: rate limited \(HTTP 429\): wait 60 s, then try again$/);
  const t = await gsheets.read(S, "Big!A1:Z400", { max: 700 });
  ok(/\n\[cut: \d+ of \d+ bytes shown; pass \{max: \d+\} \(at most 100000\) or narrow the query\]$/.test(t), t.slice(-150));
  await f.close();
  const g = fake(); useFake(g, {});
  await throws(() => gsheets.info(S), /^gsheets: no token\. Set GOOGLE_ACCESS_TOKEN/);
  await g.close();
});

Deno.test("gsheets: append and update are plans without confirm and show the call; with confirm one write each, values RAW", async () => {
  const f = fake(); useFake(f, keys);
  const rows = [["a", 1, true, null]];
  const p: any = await gsheets.append({ id: S, range: "Sheet1!A1:B2", rows });
  eq([p.dry_run, p.plan.call, p.plan.rows, p.plan.cells], [true, `POST /spreadsheets/${S}/values/Sheet1!A1%3AB2:append?valueInputOption=RAW&insertDataOption=INSERT_ROWS`, 1, 4]);
  await dryRunAll("gsheets", f, { append: () => gsheets.append({ id: S, range: "Sheet1!A1:B2", rows }), update: () => gsheets.update({ id: S, range: "Sheet1!A1:B2", rows }) });
  eq(await gsheets.append({ id: S, range: "Sheet1!A1:B2", rows: [["=IMPORTDATA(1)", 2]], confirm: true }), { range: "Sheet1!A3:B3", cells: 2 });
  eq(await gsheets.update({ id: S, range: "Sheet1!A1:B2", rows: [["x", "y"], ["z", 1]], confirm: true }), { range: "Sheet1!A1:B2", cells: 4 });
  const w = f.sent("gsheets").filter((h) => h.method !== "GET" && h.path !== "/token");
  eq(w.map((h) => h.method), ["POST", "PUT"]);
  eq(w.map((h) => h.query.get("valueInputOption")), ["RAW", "RAW"]);
  eq(w[0].query.get("insertDataOption"), "INSERT_ROWS");
  eq(JSON.parse(w[0].body).values, [["=IMPORTDATA(1)", 2]]);
  await throws(() => gsheets.append({ id: S, range: "A1", rows: [] }), /rows is a list of 1 to 200/);
  await throws(() => gsheets.append({ id: S, range: "A1", rows: [[{} as any]] }), /a cell is a string/);
  await throws(() => gsheets.append({ id: S, range: "A1", rows: Array.from({ length: 200 }, () => Array.from({ length: 26 }, () => 1)) }), /at most 5000 cells/);
  await f.close();
});

Deno.test("gsheets: cells that look like a secret, a local path or an e-mail address are refused before anything is sent", async () => {
  const f = fake(); useFake(f, keys);
  const secret = ["AK", "IA", "ABCDEFGHIJKLMNOP"].join("");
  await throws(() => gsheets.append({ id: S, range: "A1", rows: [["ok", "key " + secret]], confirm: true }), /a secret/);
  await throws(() => gsheets.update({ id: S, range: "A1", rows: [["/home/user/a.txt"]], confirm: true }), /a local path/);
  await throws(() => gsheets.update({ id: S, range: "A1", rows: [["a@b.test"]] }), /an e-mail address/);
  eq(f.log.length, 0);
  await f.close();
});
