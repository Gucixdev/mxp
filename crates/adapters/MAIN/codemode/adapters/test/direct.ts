// Test transport: does in TypeScript what src/omni.rs and src/adapters.rs do on the host (adapter manifest, host
// allowlist, key injection, guard, scrub), against a fake server. The real host side is tested in Rust and by e2e.ts.
// Keys here are fake strings built at run time.
import { type AReq, type AdapterInfo, type ProviderInfo, type Req, type Res, setTransport } from "../core.ts";

type Row = Record<string, any>;
const root = new URL("../", import.meta.url);
const providerRows: Row[] = JSON.parse(Deno.readTextFileSync(new URL("../../omniapi/providers.json", import.meta.url))).providers;
export const manifests: Row[] = [...Deno.readDirSync(root)].filter((e) => e.isDirectory && e.name !== "test")
  .map((e) => { try { return JSON.parse(Deno.readTextFileSync(new URL(`${e.name}/adapter.json`, root))); } catch { return null; } })
  .filter((m): m is Row => !!m).sort((a, b) => a.id.localeCompare(b.id));
const adapterRows: Row[] = manifests.filter((m) => m.base || m.base_env).map((m) => ({ ...m, name: m.id }));

/** The host of a URL, or "" when it is not one. */
export const hostOf = (u: string) => { try { return new URL(u).host; } catch { return ""; } };

export function useFake(fake: { url: string }, keys: Record<string, string>, env: Record<string, string> = {}) {
  const val = (k: string) => keys[k] || env[k];
  const keyNames = (r: Row): string[] => Object.entries(r.auth ?? {}).filter(([k]) => k.endsWith("env")).map(([, v]) => String(v));
  const have = (r: Row) => !r.auth || r.auth.t === "none" ? !r.base_env || !!val(r.base_env)
    : (r.auth.t === "oauth" ? !!(keys[r.auth.access_env] || (keys[r.auth.refresh_env] && keys[r.auth.client_id_env])) : !!keys[r.auth.env] || r.auth.optional === true);
  const scrub = (s: string) => Object.values(keys).reduce((a, k) => (k && k.length >= 8 ? a.split(k).join("[key]") : a), s);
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
    providers: async (): Promise<ProviderInfo[]> => providerRows.map((r) => ({ name: r.name, kind: r.kind, keyed: !!have(r), keyless: r.auth.t === "none", local: !!r.local, paid: !!r.paid, free_only: !!r.free_only, prefer: r.prefer ?? [], models: r.models ?? [], image: r.image, stt: r.stt, tts: r.tts, signup: r.signup ?? "" })),
    adapters: async (): Promise<AdapterInfo[]> => manifests.map((m) => ({
      id: m.id, about: m.about, kind: m.kind ?? "", hosts: m.hosts ?? [], keys: keyNames(m), writes: m.writes ?? [], uses: m.uses ?? [],
      keyed: m.base || m.base_env ? !!have({ ...m, name: m.id }) : true, license: m.license, notes: m.notes ?? "",
    })),
    async http(q: Req | AReq): Promise<Res> {
      const table = q.adapter ? adapterRows : providerRows;
      const r = table.find((x) => x.name === (q.adapter ?? q.provider));
      if (!r) throw new Error(`unknown ${q.adapter ? "adapter" : "provider"} ${q.adapter ?? q.provider}`);
      if (!have(r)) throw new Error(`${r.name}: no key (set ${keyNames(r)[0] ?? r.base_env})`);
      const method = (q.method ?? "GET").toUpperCase();
      if (!q.path.startsWith("/") || q.path.startsWith("//") || q.path.includes("..") || q.path.includes("?") || q.path.includes("#")) throw new Error("bad path");
      if (r.guard && !["GET", "HEAD"].includes(method) && !q.confirm && !readPost(r, q.path)) throw new Error(`${r.name}: ${method} ${q.path} needs confirm=true`);
      // the real host refuses a manifest whose base URL leaves its `hosts`; the table is checked once here
      if (q.adapter && r.base && !(r.hosts ?? []).includes(hostOf(r.base))) throw new Error(`${r.name}: base host is not in hosts`);
      const u = new URL(`${fake.url}/${r.name}${q.path}`);
      for (const [k, v] of Object.entries(q.query ?? {})) for (const x of Array.isArray(v) ? v : [v]) u.searchParams.append(k, String(x));
      const h = new Headers(r.headers ?? {});
      // src/omni.rs HEADERS: a script may set only these; the real host refuses any other
      for (const [k, v] of Object.entries(q.headers ?? {})) {
        if (!/^(content-type|accept|prefer|notion-version|anthropic-version|mcp-protocol-version|mcp-session-id)$/i.test(k) || /[\x00-\x1f"\\\x7f]/.test(String(v))) throw new Error(`header ${JSON.stringify(k)} is not allowed (or has a bad value)`);
        h.set(k, String(v));
      }
      const a = r.auth ?? { t: "none" };
      if (a.t === "bearer") { if (keys[a.env]) h.set("authorization", `Bearer ${keys[a.env]}`); }
      else if (a.t === "header") { if (keys[a.env]) h.set(a.name, keys[a.env]); }
      else if (a.t === "query") { if (keys[a.env]) u.searchParams.set(a.name, keys[a.env]); }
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
