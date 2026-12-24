// Tests of widget.js without a browser: the overview, browse and recent tabs of the mem0 widget, rendered against a fake DOM and a
// small fake mem0 server that answers get_all, search and history in the pretty-printed JSON of the real one.
// Run: deno test --no-check --allow-all crates/adapters/MAIN/mem0/widget.test.ts
// The fake DOM throws on innerHTML, outerHTML, insertAdjacentHTML and srcdoc, so a widget that used them would fail here.

// No imports: the sandbox has no network, so the asserts are written here.
function assert(c: unknown, m = "assertion failed"): asserts c { if (!c) throw new Error(m); }
function assertEquals(a: unknown, b: unknown) { const x = JSON.stringify(a), y = JSON.stringify(b); if (x !== y) throw new Error(`expected ${y}, got ${x}`); }
function assertStringIncludes(s: string, t: string) { if (!s.includes(t)) throw new Error(`${JSON.stringify(s.slice(0, 400))} does not include ${JSON.stringify(t)}`); }

const SRC = Deno.readTextFileSync(new URL("./widget.js", import.meta.url));

class Txt { nodeType = 3; parent: El | null = null; constructor(public data: string) {} get textContent() { return this.data; } }
class El {
  nodeType = 1; children: (El | Txt)[] = []; style: Record<string, string> = {}; className = ""; dataset: Record<string, string> = {}; parent: El | null = null;
  constructor(public tag: string) {}
  append(...k: (El | Txt | string)[]) { for (const x of k) { const n = typeof x === "string" ? new Txt(x) : x; (n as { parent: El | null }).parent = this; this.children.push(n); } }
  get textContent(): string { return this.children.map((c) => c.textContent).join(""); }
  set textContent(v: string) { this.children = v === "" ? [] : [new Txt(String(v))]; }
  set innerHTML(_v: string) { throw new Error("innerHTML used"); }
  set outerHTML(_v: string) { throw new Error("outerHTML used"); }
  set srcdoc(_v: string) { throw new Error("srcdoc used"); }
  insertAdjacentHTML() { throw new Error("insertAdjacentHTML used"); }
  remove() { const p = this.parent; if (p) p.children = p.children.filter((c) => c !== this); }
  all(): El[] { const o: El[] = [this]; for (const c of this.children) if (c instanceof El) o.push(...c.all()); return o; }
}
function makeEl(tag: string) { return new Proxy(new El(tag), { set(t, k, v) { (t as unknown as Record<string, unknown>)[k as string] = v; return true; } }); }

