// Obsidian (a folder of .md files: run with the vault as `cwd`, or pass `vault`) and Notion (REST, key on the host).
// Writes are dry-run plans until `confirm: true`.
import { type Done, type Plan, OmniError, json, plan } from "./core.ts";

const NOT_FOUND = (e: unknown) => e instanceof Deno.errors.NotFound;

async function inside(vault: string, rel: string): Promise<string> {
  const root = await Deno.realPath(vault);
  if (rel.startsWith("/") || rel.split(/[\\/]/).includes("..") || rel.includes("\0")) throw new OmniError("obsidian", 0, `path leaves the vault: ${rel}`);
  const path = `${root}/${rel.endsWith(".md") ? rel : rel + ".md"}`;
  // the deepest existing parent must still be inside the vault once symlinks are resolved
  let probe = path;
  for (;;) {
    try { const real = await Deno.realPath(probe); if (real !== root && !real.startsWith(root + "/")) throw new OmniError("obsidian", 0, `path leaves the vault: ${rel}`); break; }
    catch (e) { if (!NOT_FOUND(e)) throw e; const up = probe.slice(0, probe.lastIndexOf("/")); if (up.length < root.length) break; probe = up; }
  }
  return path;
}

async function* walk(dir: string, root: string): AsyncGenerator<string> {
  const names: string[] = [];
  for await (const e of Deno.readDir(dir)) names.push(e.name);
  for (const n of names.sort()) {
    if (n === ".obsidian" || n === ".trash" || n === ".git") continue;
    const p = `${dir}/${n}`;
    const st = await Deno.lstat(p);
    if (st.isDirectory) yield* walk(p, root);
    else if (st.isFile && n.endsWith(".md")) yield p.slice(root.length + 1);
  }
}

export const obsidian = {
  async search(a: { query: string; vault?: string; limit?: number }): Promise<{ path: string; snippet: string }[]> {
    const root = await Deno.realPath(a.vault ?? "."), q = a.query.toLowerCase(), out: { path: string; snippet: string }[] = [];
    for await (const rel of walk(root, root)) {
      const t = await Deno.readTextFile(`${root}/${rel}`).catch(() => "");
      const i = t.toLowerCase().indexOf(q);
      if (i >= 0 || rel.toLowerCase().includes(q)) out.push({ path: rel, snippet: i >= 0 ? t.slice(Math.max(0, i - 60), i + 100).replace(/\n/g, " ") : "" });
      if (out.length >= (a.limit ?? 20)) break;
    }
    return out;
  },
  async read(a: { path: string; vault?: string }): Promise<string> {
    const p = await inside(a.vault ?? ".", a.path);
    try { return await Deno.readTextFile(p); } catch (e) { if (NOT_FOUND(e)) throw new OmniError("obsidian", 0, `no note ${a.path}`); throw e; }
  },
  async write(a: { path: string; text: string; vault?: string; append?: boolean; confirm?: boolean }): Promise<Plan | Done<{ path: string; chars: number }>> {
    const p = await inside(a.vault ?? ".", a.path);
    const exists = await Deno.stat(p).then(() => true, () => false);
    if (!a.confirm) return plan("obsidian write", "obsidian", { path: a.path, chars: a.text.length, append: !!a.append, exists });
    await Deno.mkdir(p.slice(0, p.lastIndexOf("/")), { recursive: true });
    // re-check after the folders exist: a symlink made in between must not lead out
    await inside(a.vault ?? ".", a.path);
    let t = a.text;
    if (a.append && exists) t = (await Deno.readTextFile(p)).replace(/\n+$/, "") + "\n\n" + t;
    await Deno.writeTextFile(p, t.endsWith("\n") ? t : t + "\n");
    return { path: a.path, chars: a.text.length };
  },
};

const title = (o: any): string => {
  for (const v of Object.values<any>(o.properties ?? {})) if (v.type === "title") return (v.title ?? []).map((t: any) => t.plain_text ?? "").join("") || "(untitled)";
  return Array.isArray(o.title) ? o.title.map((t: any) => t.plain_text ?? "").join("") : "(untitled)";
};

export const notion = {
  async search(a: { query: string; limit?: number }): Promise<{ id: string; type: string; title: string }[]> {
    const j = await json<{ results?: any[] }>({ provider: "notion", method: "POST", path: "/search", json: { query: a.query, page_size: Math.min(a.limit ?? 20, 100) } });
    return (j.results ?? []).map((o) => ({ id: o.id, type: o.object, title: title(o) }));
  },
  async read(a: { id: string }): Promise<string> {
    if (!/^[0-9a-fA-F-]{4,40}$|^[\w-]{1,40}$/.test(a.id)) throw new OmniError("notion", 0, "bad page id");
    const j = await json<{ results?: any[] }>({ provider: "notion", path: `/blocks/${a.id}/children`, query: { page_size: 100 } });
    const lines = (j.results ?? []).map((b) => (b[b.type]?.rich_text ?? []).map((x: any) => x.plain_text ?? "").join(""));
    return lines.join("\n") || "(empty page)";
  },
  async create(a: { parent: string; title: string; text?: string; confirm?: boolean }): Promise<Plan | Done<{ id: string; url: string }>> {
    const paras = (a.text ?? "").split("\n\n").filter((p) => p.trim());
    if (!a.confirm) return plan("notion create page", "notion", { parent: a.parent, title: a.title, paragraphs: paras.length });
    const j = await json({
      provider: "notion", method: "POST", path: "/pages", confirm: true,
      json: {
        parent: { page_id: a.parent }, properties: { title: { title: [{ text: { content: a.title } }] } },
        children: paras.map((p) => ({ object: "block", type: "paragraph", paragraph: { rich_text: [{ text: { content: p.slice(0, 2000) } }] } })),
      },
    });
    return { id: j.id, url: j.url ?? "" };
  },
};
