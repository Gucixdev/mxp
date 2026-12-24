// DeepWiki through its public MCP server (https://mcp.deepwiki.com/mcp, no key, public GitHub repos only). The client side
// of MCP is kept to what three read-only tool calls need: initialize, notifications/initialized, tools/call, over
// Streamable HTTP (spec 2025-11-25), reading a reply as one JSON object or as an SSE stream, and keeping an
// MCP-Session-Id when the server sends one. mcp.deepwiki.com was seen to send SSE and no session id (2026-12-24).
// The repo name and the question leave the machine; a question that looks like a secret, a path or an address is refused.
import { OmniError, type Res, brief, http } from "../core.ts";
import { leaks } from "../privacy.ts";

const WHO = "deepwiki", VERSION = "2025-11-25", KNOWN = ["2025-11-25", "2025-06-18", "2025-03-26"];
/** At most this many bytes of text come back from one call; the rest is cut at a line with a note on how to get more. */
export const CAP = 12000;
const MAX_QUESTION = 2000, MAX_TOPIC = 200;
// GitHub: owner 1-39 of letters, digits, hyphens (no hyphen at either end); name 1-100 of letters, digits, . _ - (not . or ..)
const REPO = /^(?!-)[A-Za-z0-9-]{1,39}(?<!-)\/(?!\.{1,2}$)[A-Za-z0-9._-]{1,100}$/;

type Msg = { id?: number; result?: any; error?: { code?: number; message?: string } };
type Sess = { id: string | null; version: string };

let session: Promise<Sess> | null = null;
let seq = 0;
/** Forget the session of this run (the next call starts a new one). */
export function reset() { session = null; seq = 0; }

const fail = (status: number, m: string) => new OmniError(WHO, status, `${WHO}: ${m}`);

function repoOf(repo: unknown): string {
  if (typeof repo !== "string" || !REPO.test(repo)) throw fail(0, `repo must be owner/name of a GitHub repository, not ${brief(String(repo), 60)}`);
  return repo;
}

async function post(body: unknown, s: Sess | null, timeout: number): Promise<Res> {
  const headers: Record<string, string> = { accept: "application/json, text/event-stream" };
  if (s) { headers["mcp-protocol-version"] = s.version; if (s.id) headers["mcp-session-id"] = s.id; }
  return await http({ adapter: WHO, method: "POST", path: "/mcp", json: body, headers, timeout_s: timeout });
}

function httpFail(x: Res, what: string): never {
  if (x.status === 429) throw fail(429, "rate limited (HTTP 429); wait and try again");
  throw fail(x.status, `${what}: HTTP ${x.status} ${brief(x.text, 160)}`);
}

/** The JSON messages of an SSE body (`data:` lines of each event, joined with a newline); events without JSON are skipped. */
function sse(t: string): Msg[] {
  const out: Msg[] = [];
  for (const ev of t.replace(/\r\n?/g, "\n").split("\n\n")) {
    const data = ev.split("\n").filter((l) => l.startsWith("data:")).map((l) => l.slice(5).replace(/^ /, "")).join("\n");
    if (!data.trim()) continue;
    try { out.push(JSON.parse(data)); } catch { /* a comment or a message that is not JSON */ }
  }
  return out;
}

/** The JSON-RPC response with this id, from a JSON or an SSE reply. */
function reply(x: Res, id: number): Msg {
  let msgs: Msg[];
  if ((x.headers["content-type"] ?? "").toLowerCase().includes("text/event-stream")) msgs = sse(x.text);
  else {
    try { const j = JSON.parse(x.text); msgs = Array.isArray(j) ? j : [j]; } catch { throw fail(x.status, `the reply is not JSON: ${brief(x.text, 120)}`); }
  }
  const m = msgs.find((m) => m && m.id === id && ("result" in m || "error" in m));
  if (!m) throw fail(x.status, "the reply holds no response to the request");
  return m;
}

const rpcError = (e: NonNullable<Msg["error"]>) => fail(0, brief(String(e.message ?? "error"), 200));

async function open(): Promise<Sess> {
  const id = ++seq;
  const x = await post({ jsonrpc: "2.0", id, method: "initialize", params: { protocolVersion: VERSION, capabilities: {}, clientInfo: { name: "mxp-codemode", version: "0.1" } } }, null, 60);
  if (!x.ok) httpFail(x, "initialize");
  const m = reply(x, id);
  if (m.error) throw rpcError(m.error);
  const version = String(m.result?.protocolVersion ?? "");
  if (!KNOWN.includes(version)) throw fail(0, `the server speaks MCP ${version || "(none)"}; this adapter speaks ${KNOWN.join(", ")}`);
  const sid = x.headers["mcp-session-id"] ?? null;
  if (sid !== null && !/^[\x21-\x7e]{1,200}$/.test(sid)) throw fail(0, "the session id is not visible ASCII (0x21-0x7e) of at most 200 characters");
  const s: Sess = { id: sid, version };
  const n = await post({ jsonrpc: "2.0", method: "notifications/initialized" }, s, 60);
  if (!n.ok) httpFail(n, "initialized");
  return s;
}

