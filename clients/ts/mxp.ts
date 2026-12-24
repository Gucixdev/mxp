// MXP client for TypeScript: the gateway's REST API with `fetch` and nothing else. Deno, or Node 22.18+ (runs .ts
// directly; older Node needs the types stripped first). Only erasable type syntax is used.
//
//   import * as mxp from "./mxp.ts";
//   await mxp.call("graphify.find", { q: "x" });   // the tool's structured content, else its text
//   await mxp.search("blender render");            // { total_tools, hits: [{ tool, about, state }], notes }
//   await mxp.describe("graphify.find");           // signature and JSON schema
//   await mxp.catalog(); await mxp.status();
//
// Where it connects, first match wins: MXP_REST_URL + MXP_REST_TOKEN; MXP_REST + MXP_TOKEN (what a trusted child of
// the gateway gets); rest.json in $MXP_STATE, else ~/.local/state/mxp. Loopback only: any other host is refused so
// the token cannot be sent elsewhere. Redirects are not followed.
//
// `name` (or MXP_NAME) is the caller name, sent as `token.name`; the audit shows `via name`. 1-40 characters of
// A-Z a-z 0-9 _ -. The gateway refuses a name that calls a tool of the server of the same name.
//
// Errors are MxpError with the server's text; `.status` is the HTTP status when there was one. The token never
// appears in a message.
import { readFileSync, statSync } from "node:fs";
import { homedir } from "node:os";
import process from "node:process";

export const VERSION = "0.1.0";
/** The gateway's body limit (axum default); a bigger call would be answered with 413. */
export const MAX_REQUEST = 2 * 1024 * 1024;
export const MAX_RESPONSE = 32 * 1024 * 1024;
const REST_JSON_MAX = 4096;
const NAME_RE = /^[A-Za-z0-9_-]{1,40}$/;
const TOOL_RE = /^[A-Za-z0-9._-]+$/;
const LOOPBACK = ["127.0.0.1", "localhost", "[::1]"];

export class MxpError extends Error {
  status: number | null;
  constructor(message: string, status: number | null = null) {
    super(message);
    this.name = "MxpError";
    this.status = status;
  }
}

export interface ClientOptions {
  url?: string;
  token?: string;
  name?: string;
  /** seconds to wait for calls that are not `call` (default 120) */
  timeout?: number;
  /** cap on the size of an answer (default 32 MiB) */
  maxBytes?: number;
}
export interface CallOptions {
  /** the tool's deadline on the gateway, in seconds; sent as timeout_s */
  timeout?: number;
  name?: string;
  /** return the whole MCP result instead of structured content or text */
  raw?: boolean;
  /** seconds added to `timeout` for the HTTP wait (default 5; 660 when no timeout is given) */
  httpSlack?: number;
}
export interface SearchOptions {
  server?: string;
  limit?: number;
  name?: string;
}
export interface Hit {
  tool: string;
  about: string;
  state: string;
}
export interface SearchResult {
  total_tools: number;
  notes: string[];
  hits: Hit[];
}

function env(k: string): string | undefined {
  try {
    const v = process.env[k];
    return v === undefined || v === "" ? undefined : v;
  } catch {
    return undefined; // Deno without --allow-env
  }
}

/** Deno's fetch (and Node's with NODE_USE_ENV_PROXY=1) sends even loopback requests through HTTP_PROXY unless
 *  NO_PROXY lists 127.0.0.1; the token would go to the proxy. Refuse instead of leaking it. */
function checkProxy(): void {
  const usesEnvProxy = typeof Deno !== "undefined" || env("NODE_USE_ENV_PROXY") === "1";
  if (!usesEnvProxy) return;
  const proxied = ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"].some((k) => env(k) !== undefined);
  if (!proxied) return;
  const no = (env("NO_PROXY") ?? env("no_proxy") ?? "").split(",").map((s) => s.trim());
  if (no.some((s) => s === "127.0.0.1" || s.startsWith("127.0.0.1/"))) return;
  throw new MxpError("an HTTP proxy is set in the environment and fetch would send the token through it; add 127.0.0.1 to NO_PROXY");
}

function stateDir(): string {
  const d = env("MXP_STATE");
  if (d) return d;
  return `${env("XDG_STATE_HOME") ?? `${homedir()}/.local/state`}/mxp`;
}