type Call = { tool: string; args: Record<string, any> };
const HOSTILE = "<img src=x onerror=alert(1)>";
// secrets built at run time, so that no secret-shaped literal is in the source
const TOKEN = ["glpat-", "x7Q2", "k9Zp", "A1b2C3d4"].join("");
const LONGKEY = ["Zx9", "Qm4", "Lp7", "Tr2", "Vb8", "Nc5", "Hd3", "Jf6", "Ks1", "Wg0", "Ye"].join("");   // 35 characters, letters and digits
const PEM = ["-----BEGIN RSA PRI", "VATE KEY-----"].join(""), PEM_END = ["-----END RSA PRI", "VATE KEY-----"].join("");
const PW = ["pass", "word"].join(""), KEYNAME = ["api", "_key"].join("");
const NOW = 1798127370;
const id = (n: number) => n.toString(16).padStart(32, "a");
type Mem = { id: string; memory: string; metadata: Record<string, any>; created_at: number; updated_at: number; agent_id?: string; user_id?: string };
const MEMS: Mem[] = [
  { id: id(1), memory: "Alice lives in Warsaw", metadata: {}, created_at: NOW - 5000, updated_at: NOW - 100, agent_id: "mxp-dev", user_id: "me" },
  { id: id(2), memory: "cargo build in codemode died after 500 s; run it in the background", metadata: { kind: "experience", trigger: "cargo lock timeout", seen: 3, evidence: "log line 12" }, created_at: NOW - 4000, updated_at: NOW - 300, agent_id: "mxp-dev", user_id: "me" },
  { id: id(3), memory: "Second experience: ssh agent not running", metadata: { kind: "experience", trigger: "ssh agent", seen: 1 }, created_at: NOW - 3000, updated_at: NOW - 3000, agent_id: "mxp-dev" },
  { id: id(4), memory: "Never push without asking.\nSecond line of the rule.", metadata: { kind: "note", name: "user-rule-push", description: "push rule" }, created_at: NOW - 2000, updated_at: NOW - 2000, agent_id: "mxp-dev" },
  { id: id(5), memory: HOSTILE + " as a fact", metadata: { name: HOSTILE, trigger: HOSTILE }, created_at: NOW - 1000, updated_at: NOW - 1000, agent_id: "other" },
  { id: id(6), memory: "deploy used token=" + TOKEN + " and the key " + LONGKEY + " once", metadata: { kind: "experience", trigger: "deploy " + LONGKEY, seen: 2, evidence: PW + ": hunter22-secret" }, created_at: NOW - 900, updated_at: NOW - 50, agent_id: "mxp-dev", user_id: "me" },
  { id: id(7), memory: "Bob likes tea", metadata: {}, created_at: NOW - 800, updated_at: NOW - 800, user_id: "me" },
];
const brief = (m: Mem) => ({ id: m.id, memory: m.memory.split("\n")[0].slice(0, 140), ...Object.fromEntries(["kind", "name", "description", "trigger", "seen"].filter((k) => k in m.metadata).map((k) => [k, m.metadata[k]])) });
const full = (m: Mem, score?: number) => ({ ...m, ...(score ? { score } : {}) });
const pretty = (o: unknown) => JSON.stringify(o, null, 2);
const HISTORY = (mid: string) => {
  const m = MEMS.find((x) => x.id === mid); if (!m) return new Error("no history for " + mid);
  const h: Record<string, unknown>[] = [{ id: 1, memory_id: mid, old_memory: null, new_memory: m.memory, event: "ADD", created_at: m.created_at, is_deleted: false, actor_id: "mxp-dev" }];
  if (m.updated_at > m.created_at) h.push({ id: 2, memory_id: mid, old_memory: "older " + m.memory, new_memory: m.memory, event: "UPDATE", created_at: m.updated_at, is_deleted: false, actor_id: null });
  return pretty({ history: h });
};
function server(c: Call): string | Error {
  const a = c.args;
  if (c.tool === "history") return HISTORY(a.memory_id);
  if (c.tool !== "get_all" && c.tool !== "search") return new Error("unexpected tool " + c.tool);
  let rows = MEMS.filter((m) => (!a.agent_id || m.agent_id === a.agent_id) && (!a.user_id || m.user_id === a.user_id) && (!a.kind || m.metadata.kind === a.kind));
  if (c.tool === "search") rows = rows.filter((m) => a.query.split(" ").some((w: string) => (m.memory + " " + (m.metadata.trigger || "")).toLowerCase().includes(w.toLowerCase())));
  if (a.order === "seen") rows = rows.slice().sort((x, y) => (y.metadata.seen || 0) - (x.metadata.seen || 0) || y.updated_at - x.updated_at);
  else rows = rows.slice().sort((x, y) => y.updated_at - x.updated_at);
  rows = rows.slice(0, a.top_k ?? 20);
  return pretty({ results: rows.map((m) => (a.brief ? brief(m) : full(m, c.tool === "search" ? 0.5 : undefined))) });
}

function mount(arg: string, handler: (c: Call) => string | Error = server) {
  const calls: Call[] = [];
  const root = makeEl("div");
  const doc = {
    createElement: (t: string) => { const e = makeEl(t); if (t === "input") (e as unknown as Record<string, unknown>).value = ""; return e; },
    documentElement: {},
  };
  const own = {
    arg,
    call: (tool: string, args: Record<string, unknown>) => {
      calls.push({ tool, args });
      const a = handler({ tool, args });
      return Promise.resolve(a instanceof Error ? { text: a.message, isError: true } : { text: a, isError: false });
    },
    on: () => {},
  };
  const test: { M0?: Record<string, any> } = {};
  new Function("root", "own", "document", "__test", "getComputedStyle", SRC)(root, own, doc, test, () => ({ getPropertyValue: () => "#888" }));
  return { root: root as unknown as El, calls, test: test.M0! };
}
const tick = (ms = 40) => new Promise((r) => setTimeout(r, ms));
const click = (e: El) => (e as unknown as { onclick: (ev: unknown) => void }).onclick({ stopPropagation() {} });
const byText = (m: { root: El }, t: string, tag?: string) => m.root.all().find((e) => (!tag || e.tag === tag) && e.textContent === t);
const rows = (m: { root: El }) => m.root.all().filter((e) => e.tag === "button" && e.dataset.id);
const cssOf = (e: El) => String((e.style as unknown as { cssText?: string }).cssText ?? "");