/** One tool call; the handshake is made once per run and reused. A 404 on a session starts a new one, once (spec). */
async function call(name: string, args: Record<string, string>): Promise<string> {
  for (let attempt = 0; ; attempt++) {
    const s = await (session ??= open().catch((e) => { session = null; throw e; }));
    const id = ++seq;
    const x = await post({ jsonrpc: "2.0", id, method: "tools/call", params: { name, arguments: args } }, s, 150);
    if (x.status === 404 && s.id && attempt === 0) { session = null; continue; }
    if (!x.ok) httpFail(x, name);
    const m = reply(x, id);
    if (m.error) throw rpcError(m.error);
    const text = (Array.isArray(m.result?.content) ? m.result.content : []).filter((c: any) => c?.type === "text").map((c: any) => String(c.text ?? "")).join("\n");
    if (m.result?.isError) throw fail(0, brief(text || "the tool reported an error", 200));
    return text;
  }
}

/** The first CAP bytes of `text`, cut at a line; a last line says how many bytes there are and how to get more. */
function cap(text: string, more: string): string {
  const enc = new TextEncoder(), b = enc.encode(text);
  if (b.length <= CAP) return text;
  let head = new TextDecoder().decode(b.subarray(0, CAP)).replace(/\ufffd+$/, "");
  const nl = head.lastIndexOf("\n");
  if (nl > CAP / 2) head = head.slice(0, nl + 1);
  return `${head}${head.endsWith("\n") ? "" : "\n"}[cut: ${enc.encode(head).length} of ${b.length} bytes shown; ${more}]`;
}

/** Sections of a markdown text, split at the headings of the highest level present (fenced code is not scanned). */
function sections(t: string): { title: string; text: string }[] {
  const lines = t.split("\n");
  let fence = false, top = 7;
  const heads: { at: number; level: number; title: string }[] = [];
  lines.forEach((l, i) => {
    if (/^\s*(```|~~~)/.test(l)) { fence = !fence; return; }
    const h = !fence && /^(#{1,6})\s+(.+?)\s*$/.exec(l);
    if (h) { heads.push({ at: i, level: h[1].length, title: h[2] }); top = Math.min(top, h[1].length); }
  });
  const cuts = heads.filter((h) => h.level === top);
  return cuts.map((h, k) => ({ title: h.title, text: lines.slice(h.at, cuts[k + 1]?.at ?? lines.length).join("\n") }));
}

/** The topic list of a repository's wiki, as text (capped). */
export async function structure(repo: string): Promise<string> {
  const r = repoOf(repo);
  return cap(await call("read_wiki_structure", { repoName: r }), `ask() answers questions, contents(repo, "<topic>") returns one page`);
}

/** The wiki text of a repository, or only the sections whose heading contains `topic` (case does not matter). Capped. */
export async function contents(repo: string, topic?: string): Promise<string> {
  const r = repoOf(repo);
  if (topic !== undefined && (typeof topic !== "string" || topic.length > MAX_TOPIC || /[\x00-\x1f]/.test(topic))) throw fail(0, `topic is one line of at most ${MAX_TOPIC} characters`);
  const text = await call("read_wiki_contents", { repoName: r });
  const more = `contents(repo, "<topic>") returns one section; structure(repo) lists the topics`;
  const want = (topic ?? "").trim().toLowerCase();
  if (!want) return cap(text, more);
  const all = sections(text), hit = all.filter((s) => s.title.toLowerCase().includes(want));
  if (!hit.length) throw fail(0, `no section matches ${JSON.stringify(topic)}; sections: ${all.slice(0, 40).map((s) => s.title.replace(/^Page:\s*/, "")).join(" | ") || "(no headings)"}`);
  return cap(hit.map((s) => s.text).join("\n\n"), more);
}

/** An answer of DeepWiki about a public repository. The question leaves the machine: text that looks like a secret, a local path or an e-mail address is refused. */
export async function ask(repo: string, question: string): Promise<string> {
  const r = repoOf(repo), q = String(question ?? "").trim();
  if (!q) throw fail(0, "question is empty");
  if (q.length > MAX_QUESTION) throw fail(0, `question is longer than ${MAX_QUESTION} characters`);
  const bad = leaks(q);
  if (bad) throw fail(0, `the question looks like it holds ${bad}; nothing was sent (a question leaves your machine)`);
  return cap(await call("ask_wiki_question", { repoName: r, question: q }), "ask a narrower question for the rest");
}