function discover(): [string, string] {
  let url = env("MXP_REST_URL"), token = env("MXP_REST_TOKEN");
  if (url && token) return [url, token];
  url = env("MXP_REST");
  token = env("MXP_TOKEN");
  if (url && token) return [url, token];
  const path = `${stateDir()}/rest.json`;
  let text: string;
  try {
    if (statSync(path).size > REST_JSON_MAX) throw new MxpError(`${path} is larger than ${REST_JSON_MAX} bytes; not reading it`);
    text = readFileSync(path, "utf8");
  } catch (e) {
    if (e instanceof MxpError) throw e;
    throw new MxpError(`cannot read ${path} (${(e as { code?: string }).code ?? "error"}); is the gateway running? Or set MXP_REST_URL and MXP_REST_TOKEN`);
  }
  try {
    const d = JSON.parse(text);
    const port = Number(d.port);
    if (!Number.isInteger(port) || port < 1 || port > 65535 || typeof d.token !== "string" || !d.token) throw 0;
    return [`http://127.0.0.1:${port}`, d.token];
  } catch {
    throw new MxpError(`${path} is not a rest.json with port and token`);
  }
}

function hostPort(url: string): string {
  let u: URL;
  try {
    u = new URL(url.includes("://") ? url : `http://${url}`);
  } catch {
    throw new MxpError("the gateway address must be http://127.0.0.1:PORT");
  }
  if (u.protocol !== "http:" || !LOOPBACK.includes(u.hostname) || !u.port) {
    throw new MxpError("the gateway address must be http://127.0.0.1:PORT (loopback only, so the token stays on this machine)");
  }
  return `${u.hostname}:${u.port}`;
}

function checkName(name: string | undefined): string | undefined {
  if (name !== undefined && !NAME_RE.test(name)) throw new MxpError("caller name must be 1-40 characters of A-Z a-z 0-9 _ -");
  return name;
}

const cut = (s: string, n = 2000) => (s.length <= n ? s : s.slice(0, n) + "...");

async function readCapped(res: Response, max: number): Promise<Uint8Array | null> {
  const chunks: Uint8Array[] = [];
  let n = 0;
  if (!res.body) return new Uint8Array();
  const r = res.body.getReader();
  for (;;) {
    const { done, value } = await r.read();
    if (done) break;
    n += value.length;
    if (n > max) {
      await r.cancel();
      return null;
    }
    chunks.push(value);
  }
  const out = new Uint8Array(n);
  let o = 0;
  for (const c of chunks) {
    out.set(c, o);
    o += c.length;
  }
  return out;
}

export class Client {
  #url?: string;
  #token?: string;
  name?: string;
  timeout: number;
  maxBytes: number;

  constructor(o: ClientOptions = {}) {
    if ((o.url === undefined) !== (o.token === undefined)) throw new MxpError("give url and token together, or neither");
    this.#url = o.url;
    this.#token = o.token;
    this.name = checkName(o.name);
    this.timeout = o.timeout ?? 120;
    this.maxBytes = o.maxBytes ?? MAX_RESPONSE;
  }

  toJSON() {
    return { url: this.#url, name: this.name };
  }

  async #request(method: string, path: string, body: unknown, name: string | undefined, timeout: number | undefined): Promise<any> {
    const nm = checkName(name ?? this.name ?? env("MXP_NAME"));
    const [url, token] = this.#url !== undefined ? [this.#url, this.#token!] : discover();
    const hp = hostPort(url);
    checkProxy();
    const base = token.split(".")[0];
    const header = nm ? `${base}.${nm}` : token;
    const clean = (s: string) => [token, base, header].filter(Boolean).reduce((a, t) => a.split(t).join("<token>"), s);
    const headers: Record<string, string> = { "x-mxp-token": header, "accept": "application/json" };
    let data: string | undefined;
    if (body !== undefined) {
      data = JSON.stringify(body);
      const size = new TextEncoder().encode(data).length;
      if (size > MAX_REQUEST) throw new MxpError(`request too large: ${size} bytes, the gateway takes at most ${MAX_REQUEST}`);
      headers["content-type"] = "application/json";
    }
    let res: Response;
    try {
      res = await fetch(`http://${hp}${path}`, {
        method,
        headers,
        body: data,
        redirect: "manual",
        signal: AbortSignal.timeout((timeout ?? this.timeout) * 1000),
      });
    } catch (e) {
      const n = (e as Error)?.name;
      if (n === "TimeoutError" || n === "AbortError") throw new MxpError(`gateway ${hp} did not answer in time`);
      const cause = (e as { cause?: { message?: string } })?.cause?.message ?? (e as Error)?.message ?? String(e);
      throw new MxpError(clean(`cannot reach the gateway at ${hp}: ${cause}`));
    }
    if (res.status >= 300 && res.status < 400) {
      await res.body?.cancel();
      throw new MxpError(`gateway answered ${res.status}, a redirect; not followed`, res.status);
    }
    if (!res.ok) {
      const raw = (await readCapped(res, 65536)) ?? new Uint8Array();
      let text = new TextDecoder().decode(raw).trim();
      try {
        const j = JSON.parse(text);
        if (j && typeof j.error === "string") text = j.error;
      } catch { /* plain text */ }
      throw new MxpError(clean(cut(text || `gateway answered ${res.status}`)), res.status);
    }
    let raw: Uint8Array | null;
    try {
      raw = await readCapped(res, this.maxBytes);
    } catch (e) {
      const n = (e as Error)?.name;
      if (n === "TimeoutError" || n === "AbortError") throw new MxpError(`gateway ${hp} did not answer in time`);
      throw new MxpError(clean(`gateway ${hp}: ${(e as Error)?.message ?? e}`));
    }
    if (raw === null) throw new MxpError(`answer larger than the cap of ${this.maxBytes} bytes; raise maxBytes or ask for less`, res.status);
    try {
      return JSON.parse(new TextDecoder().decode(raw));
    } catch {
      throw new MxpError(`gateway answered ${res.status} but the body is not JSON`, res.status);
    }
  }