// a touch target is at least 44 px high, and nothing has a fixed width that does not fit a 360 px screen
function assertPhone(root: El) {
  for (const e of root.all()) {
    const css = cssOf(e);
    if (["button", "input", "select"].includes(e.tag)) assert(css.includes("min-height:44px"), `${e.tag} "${e.textContent.slice(0, 20)}" has no 44 px touch target: ${css}`);
    for (const m of css.matchAll(/(?:^|;)\s*(min-)?width:(\d+)px/g)) assert(+m[2] <= (m[1] ? 300 : 360), `fixed width ${m[0]} on ${e.tag}`);
  }
}
function assertNoMarkupElements(root: El) { for (const e of root.all()) assert(!["script", "img", "iframe", "a", "svg", "object"].includes(e.tag), "element " + e.tag); }
// every string an element holds anywhere (text, value, title, placeholder, class, style, data-*): where a secret must not be
function everything(root: El): string {
  const o: string[] = [];
  for (const e of root.all()) {
    o.push(e.textContent);
    for (const [k, v] of Object.entries(e)) if (typeof v === "string") o.push(k + "=" + v);
    o.push(cssOf(e), ...Object.values(e.dataset));
  }
  return o.join("\n");
}
function assertReadOnly(calls: Call[]) { for (const c of calls) assert(["get_all", "search", "history"].includes(c.tool), "a write or unknown tool was called: " + c.tool); }
const inputs = (m: { root: El }) => m.root.all().filter((e) => e.tag === "input") as unknown as (El & { value: string; type: string; oninput: () => void; onchange: () => void; onkeydown: (e: unknown) => void })[];
const selects = (m: { root: El }) => m.root.all().filter((e) => e.tag === "select") as unknown as (El & { value: string; onchange: () => void })[];
const searchBox = (m: { root: El }) => inputs(m).find((e) => e.type === "search")!;

Deno.test("overview: counts per id and kind, newest, most repeated experiences; read only, text only", async () => {
  const m = mount("overview");
  await tick();
  const cards = m.root.all().filter((e) => e.dataset.scope);
  assertEquals(cards.map((e) => e.dataset.scope), ["agent_id mxp-dev", "user_id me"]);
  const dev = cards[0], me = cards[1];
  assertEquals(String(dev.all().find((e) => e.dataset.total)!.dataset.total), "5");          // m1 m2 m3 m4 m6
  assertEquals(dev.all().filter((e) => e.dataset.kind).map((e) => e.dataset.kind + ":" + e.textContent), ["fact:fact1", "experience:experience3", "note:note1"]);
  assertEquals(String(me.all().find((e) => e.dataset.total)!.dataset.total), "4");                // m1 m2 m6 m7
  const t = dev.textContent;
  assertStringIncludes(t, "most repeated experiences");
  assert(t.indexOf("seen 3") < t.indexOf("seen 2") && t.indexOf("seen 2") < t.indexOf("seen 1"), "most seen first: " + t);
  assertStringIncludes(t, "cargo lock timeout");
  assert(!t.includes("no experience recorded"), "no empty sentence when experiences exist");
  assertEquals(m.calls.length, 4);                                                           // two calls per id
  assertEquals(m.calls.filter((c) => c.args.order === "seen").every((c) => c.args.kind === "experience" && c.args.brief === true), true);
  assertEquals(m.calls.find((c) => c.args.agent_id === "mxp-dev" && !c.args.order)!.args, { agent_id: "mxp-dev", top_k: 50, brief: true });
  assertReadOnly(m.calls); assertNoMarkupElements(m.root); assertPhone(m.root);
});

Deno.test("overview: an id with nothing, an id the server refuses, no id at all, and an old or unreadable server are said in a sentence", async () => {
  const none = mount("overview|ghost");
  await tick();
  assertStringIncludes(none.root.textContent, "no memories for agent_id ghost: nothing is stored under this id");
  assertStringIncludes(none.root.textContent, "user_id me");                                  // the other id still shows
  const m = mount("overview", () => new Error("unknown tool get_all")); await tick();
  assertStringIncludes(m.root.textContent, "unknown tool get_all");
  const odd = mount("overview", () => "plain text, not json"); await tick();
  assertStringIncludes(odd.root.textContent, "answered something the widget does not read");
  const emptyStore = mount("overview", () => pretty({ results: [] })); await tick();
  assertStringIncludes(emptyStore.root.textContent, "no memories for agent_id mxp-dev");
  assertStringIncludes(emptyStore.root.textContent, "no memories for user_id me");
  const blank = mount("overview"); await tick();
  const [a, u] = inputs(blank); a.value = ""; u.value = ""; a.onchange(); await tick();
  assertStringIncludes(blank.root.textContent, "type at least one agent_id or user_id");
  assertPhone(emptyStore.root); assertPhone(blank.root);
});

