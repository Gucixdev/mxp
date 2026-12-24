// Google Docs API v1. The OAuth refresh happens on the host (same variables as `gmail`); nothing here sees a token.
// `read` runs at once; `create` and `append` are dry-run plans until `confirm: true`.
import { type Done, type Plan, plan } from "../core.ts";
import { type Hints, cap, clean, fail, jcall, maxOf, oneLine, textOf } from "../svc.ts";

const WHO = "gdocs";
const H: Hints = {
  key: "Set GOOGLE_ACCESS_TOKEN, or GOOGLE_CLIENT_ID, GOOGLE_CLIENT_SECRET and GOOGLE_REFRESH_TOKEN (environment or ~/.secrets).",
  scope: "https://www.googleapis.com/auth/documents",
};
const ID = /^[A-Za-z0-9_-]{10,100}$/;
const id = (v: string) => { if (!ID.test(v ?? "")) throw fail(WHO, 0, "id is the document id from its URL (letters, digits, - and _)"); return v; };
const link = (d: string) => `https://docs.google.com/document/d/${d}/edit`;

/** The text of the paragraphs of a body, tables cell by cell, no styles. */
function plain(content: any[] | undefined): string {
  let s = "";
  for (const el of content ?? []) {
    if (el.paragraph) s += (el.paragraph.elements ?? []).map((e: any) => e.textRun?.content ?? "").join("");
    else if (el.table) for (const r of el.table.tableRows ?? []) s += (r.tableCells ?? []).map((c: any) => plain(c.content).replace(/\n+$/, "")).join("\t") + "\n";
  }
  return s;
}

/** Title and text of a document (the first tab), at most `max` bytes (default 8,000). */
export async function read(doc: string, o: { max?: number } = {}): Promise<string> {
  const max = maxOf(WHO, o.max);
  const j = await jcall(WHO, { path: `/documents/${id(doc)}`, query: { fields: "title,body.content(paragraph.elements.textRun.content,table)" } }, H);
  return cap(`${j.title ?? "(untitled)"}\n\n${plain(j.body?.content)}`, max);
}
/** A new empty document with this title; its id and link. A dry-run plan until `confirm: true`. */
export async function create(a: { title: string; confirm?: boolean }): Promise<Plan | Done<{ id: string; link: string }>> {
  const title = oneLine(WHO, "title", a.title, 200); clean(WHO, "title", title);
  if (!a.confirm) return plan("gdocs create", WHO, { call: "POST /documents", title });
  const j = await jcall(WHO, { method: "POST", path: "/documents", json: { title }, confirm: true }, H);
  return { id: String(j.documentId ?? ""), link: link(String(j.documentId ?? "")) };
}
/** Add text at the end of the document body (nothing is replaced or deleted). A dry-run plan until `confirm: true`. */
export async function append(a: { id: string; text: string; confirm?: boolean }): Promise<Plan | Done<{ id: string; chars: number }>> {
  const d = id(a.id), text = textOf(WHO, "text", a.text, 20000); clean(WHO, "text", text);
  if (!a.confirm) return plan("gdocs append", WHO, { call: `POST /documents/${d}:batchUpdate (insertText at the end)`, chars: text.length, text: text.slice(0, 200) });
  await jcall(WHO, { method: "POST", path: `/documents/${d}:batchUpdate`, json: { requests: [{ insertText: { text, endOfSegmentLocation: {} } }] }, confirm: true }, H);
  return { id: d, chars: text.length };
}