  /** Call `server.tool`. Returns the tool's structured content, else its text; `raw: true` returns the whole MCP
   *  result. A tool that reports an error rejects with MxpError and its text. */
  async call(tool: string, args: unknown = {}, o: CallOptions = {}): Promise<unknown> {
    if (typeof tool !== "string" || !tool.includes(".") || !TOOL_RE.test(tool)) throw new MxpError(`tool must be written server.tool, not ${JSON.stringify(tool)}`);
    const body: Record<string, unknown> = { tool, args: args ?? {} };
    if (o.timeout !== undefined) body.timeout_s = o.timeout;
    const wait = o.timeout === undefined ? 660 : o.timeout + (o.httpSlack ?? 5);
    const r = await this.#request("POST", "/v1/call", body, o.name, wait);
    if (o.raw) return r;
    const text = Array.isArray(r?.content) ? r.content.filter((c: any) => typeof c?.text === "string").map((c: any) => c.text).join("\n") : "";
    if (r?.isError === true) throw new MxpError(text || `${tool} failed`);
    if (r?.structuredContent !== undefined && r.structuredContent !== null) return r.structuredContent;
    return text;
  }

  /** Find tools by words. */
  search(q = "", o: SearchOptions = {}): Promise<SearchResult> {
    const p = new URLSearchParams({ q, limit: String(Math.trunc(o.limit ?? 20)) });
    if (o.server) p.set("server", o.server);
    return this.#request("GET", `/v1/search?${p}`, undefined, o.name, undefined);
  }

  /** Signature and JSON schema of one tool. */
  describe(tool: string, o: { name?: string } = {}): Promise<unknown> {
    if (typeof tool !== "string" || !TOOL_RE.test(tool)) return Promise.reject(new MxpError(`not a tool name: ${JSON.stringify(tool)}`));
    return this.#request("GET", `/v1/describe?${new URLSearchParams({ tool })}`, undefined, o.name, undefined);
  }

  /** Every known server and tool with schemas. */
  catalog(o: { name?: string } = {}): Promise<unknown> {
    return this.#request("GET", "/v1/catalog", undefined, o.name, undefined);
  }

  /** Gateway and server health. */
  status(o: { name?: string } = {}): Promise<unknown> {
    return this.#request("GET", "/v1/status", undefined, o.name, undefined);
  }
}

// The default client keeps no state: it looks the gateway up on every request, so a restarted daemon is found.
const dflt = new Client();
export const call = (tool: string, args: unknown = {}, o: CallOptions = {}) => dflt.call(tool, args, o);
export const search = (q = "", o: SearchOptions = {}) => dflt.search(q, o);
export const describe = (tool: string, o: { name?: string } = {}) => dflt.describe(tool, o);
export const catalog = (o: { name?: string } = {}) => dflt.catalog(o);
export const status = (o: { name?: string } = {}) => dflt.status(o);

// CLI: deno run -A mxp.ts call graphify.find '{"q":"x"}'
if (import.meta.main) {
  const [cmd, ...rest] = typeof Deno !== "undefined" ? Deno.args : process.argv.slice(2);
  const usage = "usage: mxp.ts status | catalog | search WORDS | describe SERVER.TOOL | call SERVER.TOOL [JSON_ARGS]";
  try {
    let out: unknown;
    if (cmd === "status" && rest.length === 0) out = await status();
    else if (cmd === "catalog" && rest.length === 0) out = await catalog();
    else if (cmd === "search") out = await search(rest.join(" "));
    else if (cmd === "describe" && rest.length === 1) out = await describe(rest[0]);
    else if (cmd === "call" && (rest.length === 1 || rest.length === 2)) {
      let a: unknown = {};
      try {
        if (rest[1] !== undefined) a = JSON.parse(rest[1]);
      } catch {
        console.error("mxp: the arguments are not JSON");
        process.exit(2);
      }
      out = await call(rest[0], a);
    } else {
      console.error(usage);
      process.exit(2);
    }
    console.log(typeof out === "string" ? out : JSON.stringify(out, null, 2));
  } catch (e) {
    console.error(`mxp: ${(e as Error).message}`);
    process.exit(1);
  }
}

declare const Deno: { args: string[] } | undefined;
