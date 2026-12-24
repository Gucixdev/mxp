// Notion (REST). The key stays on the host. Writes are dry-run plans until `confirm: true`.
import { type Done, type Plan, OmniError, json, plan } from "../core.ts";

const title = (o: any): string => {
  for (const v of Object.values<any>(o.properties ?? {})) if (v.type === "title") return (v.title ?? []).map((t: any) => t.plain_text ?? "").join("") || "(untitled)";
  return Array.isArray(o.title) ? o.title.map((t: any) => t.plain_text ?? "").join("") : "(untitled)";
};

export async function search(a: { query: string; limit?: number }): Promise<{ id: string; type: string; title: string }[]> {
  const j = await json<{ results?: any[] }>({ adapter: "notion", method: "POST", path: "/search", json: { query: a.query, page_size: Math.min(a.limit ?? 20, 100) } });
  return (j.results ?? []).map((o) => ({ id: o.id, type: o.object, title: title(o) }));
}
export async function read(a: { id: string }): Promise<string> {
  if (!/^[0-9a-fA-F-]{4,40}$|^[\w-]{1,40}$/.test(a.id)) throw new OmniError("notion", 0, "bad page id");
  const j = await json<{ results?: any[] }>({ adapter: "notion", path: `/blocks/${a.id}/children`, query: { page_size: 100 } });
  const lines = (j.results ?? []).map((b) => (b[b.type]?.rich_text ?? []).map((x: any) => x.plain_text ?? "").join(""));
  return lines.join("\n") || "(empty page)";
}
export async function create(a: { parent: string; title: string; text?: string; confirm?: boolean }): Promise<Plan | Done<{ id: string; url: string }>> {
  const paras = (a.text ?? "").split("\n\n").filter((p) => p.trim());
  if (!a.confirm) return plan("notion create page", "notion", { parent: a.parent, title: a.title, paragraphs: paras.length });
  const j = await json({
    adapter: "notion", method: "POST", path: "/pages", confirm: true,
    json: {
      parent: { page_id: a.parent }, properties: { title: { title: [{ text: { content: a.title } }] } },
      children: paras.map((p) => ({ object: "block", type: "paragraph", paragraph: { rich_text: [{ text: { content: p.slice(0, 2000) } }] } })),
    },
  });
  return { id: j.id, url: j.url ?? "" };
}
