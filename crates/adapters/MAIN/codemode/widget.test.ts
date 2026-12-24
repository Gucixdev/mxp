// Tests of widget.js without a browser: the history view and the connectors list (adapters and own tools with their switches and
// key fields), rendered against a fake DOM and canned answers of the codemode server.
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
const row = (id: string, o: Record<string, unknown> = {}) => {
  const r = { id, about: "about " + id, kind: "http", hosts: ["api.example.com"], keys: ["KEY_" + id.toUpperCase()], keyed: true, key_set: true, enabled: true, state: "ready", writes: [], uses: [], ...o } as Record<string, any>;
  return { key_state: Object.fromEntries(r.keys.map((k: string) => [k, r.key_set ? "host" : "no"])), ...r };
};
// `here`: key names typed in the dashboard (the server keeps them in its key file; the page only learns that they are set)
const ADAPTERS = (off: string[], here: string[] = []) => JSON.stringify({
  key_file: "/state/keys/keys.env",
  adapters: [
    row("brave", { enabled: !off.includes("brave"), keyed: !off.includes("brave"), state: off.includes("brave") ? "switched off" : "ready", about: "web search " + HOSTILE }),
    row("notion", here.includes("NOTION_TOKEN") ? { keys: ["NOTION_TOKEN"], key_state: { NOTION_TOKEN: "here" }, writes: ["create"] } : { key_set: false, keyed: false, state: "no key", writes: ["create"], keys: ["NOTION_TOKEN"] }),
    row("ddg", { hosts: [], keys: [] }),
    row("websearch", { uses: ["brave", "ddg"], keys: [] }),
  ],
  core: ["core", "list"], off, last_use: { brave: 1798127370, "tool:myjob": 1798127000 },
});