Deno.test("mask: tokens, key blocks, key=value secrets and long random strings are replaced, ordinary text and paths are not", () => {
  const { mask } = mount("overview").test;
  assertEquals(mask("plain words and /opt/demo/crates/adapters/mem0/widget.js"), "plain words and /opt/demo/crates/adapters/mem0/widget.js");
  assertEquals(mask("cargo_build_in_codemode_with_a_long_snake_case_name_only"), "cargo_build_in_codemode_with_a_long_snake_case_name_only");
  assert(!mask("use " + TOKEN + " now").includes("x7Q2"), "glpat token");
  assertStringIncludes(mask("use " + TOKEN + " now"), "[masked ");
  assert(!mask("key " + LONGKEY).includes("Qm4"), "long mixed string");
  assert(!mask("Authorization: Bearer abcdefghijklmnop1234").includes("abcdefghijklmnop"), "bearer");
  assert(!mask(PW + ": hunter22-secret").includes("hunter22"), "password value");
  assertStringIncludes(mask(PW + ": hunter22-secret"), PW + ": [masked");
  assert(!mask(KEYNAME + "=abcd1234").includes("abcd1234"), "api_key value");
  assert(!mask(PEM + "\nMIIEabc\n" + PEM_END).includes("MIIE"), "private key");
  const jwt = ["eyJhbGciOiJIUzI1NiJ9", "JIUzI1NiJ9", "eyJzdWIiOiIxMjM0", "sig_abc-123"].join(".");
  assert(!mask(jwt).includes("eyJzdWIi"), "jwt");
  assert(!mask("a".repeat(8) + "0123456789abcdef0123456789abcdef").includes("0123456789abcdef0123"), "hex");
  assertEquals(mask(null), "");
});

Deno.test("browse: rows with kind, name, trigger, seen and updated; filters; search; a click shows the whole memory and its history", async () => {
  const m = mount("browse");
  await tick();
  assertEquals(m.calls.filter((c) => c.tool === "get_all").map((c) => c.args), [{ agent_id: "mxp-dev", top_k: 15 }, { user_id: "me", top_k: 15 }]);
  const r = rows(m);
  assertEquals(r.map((e) => e.dataset.id), [id(6), id(1), id(2), id(7), id(4), id(3)]);      // merged, m1 and m2 once, newest first
  const exp = r.find((e) => e.dataset.id === id(2))!.textContent;
  for (const w of ["experience", "seen 3", "cargo build in codemode died", "trigger: cargo lock timeout", "updated 2026-"]) assertStringIncludes(exp, w);
  assertStringIncludes(r.find((e) => e.dataset.id === id(4))!.textContent, "user-rule-push");
  assertStringIncludes(m.root.textContent, "6 newest. Click a row for the whole memory.");
  assertPhone(m.root);
  // a click: the whole text, every line, the metadata, the history
  click(r.find((e) => e.dataset.id === id(4))!); await tick();
  const det = m.root.all().find((e) => e.dataset.detail === id(4))!;
  assertEquals(det.all().find((e) => e.dataset.part === "text")!.textContent, "Never push without asking.\nSecond line of the rule.");
  assertStringIncludes(det.all().find((e) => e.dataset.part === "meta")!.textContent, "name: user-rule-push");
  assertStringIncludes(det.textContent, "ADD  by mxp-dev");
  assertEquals(m.calls.at(-1), { tool: "history", args: { memory_id: id(4) } });
  assert(!m.root.textContent.includes(id(4)), "the full id is not drawn, only its first 8 characters");
  click(rows(m).find((e) => e.dataset.id === id(4))!);                                       // second click folds it
  assert(!m.root.all().some((e) => e.dataset.detail), "folded");
  // filter by kind goes to the server
  const [kind, scope] = selects(m);
  kind.value = "experience"; kind.onchange(); await tick();
  assertEquals(m.calls.filter((c) => c.tool === "get_all").slice(-2).map((c) => c.args), [{ agent_id: "mxp-dev", top_k: 15, kind: "experience" }, { user_id: "me", top_k: 15, kind: "experience" }]);
  assertEquals(rows(m).map((e) => e.dataset.id), [id(6), id(2), id(3)]);
  kind.value = "all"; kind.onchange(); await tick();
  scope.value = "nothing like an id"; scope.onchange(); await tick();                         // nothing picked: a sentence, no crash
  assertStringIncludes(m.root.textContent, "type at least one agent_id or user_id");
  scope.value = "agent_id mxp-dev"; scope.onchange(); await tick();
  assertEquals(rows(m).map((e) => e.dataset.id), [id(6), id(1), id(2), id(4), id(3)]);
  assertEquals(m.calls.filter((c) => c.tool === "get_all").at(-1)!.args, { agent_id: "mxp-dev", top_k: 15 });
  assertReadOnly(m.calls); assertNoMarkupElements(m.root);
  // search: two keystrokes, one call, best score first, the trigger is searched too
  const q = searchBox(m);
  q.value = "ssh"; q.oninput(); q.oninput(); await tick(380);
  const searches = m.calls.filter((c) => c.tool === "search");
  assertEquals(searches.length, 1);                                                          // the scope is agent_id mxp-dev
  assertEquals(searches[0].args, { agent_id: "mxp-dev", top_k: 15, query: "ssh" });
  assertEquals(rows(m).map((e) => e.dataset.id), [id(3)]);
  assertStringIncludes(m.root.textContent, "1 found for \"ssh\"");
  assertStringIncludes(rows(m)[0].textContent, "score 0.5");
  q.value = "zzzz"; q.oninput(); await tick(380);
  assertStringIncludes(m.root.textContent, "no memory matches \"zzzz\"");
});

