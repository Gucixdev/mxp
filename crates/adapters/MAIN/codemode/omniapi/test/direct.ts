// Test transport: does in TypeScript what src/omni.rs does on the host (table, key injection, guard, scrub), against a fake server.
// The real host side is tested in src/omni.rs and by test/e2e.sh. Keys here are fake strings.
import { type Req, type Res, setTransport, type ProviderInfo } from "../core.ts";

type Row = Record<string, any>;
const table: Row[] = JSON.parse(Deno.readTextFileSync(new URL("../providers.json", import.meta.url))).providers;

export function useFake(fake: { url: string }, keys: Record<string, string>) {
  const have = (r: Row) => r.auth.t === "none" || !!keys[r.auth.env] || (r.auth.t === "oauth" && (keys[r.auth.access_env] || keys[r.auth.refresh_env]));
  const scrub = (s: string) => Object.values(keys).reduce((a, k) => (k ? a.split(k).join("[key]") : a), s);
  const tokens: Record<string, string> = {};
  async function bearer(r: Row): Promise<string> {
    if (keys[r.auth.access_env]) return keys[r.auth.access_env];
    if (tokens[r.name]) return tokens[r.name];
    const form = new URLSearchParams({ client_id: keys[r.auth.client_id_env] ?? "", refresh_token: keys[r.auth.refresh_env], grant_type: "refresh_token" });
    const x = await fetch(`${fake.url}/${r.name}/token`, { method: "POST", body: form });
    if (!x.ok) throw new Error(`token ${x.status}`);
    return (tokens[r.name] = (await x.json()).access_token);
  }
  const readPost = (r: Row, path: string) => (r.read_post ?? []).some((g: string) => new RegExp("^" + g.split("*").map((s) => s.replace(/[.+?^${}()|[\]\\]/g, "\\$&")).join("[^/]+") + "$").test(path));
  setTransport({
    providers: async (): Promise<ProviderInfo[]> => table.map((r) => ({ name: r.name, kind: r.kind, keyed: !!have(r), keyless: r.auth.t === "none", local: !!r.local, paid: !!r.paid, free_only: !!r.free_only, prefer: r.prefer ?? [], models: r.models ?? [], image: r.image, stt: r.stt, tts: r.tts, signup: r.signup ?? "" })),
    async http(q: Req): Promise<Res> {
      const r = table.find((x) => x.name === q.provider);
      if (!r) throw new Error(`unknown provider ${q.provider}`);
      if (!have(r)) throw new Error(`${r.name}: no key`);
      const method = (q.method ?? "GET").toUpperCase();
      if (!q.path.startsWith("/") || q.path.includes("..") || q.path.includes("?")) throw new Error("bad path");
      if (r.guard && !["GET", "HEAD"].includes(method) && !q.confirm && !readPost(r, q.path)) throw new Error(`${r.name}: ${method} ${q.path} needs confirm=true`);
      const u = new URL(`${fake.url}/${r.name}${q.path}`);
      for (const [k, v] of Object.entries(q.query ?? {})) for (const x of Array.isArray(v) ? v : [v]) u.searchParams.append(k, String(x));
      const h = new Headers(r.headers ?? {});
      for (const [k, v] of Object.entries(q.headers ?? {})) if (!/^(authorization|x-api-key|host|cookie)$/i.test(k)) h.set(k, String(v));
      const a = r.auth;
      if (a.t === "bearer") h.set("authorization", `Bearer ${keys[a.env]}`);
      else if (a.t === "header") h.set(a.name, keys[a.env]);
      else if (a.t === "query") u.searchParams.set(a.name, keys[a.env]);
      else if (a.t === "oauth") h.set("authorization", `Bearer ${await bearer(r)}`);
      let body: BodyInit | undefined;
      if (q.form) {
        const f = new FormData();
        for (const p of q.form) if (p.b64 !== undefined) f.append(p.name, new Blob([Uint8Array.from(atob(p.b64), (c) => c.charCodeAt(0))]), p.filename); else f.append(p.name, p.value ?? "");
        body = f;
      } else if (q.json !== undefined) { body = JSON.stringify(q.json); h.set("content-type", "application/json"); }
      else if (q.body !== undefined) body = q.body;
      const x = await fetch(u, { method, headers: h, body });
      const bytes = new Uint8Array(await x.arrayBuffer());
      const heads: Record<string, string> = {};
      x.headers.forEach((v, k) => (heads[k] = scrub(v)));
      if (q.binary) { let s = ""; for (const b of bytes) s += String.fromCharCode(b); return { status: x.status, ok: x.ok, text: x.ok ? "" : scrub(new TextDecoder().decode(bytes)), b64: btoa(s), headers: heads }; }
      return { status: x.status, ok: x.ok, text: scrub(new TextDecoder().decode(bytes)), headers: heads };
    },
  });
}