function mount(arg: string, handler: (c: Call) => string | Error, clip?: { writeText: (t: string) => Promise<void> }) {
  const calls: Call[] = [];
  const root = makeEl("div");
  const doc = {
    createElement: (t: string) => { const e = makeEl(t); if (t === "canvas") (e as unknown as Record<string, unknown>).getContext = () => ({ fillStyle: "#888" }); if (t === "input") (e as unknown as Record<string, unknown>).value = ""; return e; },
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
    if (["button", "input", "select", "a"].includes(e.tag)) assert(css.includes("min-height:44px"), `${e.tag} "${e.textContent.slice(0, 20)}" has no 44 px touch target: ${css}`);
    for (const m of css.matchAll(/(?:^|;)\s*(min-)?width:(\d+)px/g)) assert(+m[2] <= (m[1] ? 300 : 360), `fixed width ${m[0]} on ${e.tag}`);
  }
}
// an anchor is allowed only as the Get key link of a key field: https, a new tab, no opener
function assertNoMarkupElements(root: El) {
  for (const e of root.all()) {
    if (e.tag === "a") { const a = e as unknown as { textContent: string; href: string; target: string; rel: string }; assert(a.textContent === "Get key" && /^https:\/\//.test(a.href) && a.target === "_blank" && a.rel === "noopener noreferrer", "an anchor that is not a safe Get key link: " + a.href); continue; }
    assert(!["script", "img", "iframe", "svg", "object"].includes(e.tag), "element " + e.tag);
  }
}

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

Deno.test("connectors: own tools and adapters in one list, with state, keys by name only and last use", async () => {
  const m = mount("connectors", (c) => (c.tool === "tool" ? OWN : c.tool === "adapters" ? ADAPTERS([]) : new Error("unexpected " + c.tool)));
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

Deno.test("connectors: a switch writes through the same call path, an off row is greyed, and the filters work", async () => {
  let off: string[] = [];
  const m = mount("connectors", (c) => {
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

Deno.test("connectors: core has a switch that cannot be pressed; an old build still lists the own tools", async () => {
  const withCore = JSON.parse(ADAPTERS([])); withCore.adapters.push(row("core", { keys: [], hosts: [] }));
  const m = mount("connectors", (c) => (c.tool === "tool" ? OWN : JSON.stringify(withCore)));
  await tick();
  const b = m.root.all().find((e) => e.dataset.id === "core")!.all().find((e) => e.tag === "button")! as unknown as { disabled: boolean; onclick: unknown; textContent: string };
  assertEquals([b.disabled, b.onclick, b.textContent], [true, null, "always on"]);
  // a codemode build from before the switches: the adapters call fails, the own tools are still there
  const old = mount("connectors", (c) => (c.tool === "tool" ? OWN : new Error("unknown tool adapters")));
  await tick();
  assertStringIncludes(old.root.textContent, "adapters are not listed: unknown tool adapters");
  assertEquals(cardIds(old), ["context7", "myjob"]);
  // clicking an own tool reads its code and its history
  click(old.root.all().find((e) => e.dataset.id === "context7")!); await tick();
  assertEquals(old.calls.filter((c) => c.args.action === "get" || c.args.action === "history").map((c) => c.args.name), ["context7", "context7"]);
  // a write that fails is shown
  const bad = mount("connectors", (c) => (c.tool === "adapters" && c.args.action === "set" ? new Error("write refused") : c.tool === "tool" ? OWN : ADAPTERS([])));
  await tick();
  click(bad.root.all().find((e) => e.dataset.id === "ddg")!.all().find((e) => e.tag === "button")!); await tick();
  assertStringIncludes(bad.root.textContent, "write refused");
  const empty = mount("connectors", (c) => (c.tool === "tool" ? "no own tools" : JSON.stringify({ adapters: [], core: [], off: [], last_use: {} }))); await tick();
  assertStringIncludes(empty.root.textContent, "no own tools and no adapters yet");
});

// ---- connectors: the tab is called connectors (tools still opens it), and keys are typed into it ----
// a token built at run time, so that no secret-shaped literal is in the source
const TOKEN = ["glpat-", "x7Q2", "k9Zp", "A1b2C3d4"].join("");
// every string an element holds anywhere (text, value, title, placeholder, class, style, data-*): where a typed key must not be
function everything(root: El): string {
  const o: string[] = [];
  for (const e of root.all()) {
    o.push(e.textContent);
    for (const [k, v] of Object.entries(e)) if (typeof v === "string") o.push(k + "=" + v);
    o.push(String((e.style as unknown as { cssText?: string }).cssText ?? ""), ...Object.values(e.dataset));
  }
  return o.join("\n");
}
const field = (m: { root: El }, key: string) => m.root.all().find((e) => e.tag === "input" && (e as unknown as { placeholder?: string }).placeholder === "paste the value of " + key)! as unknown as El & { value: string; type: string; autocomplete: string; onkeydown: (e: unknown) => void };
const btnIn = (e: El, text: string) => e.all().find((x) => x.tag === "button" && x.textContent === text)!;
const cardOf = (m: { root: El }, id: string) => m.root.all().find((e) => e.dataset.id === id)!;

Deno.test("connectors: the tab is named connectors, tools is the old name of the same view, and no markup or fixed width", async () => {
  const handler = (c: Call) => (c.tool === "tool" ? OWN : ADAPTERS([]));
  const m = mount("connectors", handler);
  await tick();
  const nav = m.root.all().find((e) => e.tag === "div" && (e as unknown as { id?: string }).id === "nav")!;
  assertEquals(nav.children.map((b) => b.textContent), ["usage", "snippets", "commands", "history", "connectors"]);
  assertStringIncludes(m.root.textContent, "Connectors: the services your scripts reach as adapters.NAME");
  assertEquals(cardIds(m).length, 6);
  const old = mount("tools|notion", handler);                       // #w-codemode/tools|notion: the old link
  await tick();
  assertEquals(cardIds(old), ["notion"]);
  const q = old.root.all().find((e) => e.tag === "input")! as unknown as { value: string };
  assertEquals(q.value, "notion");
  assertStringIncludes(old.root.textContent, "Connectors: the services");
  assertNoMarkupElements(m.root); assertPhone(m.root);
  // the key note names the file, says it is never shown again and who wins
  assertStringIncludes(m.root.textContent, "/state/keys/keys.env, a file only you can read (mode 0600");
  assertStringIncludes(m.root.textContent, "never shown again");
  assertStringIncludes(m.root.textContent, "An environment variable or ~/.secrets with the same name wins");
});

Deno.test("connectors: a key field per key name, a password field, write only: sent once as `secret`, emptied, shown nowhere", async () => {
  let here: string[] = [];
  const m = mount("connectors", (c) => {
    if (c.tool === "adapters" && c.args.action === "key") { here = [...here, String(c.args.name)]; return `${c.args.name}: stored in the key file of this host (mode 0600, only you can read it); notion use it from the next run`; }
    return c.tool === "tool" ? OWN : ADAPTERS([], here);
  });
  await tick();
  // fields only for adapters with keys; an own tool and a keyless adapter have none
  assertEquals(m.root.all().filter((e) => e.tag === "input" && (e as unknown as { type: string }).type === "password").length, 2);   // brave and notion; ddg and websearch have no keys
  const f = field(m, "NOTION_TOKEN");
  assertEquals([f.type, f.autocomplete], ["password", "off"]);
  assert(!cardOf(m, "ddg").all().some((e) => e.tag === "input") && !cardOf(m, "myjob").all().some((e) => e.tag === "input"), "no field on a keyless adapter or an own tool");
  assertStringIncludes(cardOf(m, "notion").textContent, "not set");
  assert(!f.value && !everything(m.root).includes("value=" + TOKEN), "a field starts empty");
  // an empty field is not sent
  click(btnIn(cardOf(m, "notion"), "save")); await tick();
  assertEquals(m.calls.filter((c) => c.args.action === "key").length, 0);
  assertStringIncludes(m.root.textContent, "type a value for NOTION_TOKEN first");
  // type, save: one call carries the value, in `secret`, with the name
  f.value = "  " + TOKEN + "  "; click(btnIn(cardOf(m, "notion"), "save")); await tick();
  const keyCalls = m.calls.filter((c) => c.args.action === "key");
  assertEquals(keyCalls, [{ tool: "adapters", args: { action: "key", name: "NOTION_TOKEN", secret: TOKEN } }]);   // trimmed
  assertEquals(f.value, "");                                         // the field was emptied before the call
  const carrying = m.calls.filter((c) => JSON.stringify(c).includes(TOKEN));
  assert(carrying.length === 1, "only the key call holds the value");
  assert(!everything(m.root).includes(TOKEN), "the value is on the page nowhere");
  assert(!everything(m.root).includes("x7Q2"), "not even a part of it");
  // the list was read again: the card says set here and offers clear
  assertStringIncludes(cardOf(m, "notion").textContent, "set here");
  assert(btnIn(cardOf(m, "notion"), "clear"), "clear appears for a key set here");
  assertStringIncludes(m.root.textContent, "stored in the key file of this host");
  assert(!btnIn(cardOf(m, "brave"), "clear"), "a key set on the host cannot be cleared here");
  assertStringIncludes(cardOf(m, "brave").textContent, "set on the host");
  // Enter in the field saves too
  const second = ["second", "value", "9"].join("-");
  const f2 = field(m, "KEY_BRAVE"); f2.value = second; f2.onkeydown({ key: "Enter" }); await tick();
  assertEquals(m.calls.filter((c) => c.args.action === "key").at(-1)!.args, { action: "key", name: "KEY_BRAVE", secret: second });
  // clear
  click(btnIn(cardOf(m, "notion"), "clear")); await tick();
  assertEquals(m.calls.filter((c) => c.args.action === "key_clear"), [{ tool: "adapters", args: { action: "key_clear", name: "NOTION_TOKEN" } }]);
  assertNoMarkupElements(m.root); assertPhone(m.root);
});

// `key_url` (src/adapters.rs): per key name, the page where a person creates that key. The widget links it once more checked, as a plain anchor.
Deno.test("connectors: a Get key link per key with a URL: new tab, no opener, textContent only, 44 px, https only", async () => {
  const ad = JSON.parse(ADAPTERS([])); const get = (id: string) => ad.adapters.find((a: { id: string }) => a.id === id);
  const GOOD = "https://console.example.test/keys?tab=api#new", GOOD2 = "https://second.example.test/tokens";
  get("brave").key_url = { KEY_BRAVE: GOOD };
  // two keys, one URL: the link sits on the key that has it and on no other
  const w = get("websearch"); w.keys = ["K_ONE", "K_TWO"]; w.key_state = { K_ONE: "no", K_TWO: "no" }; w.key_set = false; w.state = "no key"; w.key_url = { K_ONE: GOOD2, NOT_A_KEY: GOOD };
  // hostile answers: every one of these must render no link at all
  const hostile = ["javascript:alert(1)", "data:text/html,<b>x</b>", "http://x.test/keys", "//x.test/keys", "HTTPS://x.test/keys", "https://user:pw@x.test/keys", "https://user@x.test/keys", "https://x.test/a b", "https://x.test\\@evil.test/", "https://" + "a".repeat(200), "https:///keys", "https://x.test/\n", HOSTILE, "", null, 7, [GOOD], { u: GOOD }];
  const n = get("notion"); n.keys = hostile.map((_, i) => "H_" + i); n.key_state = Object.fromEntries(n.keys.map((k: string) => [k, "no"])); n.key_set = false; n.state = "no key"; n.key_url = Object.fromEntries(n.keys.map((k: string, i: number) => [k, hostile[i]]));
  get("ddg").key_url = [GOOD];                                   // a list instead of a map: ignored, no crash
  const m = mount("connectors", (c) => (c.tool === "tool" ? OWN : JSON.stringify(ad)));
  await tick();
  const anchors = (e: El) => e.all().filter((x) => x.tag === "a") as unknown as { tag: string; textContent: string; href: string; target: string; rel: string; style: { cssText: string }; parent: El; onclick?: unknown }[];
  // brave: one link, with the properties of a safe new-tab link
  const [a] = anchors(cardOf(m, "brave"));
  assertEquals(anchors(cardOf(m, "brave")).length, 1);
  assertEquals([a.textContent, a.href, a.target, a.rel], ["Get key", GOOD, "_blank", "noopener noreferrer"]);
  assert(a.style.cssText.includes("min-height:44px") && a.style.cssText.includes("min-width:44px"), "a 44 px target: " + a.style.cssText);
  assert(a.onclick === undefined, "a plain link: the browser opens it, no script does");
  assertStringIncludes(a.parent.textContent, "KEY_BRAVE");        // next to the name of its key
  // websearch: K_ONE has the link, K_TWO has none, NOT_A_KEY has no field and so none
  const wa = anchors(cardOf(m, "websearch"));
  assertEquals(wa.length, 1);
  assertEquals(wa[0].href, GOOD2);
  assert(wa[0].parent.textContent.includes("K_ONE") && !wa[0].parent.textContent.includes("K_TWO"), "on the row of K_ONE only");
  // hostile URLs and wrong shapes: no link, and the fields are still there
  assertEquals(anchors(cardOf(m, "notion")).length, 0);
  assertEquals(anchors(cardOf(m, "ddg")).length, 0);
  assertEquals(cardOf(m, "notion").all().filter((e) => e.tag === "input").length, hostile.length);
  assertEquals(m.root.all().filter((e) => e.tag === "a").length, 2);   // two links on the page: brave and K_ONE
  // the URL is data of the link only: not in any text, and the page has no markup elements besides these links
  assert(!everything(m.root).includes("javascript:") && !everything(m.root).includes("data:text"), "a refused URL is not shown anywhere");
  assertNoMarkupElements(m.root); assertPhone(m.root);
  // the link opens a page; it never calls the server
  assertEquals(m.calls.map((c) => c.tool + ":" + (c.args.action ?? "")), ["tool:list", "adapters:list"]);
  // a server from before key_url has no links
  const old = JSON.parse(ADAPTERS([])); const om = mount("connectors", (c) => (c.tool === "tool" ? OWN : JSON.stringify(old)));
  await tick();
  assertEquals(om.root.all().filter((e) => e.tag === "a").length, 0);
});

Deno.test("connectors: an error that echoes the value is shown with the value cut out, and nothing is kept", async () => {
  const m = mount("connectors", (c) => {
    if (c.tool === "adapters" && c.args.action === "key") return new Error("refused: " + c.args.secret + " is not accepted");
    return c.tool === "tool" ? OWN : ADAPTERS([]);
  });
  await tick();
  const f = field(m, "NOTION_TOKEN"); f.value = TOKEN; click(btnIn(cardOf(m, "notion"), "save")); await tick();
  assertStringIncludes(m.root.textContent, "refused: *** is not accepted");
  assert(!everything(m.root).includes(TOKEN) && f.value === "", "no trace of the value after a refused save");
  // the page did not stop working: the list is still there
  assertEquals(cardIds(m).length, 6);
});

Deno.test("connectors: a server from before the keys has no fields, and a key state without a name reads as not set", async () => {
  const oldAd = JSON.parse(ADAPTERS([])); for (const a of oldAd.adapters) delete a.key_state; delete oldAd.key_file;
  const m = mount("connectors", (c) => (c.tool === "tool" ? OWN : JSON.stringify(oldAd)));
  await tick();
  assertEquals(m.root.all().filter((e) => e.tag === "input" && (e as unknown as { type: string }).type === "password").length, 0);
  assert(!m.root.textContent.includes("Keys typed here go to"), "no promise about a file the server does not have");
  assertStringIncludes(cardOf(m, "notion").textContent, "keys: NOTION_TOKEN: not set");
  // two keys in one card: a field each, and a state each
  const two = JSON.parse(ADAPTERS([])); const g = two.adapters.find((a: { id: string }) => a.id === "notion"); g.keys = ["A_KEY", "B_KEY"]; g.key_state = { A_KEY: "here", B_KEY: "no" };
  const t = mount("connectors", (c) => (c.tool === "tool" ? OWN : JSON.stringify(two)));
  await tick();
  assertEquals(cardOf(t, "notion").all().filter((e) => e.tag === "input").length, 2);
  assertEquals(cardOf(t, "notion").all().filter((e) => e.dataset.keystate).map((e) => e.dataset.key + ":" + e.dataset.keystate), ["A_KEY:here", "B_KEY:no"]);
  assertPhone(t.root);
});

// `stats view=commands` (src/db.rs): header, then word, language, runs, failed, runs via snippet, last use
const CMDS = (hostile = "") => [
  "commands in bash and ts runs, last 30 days: 5 commands in 160 runs; columns: language, runs, failed, via snippet, last use",
  "rg                           bash   143     3    12  2026-12-24 18:41",
  "tools.mem0.search            ts      20     0     0  2026-12-23 09:05",
  "ast-grep                     bash     7     1     1  2026-12-24 10:00",
  "mx:forge.repo                bash     4     0     4  2026-12-22 08:30",
  "rg                           ts       1     0     0  2026-12-20 08:30",
  hostile,
].filter(Boolean).join("\n");

Deno.test("commands: every row with runs, fails, snippet share and a bar; search, language and sort; textContent only", async () => {
  const m = mount("commands", (c) => (c.tool === "stats" && c.args.view === "commands" ? CMDS("<img src=x onerror=alert(1)>   bash 1 0 0 2026-01-01 00:00") : new Error("unexpected " + c.tool)));
  await tick();
  assertEquals(m.calls[0], { tool: "stats", args: { view: "commands", days: 30 } });         // no `top`: all of them, and no `of` for all languages
  const rows = () => m.root.all().filter((e) => e.dataset.word);
  assertEquals(rows().map((e) => e.dataset.lang + ":" + e.dataset.word), ["bash:rg", "ts:tools.mem0.search", "bash:ast-grep", "bash:mx:forge.repo", "ts:rg"]);
  const rg = rows()[0].textContent;
  assertStringIncludes(rg, "143 runs"); assertStringIncludes(rg, "3 failed"); assertStringIncludes(rg, "8% via snippet"); assertStringIncludes(rg, "last 2026-12-24 18:41");
  assertStringIncludes(rows()[3].textContent, "100% via snippet");
  assertStringIncludes(m.root.textContent, "5 commands in 160 runs, last 30 days; 5 shown");
  assert(!m.root.textContent.includes("onerror") || rows().length === 5, "a line that is not a row is dropped, not shown as markup");
  assertNoMarkupElements(m.root); assertPhone(m.root);
  const bars = rows()[0].all().filter((e) => String((e.style as unknown as { cssText?: string }).cssText ?? "").includes("width:100%;height:100%"));
  assertEquals(bars.length, 1);
  // search: part of the name, all words
  const box = m.root.all().find((e) => e.tag === "input")! as unknown as { value: string; oninput: () => void };
  box.value = "ast"; box.oninput(); await tick(200);
  assertEquals(rows().map((e) => e.dataset.word), ["ast-grep"]);
  assertStringIncludes(m.root.textContent, "1 shown for \"ast\"");
  box.value = "zzz"; box.oninput(); await tick(200);
  assertStringIncludes(m.root.textContent, "no command matches");
  box.value = ""; box.oninput(); await tick(200);
  // language: the server filters
  const lang = m.root.all().filter((e) => e.tag === "select")[0] as unknown as { value: string; onchange: () => void };
  lang.value = "ts"; lang.onchange(); await tick();
  assertEquals(m.calls.at(-1), { tool: "stats", args: { view: "commands", days: 30, of: "ts" } });
  assertStringIncludes(m.root.textContent, "ts only");
  // sort by name
  const sort = m.root.all().filter((e) => e.tag === "select")[2] as unknown as { value: string; onchange: () => void };
  sort.value = "name"; sort.onchange();
  assertEquals(rows().map((e) => e.dataset.word), ["ast-grep", "mx:forge.repo", "rg", "rg", "tools.mem0.search"]);
});

Deno.test("commands: a click on a row opens the history with that command; an old server and an empty period are said", async () => {
  const m = mount("commands", (c) => (c.args.view === "commands" ? CMDS() : JSON.stringify({ entries: [], page: 1, limit: 25, next_page: null, q: c.args.q })));
  await tick();
  click(m.root.all().find((e) => e.dataset.word === "rg" && e.dataset.lang === "bash")!); await tick();
  assertEquals(m.calls.at(-1), { tool: "stats", args: { view: "history", q: "cmd:rg", limit: 25, page: 1, as: "json" } });
  const inp = m.root.all().find((e) => e.tag === "input")! as unknown as { value: string };
  assertEquals(inp.value, "cmd:rg");                                   // the search box of the history shows the filter, it can be edited
  const old = mount("commands", () => new Error("view: heatmap | top | recent | fails, not \"commands\"")); await tick();
  assertStringIncludes(old.root.textContent, "view: heatmap");
  const odd = mount("commands", () => "something else"); await tick();
  assertStringIncludes(odd.root.textContent, "does not know the commands view yet");
  const none = mount("commands", () => "commands in bash and ts runs, last 30 days: 0 commands in 0 runs; columns: x\n"); await tick();
  assertStringIncludes(none.root.textContent, "no commands in this period");
  const pre = mount("commands|ast", () => CMDS()); await tick();
  assertEquals(pre.root.all().filter((e) => e.dataset.word).length, 1);   // #w-codemode/commands|ast
  assertEquals(pre.test.parseCommands(CMDS()).rows.length, 5);
});