Deno.test("browse: #w-mem0/browse|WORDS starts a search; show more asks for a bigger top_k and stops when the list is complete", async () => {
  const m = mount("browse|cargo");
  await tick();
  assertEquals(m.calls[0].tool, "search"); assertEquals(m.calls[0].args.query, "cargo");
  assertEquals(searchBox(m).value, "cargo");
  // 20 memories: the first page is full, so "show more" appears
  const many: Mem[] = Array.from({ length: 20 }, (_, i) => ({ id: id(100 + i), memory: "memory " + i, metadata: {}, created_at: NOW - i, updated_at: NOW - i, agent_id: "mxp-dev" }));
  const big = mount("browse", (c) => (c.tool === "get_all" ? pretty({ results: c.args.agent_id ? many.slice(0, c.args.top_k).map((x) => full(x)) : [] }) : new Error("unexpected")));
  await tick();
  assertEquals(rows(big).length, 15);
  click(byText(big, "show more", "button")!); await tick();
  assertEquals(big.calls.at(-2)!.args.top_k, 30); assertEquals(rows(big).length, 20);
  assert(!byText(big, "show more", "button"), "the list is complete: no button");
  assertPhone(big.root);
});

Deno.test("browse: an answer cut by the gateway keeps the whole entries before the cut and says so", async () => {
  const text = pretty({ results: MEMS.slice(0, 4).map((x) => full(x)) });
  const at = text.indexOf(id(3)) + 20;                                                         // inside the third entry
  const cutText = text.slice(0, at) + "\n[cut: " + at + " of " + text.length + " bytes shown; full text in /state/blobs/x.txt]";
  const m = mount("browse", (c) => (c.tool === "get_all" && c.args.agent_id ? cutText : c.tool === "get_all" ? pretty({ results: [] }) : server(c)));
  await tick();
  assertEquals(rows(m).length, 2);
  assertStringIncludes(m.root.textContent, "The answer was cut at 24 KiB");
  assert(!m.root.textContent.includes("/state/blobs"), "the path of the cut file is not drawn");
  const { parseJson } = m.test;
  assertEquals(parseJson(text).cut, false);
  assertEquals(parseJson(cutText).j.results.length, 2);
  let failed = ""; try { parseJson("{ broken"); } catch (e) { failed = (e as Error).message; }
  assertStringIncludes(failed, "does not read");
});

