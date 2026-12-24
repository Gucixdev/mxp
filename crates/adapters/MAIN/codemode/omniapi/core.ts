// omniapi core: the one door to the network. Every request goes through a Transport; in a codemode run that is the
// bridge to the host (src/omni.rs), which holds the keys. Nothing here ever sees a key.

export type FormPart = { name: string; value?: string; b64?: string; filename?: string; type?: string };
export type Req = {
  provider: string;
  method?: string;
  /** Starts with "/", no "..", no "?" (use `query`). The host adds the base URL of the provider. */
  path: string;
  query?: Record<string, string | number | boolean | (string | number)[]>;
  json?: unknown;
  body?: string;
  form?: FormPart[];
  headers?: Record<string, string>;
  /** The answer is bytes: `b64` is filled instead of `text`. */
  binary?: boolean;
  /** Needed by the host for POST, PUT, PATCH and DELETE on a guarded provider (mail, notes, hosting, REST services). */
  confirm?: boolean;
  timeout_s?: number;
};
export type Res = { status: number; ok: boolean; text: string; b64?: string; headers: Record<string, string> };
export type ProviderInfo = {
  name: string; kind: string; keyed: boolean; keyless: boolean; local: boolean; paid: boolean; free_only: boolean;
  prefer: string[]; models: string[]; image?: string; stt?: string; tts?: { model: string; voice: string }; signup: string;
};
export type Transport = { http(r: Req): Promise<Res>; providers(): Promise<ProviderInfo[]> };

export class OmniError extends Error {
  constructor(public provider: string, public status: number, message: string) { super(message); this.name = "OmniError"; }
}

declare const __mx: ((o: unknown) => Promise<any>) | undefined;

const bridge: Transport = {
  http: (r) => {
    if (typeof __mx === "undefined") return Promise.reject(new OmniError(r.provider, 0, "no bridge: run this inside codemode.run"));
    return __mx({ op: "omni.http", req: r });
  },
  providers: () => {
    if (typeof __mx === "undefined") return Promise.reject(new OmniError("", 0, "no bridge: run this inside codemode.run"));
    return __mx({ op: "omni.providers" });
  },
};

let transport: Transport = bridge;
/** Tests put a fake transport here; `null` restores the bridge. */
export function setTransport(t: Transport | null) { transport = t ?? bridge; cache = null; }

let cache: Promise<ProviderInfo[]> | null = null;
/** All rows of the host's table with `keyed` (a key is set, or none is needed). Cached for the run. */
export function providers(kind?: string): Promise<ProviderInfo[]> {
  cache ??= transport.providers();
  return cache.then((l) => (kind ? l.filter((p) => p.kind === kind) : l));
}

export async function provider(name: string): Promise<ProviderInfo> {
  const p = (await providers()).find((x) => x.name === name);
  if (!p) throw new OmniError(name, 0, `unknown provider ${name}`);
  return p;
}

/** One request. A transport failure or a refusal of the host (no key, guard, bad path) throws; an HTTP status does not. */
export async function http(r: Req): Promise<Res> {
  try {
    return await transport.http(r);
  } catch (e) {
    if (e instanceof OmniError) throw e;
    throw new OmniError(r.provider, 0, String((e as Error).message ?? e).slice(0, 300));
  }
}

export const brief = (s: string, n = 200) => s.replace(/\s+/g, " ").trim().slice(0, n);

/** A request that must succeed; the answer is parsed JSON ({} for an empty body). */
export async function json<T = any>(r: Req): Promise<T> {
  const x = await http(r);
  if (!x.ok) throw new OmniError(r.provider, x.status, `${r.provider}: ${x.status} ${brief(x.text)}`);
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
