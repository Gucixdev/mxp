// Tests of widget.js without a browser: the history view and the tools list (own tools and adapters with their switches),
// rendered against a fake DOM and canned answers of the codemode server.
// Run: deno test --no-config crates/adapters/MAIN/codemode/widget.test.ts
// The fake DOM throws on innerHTML, outerHTML, insertAdjacentHTML and srcdoc, so a widget that used them would fail here.

// No imports: the sandbox has no network, so the asserts are written here.
function assert(c: unknown, m = "assertion failed"): asserts c { if (!c) throw new Error(m); }
function assertEquals(a: unknown, b: unknown) { const x = JSON.stringify(a), y = JSON.stringify(b); if (x !== y) throw new Error(`expected ${y}, got ${x}`); }
function assertStringIncludes(s: string, t: string) { if (!s.includes(t)) throw new Error(`${JSON.stringify(s.slice(0, 300))} does not include ${JSON.stringify(t)}`); }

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
  replaceWith(n: El) { const p = this.parent!; const i = p.children.indexOf(this); p.children[i] = n; (n as { parent: El | null }).parent = p; }
  remove() { const p = this.parent; if (p) p.children = p.children.filter((c) => c !== this); }
  select() {}
  all(): El[] { const o: El[] = [this]; for (const c of this.children) if (c instanceof El) o.push(...c.all()); return o; }
}
function makeEl(tag: string) { return new Proxy(new El(tag), { set(t, k, v) { (t as unknown as Record<string, unknown>)[k as string] = v; return true; } }); }

type Call = { tool: string; args: Record<string, unknown> };
const HOSTILE = "<img src=x onerror=alert(1)>";
const LONG = "x".repeat(300);
const CMD1 = "git log --oneline\necho " + HOSTILE + "\necho " + LONG;
const entry = (o: Record<string, unknown>) => ({ ts: 1798127370, lang: "bash", cwd: "/work", exit: 0, ms: 12, snippet: null, cmd: "ls", ...o });
const PAGE1 = JSON.stringify({ entries: [entry({ cmd: CMD1, cwd: "/w/" + HOSTILE }), entry({ exit: 2, snippet: "deploy", cmd: "make all", partial: true, src: "import" }), entry({ exit: null, timed_out: true, cmd: "sleep 999" })], page: 1, limit: 25, next_page: 2, q: "" });
const PAGE2 = JSON.stringify({ entries: [entry({ cmd: "echo older" })], page: 2, limit: 25, next_page: null, q: "" });
const OWN = "context7\tts\tlibrary docs  [net: context7.com]  #docs\nmyjob\tbash\tnightly job " + HOSTILE + "\n";
// the shape of `adapters action=list as=json` (src/main.rs adapter_list): info rows plus tags, then core, off and last_use
const row = (id: string, o: Record<string, unknown> = {}) => ({ id, about: "about " + id, kind: "http", hosts: ["api.example.com"], keys: ["KEY_" + id.toUpperCase()], keyed: true, key_set: true, enabled: true, state: "ready", writes: [], uses: [], ...o });
const ADAPTERS = (off: string[]) => JSON.stringify({
  adapters: [
    row("brave", { enabled: !off.includes("brave"), keyed: !off.includes("brave"), state: off.includes("brave") ? "switched off" : "ready", about: "web search " + HOSTILE }),
    row("notion", { key_set: false, keyed: false, state: "no key", writes: ["create"], keys: ["NOTION_TOKEN"] }),
    row("ddg", { hosts: [], keys: [] }),
    row("websearch", { uses: ["brave", "ddg"], keys: [] }),
  ],
  core: ["core", "list"], off, last_use: { brave: 1798127370, "tool:myjob": 1798127000 },
});