Deno.test("secrets: nothing that looks like a token is drawn anywhere, in a row, in the whole memory, in its metadata or its history", async () => {
  const m = mount("browse");
  await tick();
  const row6 = rows(m).find((e) => e.dataset.id === id(6))!;
  assertStringIncludes(row6.textContent, "[masked ");
  click(row6); await tick();
  const det = m.root.all().find((e) => e.dataset.detail === id(6))!;
  assertStringIncludes(det.all().find((e) => e.dataset.part === "text")!.textContent, "token=[masked");
  assertStringIncludes(det.all().find((e) => e.dataset.part === "meta")!.textContent, "evidence: " + PW + ": [masked");
  const page = everything(m.root);
  for (const s of [TOKEN, "x7Q2", LONGKEY, "Qm4", "hunter22"]) assert(!page.includes(s), "secret part on the page: " + s);
  assert(!m.root.textContent.includes(id(6)), "the 32 character id is not drawn");        // it is only in a data attribute, never as text
  assertNoMarkupElements(m.root); assertPhone(m.root);
  // overview and recent too
  for (const arg of ["overview", "recent"]) {
    const x = mount(arg); await tick(80);
    const p = everything(x.root);
    for (const s of [TOKEN, LONGKEY, "hunter22"]) assert(!p.includes(s), arg + " shows " + s);
  }
});

Deno.test("hostile text stays text: no element is made from a memory, a name or a trigger", async () => {
  const m = mount("browse", (c) => (c.tool === "get_all" ? pretty({ results: [full(MEMS[4])] }) : server(c)));
  await tick();
  assertStringIncludes(m.root.textContent, HOSTILE);
  click(rows(m)[0]); await tick();
  assertStringIncludes(m.root.all().find((e) => e.dataset.part === "text")!.textContent, HOSTILE);
  assertNoMarkupElements(m.root); assertPhone(m.root);
});

Deno.test("recent: adds and updates of the newest memories as one feed, deletes are said not to be listed", async () => {
  const m = mount("recent");
  await tick(80);
  const ev = m.root.all().filter((e) => e.dataset.event);
  assert(ev.length >= 6, "events: " + ev.length);
  assertEquals(ev.map((e) => e.dataset.event).filter((x) => x === "DELETE").length, 0);
  assert(ev.some((e) => e.dataset.event === "ADD") && ev.some((e) => e.dataset.event === "UPDATE"), "both kinds");
  const upd = ev.find((e) => e.dataset.event === "UPDATE")!;
  assertStringIncludes(upd.textContent, "was: older");
  assertStringIncludes(m.root.textContent, "Deletes are not listed: the server has no tool that lists changes across memories");
  // newest first: the feed is sorted by time
  const times = ev.map((e) => e.children[0].textContent.slice(0, 16));
  assertEquals(times, times.slice().sort().reverse());
  // at most 10 history calls, all reads
  assert(m.calls.filter((c) => c.tool === "history").length <= 10, "history calls capped");
  assertReadOnly(m.calls); assertNoMarkupElements(m.root); assertPhone(m.root);
  const none = mount("recent", () => pretty({ results: [] })); await tick();
  assertStringIncludes(none.root.textContent, "no memories for these ids");
  const bad = mount("recent", () => new Error("mem0 is down")); await tick();
  assertStringIncludes(bad.root.textContent, "mem0 is down");
  const nohist = mount("recent", (c) => (c.tool === "history" ? new Error("no history for x") : server(c))); await tick(80);
  assertStringIncludes(nohist.root.textContent, "no history rows for these memories");
});

Deno.test("tabs: three views, the scope bar re-reads, and a 360 px layout has no fixed width", async () => {
  const m = mount("browse");
  await tick();
  const nav = m.root.all().find((e) => (e as unknown as { id?: string }).id === "nav")!;
  assertEquals(nav.children.map((b) => b.textContent), ["overview", "browse", "recent"]);
  click(nav.children[0] as El); await tick();
  assertStringIncludes(m.root.textContent, "most repeated experiences");
  click(nav.children[2] as El); await tick(80);
  assertStringIncludes(m.root.textContent, "Changes of the newest");
  const [a] = inputs(m); a.value = "other"; a.onchange(); await tick(80);
  assert(m.calls.some((c) => c.tool === "get_all" && c.args.agent_id === "other"), "the new id is read");
  assertStringIncludes(m.root.textContent, "read only");
  assertEquals(m.test.stamp(null), "never");
  assert(/^\d{4}-\d\d-\d\d \d\d:\d\d$/.test(m.test.stamp(NOW)));
  assertPhone(m.root); assertReadOnly(m.calls);
});
