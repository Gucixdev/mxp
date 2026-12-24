// Shared door of the adapters and of omniapi: every request goes through one Transport. In a codemode run that is the
// bridge to the host (src/omni.rs), which holds the keys and the host allowlist. Nothing here ever sees a key.

export type FormPart = { name: string; value?: string; b64?: string; filename?: string; type?: string };
type Common = {
  method?: string;
  /** Starts with "/", no "..", no "?" (use `query`). The host adds the base URL of the adapter or provider. */
  path: string;
  query?: Record<string, string | number | boolean | (string | number)[]>;
  json?: unknown;
  body?: string;
  form?: FormPart[];
  headers?: Record<string, string>;
  /** The answer is bytes: `b64` is filled instead of `text`. */
  binary?: boolean;
  /** Needed by the host for POST, PUT, PATCH and DELETE on a guarded adapter or provider. */
  confirm?: boolean;
  timeout_s?: number;
};
/** A call to a model provider of `omniapi/providers.json`. */
export type Req = Common & { provider: string; adapter?: undefined };
/** A call to the service of an adapter: the base URL, the auth and the hosts come from its `adapter.json`. */
export type AReq = Common & { adapter: string; provider?: undefined };
export type Res = { status: number; ok: boolean; text: string; b64?: string; headers: Record<string, string> };
export type ProviderInfo = {
  name: string; kind: string; keyed: boolean; keyless: boolean; local: boolean; paid: boolean; free_only: boolean;
  prefer: string[]; models: string[]; image?: string; stt?: string; tts?: { model: string; voice: string }; signup: string;
};
/** One adapter as the host sees it. `keys` are variable names; a value never appears here. `keyed` is false while the
 * adapter is switched off in the dashboard (`enabled: false`), also when its key is set (`key_set`). */
export type AdapterInfo = {
  id: string; about: string; kind: string; hosts: string[]; keys: string[]; keyed: boolean; enabled?: boolean; key_set?: boolean; writes: string[]; uses: string[];
  license: { spdx: string; api_terms: string }; notes: string;
};
export type Transport = { http(r: Req | AReq): Promise<Res>; providers(): Promise<ProviderInfo[]>; adapters(): Promise<AdapterInfo[]> };

export class OmniError extends Error {
  constructor(public provider: string, public status: number, message: string) { super(message); this.name = "OmniError"; }
}

declare const __mx: ((o: unknown) => Promise<any>) | undefined;

const nobridge = (who: string) => Promise.reject(new OmniError(who, 0, "no bridge: run this inside codemode.run"));
const bridge: Transport = {
  http: (r) => typeof __mx === "undefined" ? nobridge(r.adapter ?? r.provider) : __mx({ op: "omni.http", req: r }),
  providers: () => typeof __mx === "undefined" ? nobridge("") : __mx({ op: "omni.providers" }),
  adapters: () => typeof __mx === "undefined" ? nobridge("") : __mx({ op: "omni.adapters" }),
};

let transport: Transport = bridge;
/** Tests put a fake transport here; `null` restores the bridge. */
export function setTransport(t: Transport | null) { transport = t ?? bridge; cache = null; acache = null; }

let cache: Promise<ProviderInfo[]> | null = null;
/** All rows of the host's provider table with `keyed` (a key is set, or none is needed). Cached for the run. */
export function providers(kind?: string): Promise<ProviderInfo[]> {
  cache ??= transport.providers();
  return cache.then((l) => (kind ? l.filter((p) => p.kind === kind) : l));
}

export async function provider(name: string): Promise<ProviderInfo> {
  const p = (await providers()).find((x) => x.name === name);
  if (!p) throw new OmniError(name, 0, `unknown provider ${name}`);
  return p;
}

let acache: Promise<AdapterInfo[]> | null = null;
/** Every adapter of the build with `keyed` (every key it needs is set). Cached for the run. */
export function adapterInfos(): Promise<AdapterInfo[]> {
  acache ??= transport.adapters();
  return acache;
}

/** One request. A transport failure or a refusal of the host (no key, guard, bad path) throws; an HTTP status does not. */
export async function http(r: Req | AReq): Promise<Res> {
  try {
    return await transport.http(r);
  } catch (e) {
    if (e instanceof OmniError) throw e;
    throw new OmniError(r.adapter ?? r.provider, 0, String((e as Error).message ?? e).slice(0, 300));
  }
}

export const brief = (s: string, n = 200) => s.replace(/\s+/g, " ").trim().slice(0, n);

/** A request that must succeed; the answer is parsed JSON ({} for an empty body). */
export async function json<T = any>(r: Req | AReq): Promise<T> {
  const x = await http(r);
  const who = r.adapter ?? r.provider;
  if (!x.ok) throw new OmniError(who, x.status, `${who}: ${x.status} ${brief(x.text)}`);
  return (x.text ? JSON.parse(x.text) : {}) as T;
}

/** The shape of a finished call, so that `result.dry_run` can be tested on `Plan | Done<T>`. */
export type Done<T> = T & { dry_run?: false };
/** What a mutating call returns when `confirm` is not true: what would be sent, and nothing is. */
export type Plan = { dry_run: true; plan: Record<string, unknown>; note: string };
export function plan(action: string, provider: string, detail: Record<string, unknown>): Plan {
  return { dry_run: true, plan: { action, provider, ...detail }, note: "nothing was sent; call again with confirm: true to do it" };
}

export function noNewline(name: string, v: string) {
  if (/[\r\n]/.test(v)) throw new OmniError("", 0, `${name} has a newline`);
}

export function b64encode(u: Uint8Array): string {
  let s = "";
  for (let i = 0; i < u.length; i += 0x8000) s += String.fromCharCode(...u.subarray(i, i + 0x8000));
  return btoa(s);
}
export function b64decode(s: string): Uint8Array { return Uint8Array.from(atob(s), (c) => c.charCodeAt(0)); }
