// Google Drive API v3, read only: search, recent, get, read as text. The OAuth refresh happens on the host (same variables
// as `gmail`); nothing here sees a token. Nothing is created, changed, shared or trashed.
import { type Hints, cap, clean, fail, jcall, call, limitOf, line, maxOf, oneLine, table } from "../svc.ts";

const WHO = "gdrive";
const H: Hints = {
  key: "Set GOOGLE_ACCESS_TOKEN, or GOOGLE_CLIENT_ID, GOOGLE_CLIENT_SECRET and GOOGLE_REFRESH_TOKEN (environment or ~/.secrets).",
  scope: "https://www.googleapis.com/auth/drive.readonly",
};
export type Opt = { limit?: number; max?: number };

const FIELDS = "nextPageToken,files(id,name,mimeType,modifiedTime,size)";
const ref = (id: string) => encodeURIComponent(oneLine(WHO, "id", id, 200));
const short = (m: string) => m.replace("application/vnd.google-apps.", "g:");
const row = (f: any) => line(f.id, f.modifiedTime?.slice(0, 16), short(f.mimeType ?? ""), f.size, f.name);
const HEAD = "id\tmodified\ttype\tsize\tname";
/** Reading is refused above this many bytes of a binary-free download (the host reads at most 4 MiB). */
const BIG = 4 * 1024 * 1024;

async function list(q: string, o: Opt, orderBy?: string): Promise<string> {
  const j = await jcall(WHO, { path: "/files", query: { q, pageSize: limitOf(WHO, o.limit, 20, 100), fields: FIELDS, ...(orderBy ? { orderBy } : {}) } }, H);
  return table(HEAD, (j.files ?? []).map(row), maxOf(WHO, o.max), !!j.nextPageToken);
}

/** Files whose name or text contains `query` (not in the trash): `id modified type size name`. The words leave the machine to Google only. */
export function search(query: string, o: Opt = {}): Promise<string> {
  const q = oneLine(WHO, "query", query, 200); clean(WHO, "query", q);
  return list(`fullText contains '${q.replaceAll("\\", "\\\\").replaceAll("'", "\\'")}' and trashed = false`, o);
}
/** The files changed last, newest first. */
export function recent(o: Opt = {}): Promise<string> { return list("trashed = false", o, "modifiedTime desc"); }
/** Name, type, size, dates, owner and link of one file. */
export async function get(id: string, o: { max?: number } = {}): Promise<string> {
  const f = await jcall(WHO, { path: `/files/${ref(id)}`, query: { fields: "id,name,mimeType,modifiedTime,createdTime,size,owners(displayName),webViewLink,trashed" } }, H);
  return cap([f.name, `id: ${f.id}`, `type: ${f.mimeType}`, f.size ? `size: ${f.size}` : "", `modified: ${f.modifiedTime}`, `created: ${f.createdTime}`,
    f.owners?.length ? `owner: ${f.owners.map((x: any) => x.displayName).join(", ")}` : "", f.trashed ? "in the trash" : "", f.webViewLink ? `link: ${f.webViewLink}` : ""].filter(Boolean).join("\n"), maxOf(WHO, o.max));
}
/**
 * The text of a file: a Google Doc or Slides file as plain text, a Google Sheet as CSV (its first sheet), a text, JSON, XML or CSV
 * file as it is. Other types are refused (binary) and say so. At most `max` bytes (default 8,000).
 */
export async function read(id: string, o: { max?: number } = {}): Promise<string> {
  const max = maxOf(WHO, o.max), i = ref(id);
  const m = await jcall(WHO, { path: `/files/${i}`, query: { fields: "id,name,mimeType,size" } }, H);
  const mt = String(m.mimeType ?? "");
  let x;
  if (mt.startsWith("application/vnd.google-apps.")) {
    const kind = mt === "application/vnd.google-apps.spreadsheet" ? "text/csv" : /document|presentation/.test(mt) ? "text/plain" : "";
    if (!kind) throw fail(WHO, 0, `${m.name} is a ${short(mt)}: it has no text export (folders: use search or recent)`);
    x = await call(WHO, { path: `/files/${i}/export`, query: { mimeType: kind } }, H);
  } else {
    if (!/^text\/|json$|xml$|csv$/.test(mt)) throw fail(WHO, 0, `${m.name} is ${mt}: a binary file is not read`);
    if (Number(m.size) > BIG) throw fail(WHO, 0, `${m.name} is ${m.size} bytes: files above ${BIG} bytes are not read`);
    x = await call(WHO, { path: `/files/${i}`, query: { alt: "media" } }, H);
  }
  return cap(x.text, max);
}
