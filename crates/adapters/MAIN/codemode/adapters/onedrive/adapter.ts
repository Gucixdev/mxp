// OneDrive (Microsoft Graph, the drive of the signed-in account). The OAuth refresh happens on the host (same variables as
// `outlook`); nothing here sees a token. `list`, `search` and `get` run at once; `upload` is a dry-run plan until `confirm: true`.
// File CONTENT is not read: Graph answers /content with a redirect to another host, which this adapter may not reach.
import { type Done, type Plan, OmniError, brief, plan } from "../core.ts";
import { type Hints, cap, clean, fail, jcall, limitOf, line, maxOf, oneLine, table, textOf } from "../svc.ts";

const WHO = "onedrive";
const H: Hints = {
  key: "Set MS_ACCESS_TOKEN, or MS_CLIENT_ID, MS_CLIENT_SECRET and MS_REFRESH_TOKEN (environment or ~/.secrets).",
  scope: "Files.ReadWrite",
};
export type Opt = { limit?: number; max?: number };

const SEL = "id,name,size,lastModifiedDateTime,folder,file";
const HEAD = "id\tmodified\ttype\tsize\tname";
const row = (f: any) => line(f.id, f.lastModifiedDateTime?.slice(0, 16), f.folder ? `folder (${f.folder.childCount ?? "?"})` : f.file?.mimeType, f.size, f.name);
const BAD = /["*:<>?\\|\x00-\x1f]/;

/** "a/b/c.txt" (no leading slash needed) to the encoded form of a Graph path; refuses names OneDrive does not allow. */
function pathOf(p: string): string {
  const segs = String(p ?? "").split("/").filter((s) => s !== "");
  if (!segs.length || String(p).length > 400 || segs.some((s) => s.length > 255 || s === "." || s === ".." || BAD.test(s))) {
    throw fail(WHO, 0, 'path is folders and a file name joined by /, without " * : < > ? \\ | and without . or .. parts (at most 400 characters)');
  }
  return segs.map(encodeURIComponent).join("/");
}

/** The items of a folder (default: the top folder; `path` is like `Documents/Work`): `id modified type size name`. */
export async function list(o: Opt & { path?: string } = {}): Promise<string> {
  const where = o.path === undefined || o.path.replaceAll("/", "") === "" ? "/root/children" : `/root:/${pathOf(o.path)}:/children`;
  const j = await jcall(WHO, { path: where, query: { $top: limitOf(WHO, o.limit, 20, 200), $select: SEL } }, H);
  return table(HEAD, (j.value ?? []).map(row), maxOf(WHO, o.max), !!j["@odata.nextLink"]);
}
/** Items whose name or text matches `query`, anywhere in the drive: same columns as `list`. */
export async function search(query: string, o: Opt = {}): Promise<string> {
  const q = oneLine(WHO, "query", query, 200); clean(WHO, "query", q);
  const j = await jcall(WHO, { path: `/root/search(q='${encodeURIComponent(q.replaceAll("'", "''"))}')`, query: { $top: limitOf(WHO, o.limit, 20, 200), $select: SEL } }, H);
  return table(HEAD, (j.value ?? []).map(row), maxOf(WHO, o.max), !!j["@odata.nextLink"]);
}
/** Name, type, size, dates and link of one item. */
export async function get(id: string, o: { max?: number } = {}): Promise<string> {
  const f = await jcall(WHO, { path: `/items/${encodeURIComponent(oneLine(WHO, "id", id, 300))}`, query: { $select: "id,name,size,lastModifiedDateTime,createdDateTime,webUrl,folder,file,lastModifiedBy" } }, H);
  return cap([f.name, `id: ${f.id}`, f.folder ? `folder with ${f.folder.childCount ?? "?"} items` : `type: ${f.file?.mimeType ?? "?"}`, f.size !== undefined ? `size: ${f.size}` : "",
    `modified: ${f.lastModifiedDateTime}`, `created: ${f.createdDateTime}`, f.lastModifiedBy?.user?.displayName ? `modified by: ${f.lastModifiedBy.user.displayName}` : "", f.webUrl ? `link: ${f.webUrl}` : ""].filter(Boolean).join("\n"), maxOf(WHO, o.max));
}
/** Save a text file at `path` (folders in the path are created by Graph). Fails when it exists unless `replace: true`. A dry-run plan until `confirm: true`. */
export async function upload(a: { path: string; text: string; replace?: boolean; confirm?: boolean }): Promise<Plan | Done<{ id: string; name: string; size: number; link: string }>> {
  const p = pathOf(a.path), text = textOf(WHO, "text", a.text, 200000);
  clean(WHO, "path", a.path); clean(WHO, "text", text);
  const bytes = new TextEncoder().encode(text).length, behavior = a.replace === true ? "replace" : "fail";
  if (!a.confirm) return plan("onedrive upload", WHO, { call: `PUT /root:/${p}:/content?@microsoft.graph.conflictBehavior=${behavior}`, bytes, replaces_existing: behavior === "replace" });
  try {
    const j = await jcall(WHO, { method: "PUT", path: `/root:/${p}:/content`, query: { "@microsoft.graph.conflictBehavior": behavior }, body: text, headers: { "content-type": "text/plain; charset=utf-8" }, confirm: true }, H);
    return { id: String(j.id ?? ""), name: String(j.name ?? ""), size: Number(j.size ?? bytes), link: brief(String(j.webUrl ?? ""), 200) };
  } catch (e) {
    if (e instanceof OmniError && e.status === 409) throw fail(WHO, 409, `${a.path} already exists: pass replace: true to overwrite it`);
    throw e;
  }
}
