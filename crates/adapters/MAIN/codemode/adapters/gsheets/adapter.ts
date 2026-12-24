// Google Sheets API v4. The OAuth refresh happens on the host (same variables as `gmail`); nothing here sees a token.
// `info` and `read` run at once; `append` and `update` are dry-run plans until `confirm: true`. Values are written RAW
// (stored as typed, a text that starts with = is not evaluated as a formula).
import { type Done, type Plan, plan } from "../core.ts";
import { type Hints, cap, clean, fail, jcall, line, maxOf, oneLine, table } from "../svc.ts";

const WHO = "gsheets";
const H: Hints = {
  key: "Set GOOGLE_ACCESS_TOKEN, or GOOGLE_CLIENT_ID, GOOGLE_CLIENT_SECRET and GOOGLE_REFRESH_TOKEN (environment or ~/.secrets).",
  scope: "https://www.googleapis.com/auth/spreadsheets",
};
export type Cell = string | number | boolean | null;
const ID = /^[A-Za-z0-9_-]{10,100}$/;
const id = (v: string) => { if (!ID.test(v ?? "")) throw fail(WHO, 0, "id is the spreadsheet id from its URL (letters, digits, - and _)"); return v; };
const range = (r: string) => encodeURIComponent(oneLine(WHO, "range", r, 200));
const MAX_ROWS = 200, MAX_CELLS = 5000;

function rowsOf(rows: Cell[][]): Cell[][] {
  if (!Array.isArray(rows) || !rows.length || rows.length > MAX_ROWS || rows.some((r) => !Array.isArray(r) || !r.length)) throw fail(WHO, 0, `rows is a list of 1 to ${MAX_ROWS} non-empty lists of cells`);
  let n = 0;
  for (const r of rows) for (const c of r) {
    if (!(c === null || ["string", "number", "boolean"].includes(typeof c)) || (typeof c === "string" && c.length > 2000)) throw fail(WHO, 0, "a cell is a string of at most 2000 characters, a number, a boolean or null");
    n++;
  }
  if (n > MAX_CELLS) throw fail(WHO, 0, `at most ${MAX_CELLS} cells in one call`);
  clean(WHO, "cells", rows.flat().filter((c) => typeof c === "string").join("\n"));
  return rows;
}

/** Title and tabs of a spreadsheet: `tab rows columns`. */
export async function info(sheet: string, o: { max?: number } = {}): Promise<string> {
  const j = await jcall(WHO, { path: `/spreadsheets/${id(sheet)}`, query: { fields: "properties.title,sheets.properties(title,gridProperties)" } }, H);
  return table(`${j.properties?.title ?? "(untitled)"}\ntab\trows\tcolumns`, (j.sheets ?? []).map((s: any) => line(s.properties?.title, s.properties?.gridProperties?.rowCount, s.properties?.gridProperties?.columnCount)), maxOf(WHO, o.max));
}
/** The cells of a range in A1 notation (`Sheet1!A1:D20` or just `Sheet1`), one row per line, tab separated, at most `max` bytes. */
export async function read(sheet: string, rng: string, o: { max?: number } = {}): Promise<string> {
  const max = maxOf(WHO, o.max);
  const j = await jcall(WHO, { path: `/spreadsheets/${id(sheet)}/values/${range(rng)}`, query: { majorDimension: "ROWS" } }, H);
  const v: unknown[][] = j.values ?? [];
  return v.length ? cap(`${j.range ?? rng}\n${v.map((r) => line(...r)).join("\n")}`, max) : `${j.range ?? rng}\n(empty)`;
}
function put(name: "append" | "update", a: { id: string; range: string; rows: Cell[][]; confirm?: boolean }): Promise<Plan | Done<{ range: string; cells: number }>> {
  const s = id(a.id), r = range(a.range), rows = rowsOf(a.rows), cells = rows.reduce((n, x) => n + x.length, 0);
  const call = name === "append" ? `POST /spreadsheets/${s}/values/${r}:append?valueInputOption=RAW&insertDataOption=INSERT_ROWS` : `PUT /spreadsheets/${s}/values/${r}?valueInputOption=RAW`;
  if (!a.confirm) return Promise.resolve(plan(`gsheets ${name}`, WHO, { call, rows: rows.length, cells, first: rows[0].slice(0, 6) }));
  return (async () => {
    const j = name === "append"
      ? await jcall(WHO, { method: "POST", path: `/spreadsheets/${s}/values/${r}:append`, query: { valueInputOption: "RAW", insertDataOption: "INSERT_ROWS" }, json: { majorDimension: "ROWS", values: rows }, confirm: true }, H)
      : await jcall(WHO, { method: "PUT", path: `/spreadsheets/${s}/values/${r}`, query: { valueInputOption: "RAW" }, json: { range: a.range, majorDimension: "ROWS", values: rows }, confirm: true }, H);
    const u = name === "append" ? j.updates ?? {} : j;
    return { range: String(u.updatedRange ?? ""), cells: Number(u.updatedCells ?? 0) };
  })();
}
/** Add rows after the last row of the table found in `range`. A dry-run plan until `confirm: true`. */
export const append = (a: { id: string; range: string; rows: Cell[][]; confirm?: boolean }) => put("append", a);
/** Overwrite the cells of `range` with `rows`. A dry-run plan until `confirm: true`. */
export const update = (a: { id: string; range: string; rows: Cell[][]; confirm?: boolean }) => put("update", a);