function mount(arg: string, handler: (c: Call) => string | Error, clip?: { writeText: (t: string) => Promise<void> }) {
  const calls: Call[] = [];
  const root = makeEl("div");
  const doc = {
    createElement: (t: string) => { const e = makeEl(t); if (t === "canvas") (e as unknown as Record<string, unknown>).getContext = () => ({ fillStyle: "#888" }); return e; },
    createElementNS: (_n: string, t: string) => Object.assign(makeEl(t), { setAttribute() {} }),
    documentElement: {}, createRange: () => ({ selectNodeContents() {} }), execCommand: () => false,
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
  const test: { CM?: Record<string, any> } = {};
  const getComputedStyle = () => ({ getPropertyValue: () => "#888" });
  const sel = { removeAllRanges() {}, addRange() {} };
  new Function("root", "own", "document", "__test", "getComputedStyle", "navigator", "getSelection", SRC)(root, own, doc, test, getComputedStyle, { clipboard: clip }, () => sel);
  return { root: root as unknown as El, calls, test: test.CM! };
}
const tick = (ms = 30) => new Promise((r) => setTimeout(r, ms));
const click = (e: El) => (e as unknown as { onclick: (ev: unknown) => void }).onclick({ stopPropagation() {} });
const byText = (m: { root: El }, t: string, tag?: string) => m.root.all().find((e) => (!tag || e.tag === tag) && e.textContent === t);
const rowButton = (m: { root: El }) => m.root.all().find((e) => e.tag === "button" && e.textContent.startsWith("20"))!;
const cardIds = (m: { root: El }) => m.root.all().filter((e) => e.dataset.type).map((e) => e.dataset.id);

// a touch target is at least 44 px high, and nothing has a fixed width that does not fit a 360 px screen
function assertPhone(root: El) {
  for (const e of root.all()) {
    const css = String((e.style as unknown as { cssText?: string }).cssText ?? "");
    if (["button", "input", "select"].includes(e.tag)) assert(css.includes("min-height:44px"), `${e.tag} "${e.textContent.slice(0, 20)}" has no 44 px touch target: ${css}`);
    for (const m of css.matchAll(/(?:^|;)\s*(min-)?width:(\d+)px/g)) assert(+m[2] <= (m[1] ? 300 : 360), `fixed width ${m[0]} on ${e.tag}`);
  }
}
function assertNoMarkupElements(root: El) { for (const e of root.all()) assert(!["script", "img", "iframe", "a", "svg", "object"].includes(e.tag), "element " + e.tag); }

Deno.test("history: newest first, whole command in an expandable row, shown as text only", async () => {
  const m = mount("history", (c) => (c.tool === "stats" ? PAGE1 : new Error("unexpected " + c.tool)));
  await tick();
  assertEquals(m.calls[0], { tool: "stats", args: { view: "history", q: "", limit: 25, page: 1, as: "json" } });
  const t = m.root.textContent;
  assertStringIncludes(t, "git log --oneline  (+2 lines)");      // folded: first line and the count of the rest
  assert(!t.includes(LONG), "the long command is not shown before the row is opened");
  assertStringIncludes(t, "exit 2"); assertStringIncludes(t, "deploy"); assertStringIncludes(t, "first line only"); assertStringIncludes(t, "timeout");
  assertStringIncludes(t, "/w/" + HOSTILE);                       // hostile folder name, as text
  click(rowButton(m));                                            // open the first row: the whole command, not cut
  const pre = m.root.all().find((e) => e.tag === "pre")!; assert(pre, "an opened row has a pre");
  assertEquals(pre.textContent, CMD1);
  assertStringIncludes(m.root.textContent, CMD1.length + " characters");
  assertNoMarkupElements(m.root);
  assertPhone(m.root);
  assert(/^\d{4}-\d\d-\d\d \d\d:\d\d$/.test(m.test.stamp(1798127370)));
});

Deno.test("history: copy puts the whole command on the clipboard, and says so when the frame blocks it", async () => {
  let got = "";
  const m = mount("history", () => PAGE1, { writeText: (t: string) => { got = t; return Promise.resolve(); } });
  await tick();
  click(rowButton(m));
  click(byText(m, "copy", "button")!); await tick();
  assertEquals(got, CMD1);
  assertStringIncludes(m.root.textContent, "copied");
  const blocked = mount("history", () => PAGE1, { writeText: () => Promise.reject(new Error("denied")) });
  await tick();
  click(rowButton(blocked));
  click(byText(blocked, "copy", "button")!); await tick();
  assertStringIncludes(blocked.root.textContent, "copy is blocked in this frame");
});

Deno.test("history: search goes to the server after a pause, pages go older and newer, errors are shown", async () => {
  const m = mount("history|git", (c) => (c.args.page === 2 ? PAGE2 : PAGE1));
  await tick();
  assertEquals(m.calls[0].args.q, "git");                          // #w-codemode/history|git opens the search
  assertStringIncludes(m.root.textContent, "matching \"git\"");
  assert(!byText(m, "newer", "button"), "no newer button on page 1");
  click(byText(m, "older", "button")!); await tick();
  assertEquals(m.calls.at(-1)!.args.page, 2); assertEquals(m.calls.at(-1)!.args.q, "git");
  assertStringIncludes(m.root.textContent, "echo older");
  assert(byText(m, "newer", "button") && !byText(m, "older", "button"), "page 2 is the last");
  const box = m.root.all().find((e) => e.tag === "input")! as unknown as { value: string; oninput: () => void };
  box.value = "/make.*/"; box.oninput(); box.oninput(); await tick(380);
  const asked = m.calls.filter((c) => c.args.q === "/make.*/");
  assertEquals(asked.length, 1);                                     // two keystrokes, one call
  assertEquals(asked[0].args.page, 1);                               // a new search starts at page 1
  assertPhone(m.root);
  // an older build answers text, a failing server answers an error
  const old = mount("history", () => "unknown view history"); await tick();
  assertStringIncludes(old.root.textContent, "does not know the history view");
  const bad = mount("history", () => new Error("codemode is down")); await tick();
  assertStringIncludes(bad.root.textContent, "codemode is down");
  const none = mount("history", () => JSON.stringify({ entries: [], page: 1, limit: 25, next_page: null, q: "" })); await tick();
  assertStringIncludes(none.root.textContent, "no bash command has run through codemode yet");
});

Deno.test("tools: own tools and adapters in one list, with state, keys by name only and last use", async () => {
  const m = mount("tools", (c) => (c.tool === "tool" ? OWN : c.tool === "adapters" ? ADAPTERS([]) : new Error("unexpected " + c.tool)));
  await tick();
  const cards = m.root.all().filter((e) => e.dataset.type);
  assertEquals(cards.map((e) => e.dataset.type + ":" + e.dataset.id), ["tool:context7", "tool:myjob", "adapter:brave", "adapter:notion", "adapter:ddg", "adapter:websearch"]);
  const text = (id: string) => cards.find((e) => e.dataset.id === id)!.textContent;
  assertStringIncludes(text("context7"), "network: context7.com");
  assertStringIncludes(text("brave"), "keys: KEY_BRAVE: set");
  assertStringIncludes(text("notion"), "keys: NOTION_TOKEN: not set");
  assertStringIncludes(text("notion"), "no key");                    // on, but without its key
  assert(!text("notion").includes("switched off"), "no key is not the same as switched off");
  assertStringIncludes(text("ddg"), "no key needed"); assertStringIncludes(text("ddg"), "no network");
  assertStringIncludes(text("myjob"), "nightly job " + HOSTILE);   // hostile text stays text
  assertStringIncludes(text("brave"), "last run that named it: 2026-"); assertStringIncludes(text("ddg"), "not used yet");
  assertStringIncludes(m.root.textContent, "6 of 6 shown; 6 on, 0 switched off by you, 1 on but without a key");
  assertNoMarkupElements(m.root);
  assertPhone(m.root);
  assertEquals(m.calls.map((c) => c.tool + ":" + c.args.action).sort(), ["adapters:list", "tool:list"]);
  assertEquals(m.calls.find((c) => c.tool === "adapters")!.args.as, "json");
});

Deno.test("tools: a switch writes through the same call path, an off row is greyed, and the filters work", async () => {
  let off: string[] = [];
  const m = mount("tools", (c) => {
    if (c.tool === "tool" && c.args.action === "set") { off = c.args.enabled ? off.filter((x) => x !== "tool:" + c.args.name) : [...off, "tool:" + c.args.name]; return "ok"; }
    if (c.tool === "adapters" && c.args.action === "set") { off = c.args.enabled ? off.filter((x) => x !== c.args.id) : [...off, String(c.args.id)]; return "ok"; }
    return c.tool === "tool" ? OWN : ADAPTERS(off);
  });
  await tick();
  const card = (id: string) => m.root.all().find((e) => e.dataset.id === id)!;
  const sw = (id: string) => card(id).all().find((e) => e.tag === "button")! as unknown as El & { role: string; ["aria-checked"]: string };
  assertEquals(sw("brave").role, "switch"); assertEquals(sw("brave")["aria-checked"], "true"); assertEquals(sw("brave").textContent, "on");
  click(sw("brave")); await tick();
  assertEquals(m.calls.filter((c) => c.args.action === "set"), [{ tool: "adapters", args: { action: "set", id: "brave", enabled: false } }]);
  assertEquals(sw("brave").textContent, "off"); assertEquals(sw("brave")["aria-checked"], "false");
  assertStringIncludes(card("brave").textContent, "switched off by you");
  const css = (id: string) => (card(id).style as unknown as { cssText: string }).cssText;
  assertStringIncludes(css("brave"), "opacity:0.5"); assertStringIncludes(css("brave"), "grayscale(1)");   // greyed
  assertStringIncludes(css("ddg"), "opacity:1");
  assertStringIncludes(card("websearch").textContent, "uses brave (off), ddg: it runs without what is off");
  assertStringIncludes(m.root.textContent, "5 on, 1 switched off by you, 1 on but without a key");
  // an own tool: tool action=set, by its name
  click(sw("myjob")); await tick();
  assertEquals(m.calls.filter((c) => c.args.action === "set").at(-1), { tool: "tool", args: { action: "set", name: "myjob", enabled: false } });
  assertStringIncludes(card("myjob").textContent, "switched off by you");
  click(sw("myjob")); await tick();
  assertEquals(m.calls.filter((c) => c.args.action === "set").at(-1)!.args.enabled, true);
  // filters: kind and words
  const kind = m.root.all().find((e) => e.tag === "select")! as unknown as { value: string; onchange: () => void };
  kind.value = "off"; kind.onchange();
  assertEquals(cardIds(m), ["brave"]);
  kind.value = "nokey"; kind.onchange();
  assertEquals(cardIds(m), ["notion"]);
  kind.value = "adapter"; kind.onchange();
  const q = m.root.all().find((e) => e.tag === "input")! as unknown as { value: string; oninput: () => void };
  q.value = "notion"; q.oninput(); await tick(260);
  assertEquals(cardIds(m), ["notion"]);
  assertPhone(m.root);
});

Deno.test("tools: core has a switch that cannot be pressed; an old build still lists the own tools", async () => {
  const withCore = JSON.parse(ADAPTERS([])); withCore.adapters.push(row("core", { keys: [], hosts: [] }));
  const m = mount("tools", (c) => (c.tool === "tool" ? OWN : JSON.stringify(withCore)));
  await tick();
  const b = m.root.all().find((e) => e.dataset.id === "core")!.all().find((e) => e.tag === "button")! as unknown as { disabled: boolean; onclick: unknown; textContent: string };
  assertEquals([b.disabled, b.onclick, b.textContent], [true, null, "always on"]);
  // a codemode build from before the switches: the adapters call fails, the own tools are still there
  const old = mount("tools", (c) => (c.tool === "tool" ? OWN : new Error("unknown tool adapters")));
  await tick();
  assertStringIncludes(old.root.textContent, "adapters are not listed: unknown tool adapters");
  assertEquals(cardIds(old), ["context7", "myjob"]);
  // clicking an own tool reads its code and its history
  click(old.root.all().find((e) => e.dataset.id === "context7")!); await tick();
  assertEquals(old.calls.filter((c) => c.args.action === "get" || c.args.action === "history").map((c) => c.args.name), ["context7", "context7"]);
  // a write that fails is shown
  const bad = mount("tools", (c) => (c.tool === "adapters" && c.args.action === "set" ? new Error("write refused") : c.tool === "tool" ? OWN : ADAPTERS([])));
  await tick();
  click(bad.root.all().find((e) => e.dataset.id === "ddg")!.all().find((e) => e.tag === "button")!); await tick();
  assertStringIncludes(bad.root.textContent, "write refused");
  const empty = mount("tools", (c) => (c.tool === "tool" ? "no own tools" : JSON.stringify({ adapters: [], core: [], off: [], last_use: {} }))); await tick();
  assertStringIncludes(empty.root.textContent, "no own tools and no adapters yet");
});
