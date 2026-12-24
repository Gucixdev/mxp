// Tests of widget.js without a browser: the projects page of the graphify widget, rendered against a fake DOM and a fake graphify server
// that answers `projects`, `projects action=discover` and `projects action=index` in the text of the real one.
// Run: deno test --no-check --allow-all crates/adapters/MAIN/graphify/widget.test.ts
// The fake DOM throws on innerHTML, outerHTML, insertAdjacentHTML and srcdoc, so a widget that used them would fail here.

function assert(c: unknown, m = "assertion failed"): asserts c { if (!c) throw new Error(m); }
function assertEquals(a: unknown, b: unknown) { const x = JSON.stringify(a), y = JSON.stringify(b); if (x !== y) throw new Error(`expected ${y}, got ${x}`); }

const SRC = Deno.readTextFileSync(new URL("./widget.js", import.meta.url));

class Txt { nodeType = 3; parent: El | null = null; constructor(public data: string) {} get textContent() { return this.data; } }
class El {
  nodeType = 1; children: (El | Txt)[] = []; style: Record<string, string> = {}; className = ""; dataset: Record<string, string> = {}; parent: El | null = null; id = ""; attrs: Record<string, string> = {};
  constructor(public tag: string) {}
  append(...k: (El | Txt | string)[]) { for (const x of k) { const n = typeof x === "string" ? new Txt(x) : x; (n as { parent: El | null }).parent = this; this.children.push(n); } }
  get parentNode() { return this.parent; }
  setAttribute(k: string, v: string) { this.attrs[k] = v; }
  get textContent(): string { return this.children.map((c) => c.textContent).join(""); }
  set textContent(v: string) { this.children = v === "" ? [] : [new Txt(String(v))]; }
  set innerHTML(_v: string) { throw new Error("innerHTML used"); }
  set outerHTML(_v: string) { throw new Error("outerHTML used"); }
  set srcdoc(_v: string) { throw new Error("srcdoc used"); }
  insertAdjacentHTML() { throw new Error("insertAdjacentHTML used"); }
  querySelector(s: string): El | null { return s[0] === "#" ? this.all().find((e) => e.id === s.slice(1)) ?? null : null; }
  all(): El[] { const o: El[] = [this]; for (const c of this.children) if (c instanceof El) o.push(...c.all()); return o; }
}
function makeEl(tag: string) { return new Proxy(new El(tag), { set(t, k, v) { (t as unknown as Record<string, unknown>)[k as string] = v; return true; } }); }

type Call = { tool: string; args: Record<string, any> };
const HOSTILE = "<img src=x onerror=alert(1)>";
const NOW = Math.floor(Date.now() / 1000);
const HEAD = "root\tfiles\tnodes\tedges\tindexed\tn\tname\tsymbols\tsecrets\tat\tbytes\tcommit\n";
const idxRow = (root: string, files: number, symbols: number, edges: number, at: number, bytes: number, commit = "abc123def456") =>
  [root, files, symbols + files, edges, `${NOW - at}s ago`, 1, root.split("/").pop(), symbols, 0, at, bytes, commit].join("\t") + "\n";

type Srv = { head?: string; idx: string[]; disc: [string, number][]; refuse: Map<string, string>; calls: Call[]; inflight: number; max: number; discErr?: string };
function server(): Srv {
  return { idx: [idxRow("/w/alpha", 120, 900, 3000, NOW - 3600, 2_500_000), idxRow("/w/beta", 8, 40, 90, NOW - 86400 * 3, 90_000)], disc: [["/w/gamma", NOW - 500], ["/w/delta", NOW - 90000]], refuse: new Map(), calls: [], inflight: 0, max: 0 };
}
function handle(s: Srv, c: Call): string | Error {
  const a = c.args;
  if (c.tool === "map") return "overview of " + a.project;
  if (c.tool !== "projects") return new Error("unexpected tool " + c.tool);
  if (a.action === "discover") {
    if (s.discErr) return new Error(s.discErr);
    const have = new Set(s.idx.map((l) => l.split("\t")[0]));
    const rows = s.disc.filter(([p]) => !have.has(p)).map(([p, t]) => `${p}\t${p.split("/").pop()}\tnew\t${t}\n`).join("");
    return `path\tname\tstate\ttouched\n${rows}# roots /w; depth 6; ${s.disc.length} repos without a graph, ${s.idx.length} with; 31 folders walked; ${a.force ? "fresh" : "cached 5 s old"}\n`;
  }
  if (a.action === "index") {
    const why = s.refuse.get(a.path);
    if (why) return new Error(why);
    s.idx.push(idxRow(a.path, 5, 20, 30, NOW, 50_000));
    return `${a.path}: 5 files`;
  }
  return (s.head ?? HEAD) + s.idx.join("");
}

function mount(arg: string, s: Srv = server()) {
  const root = makeEl("div");
  const doc = {
    createElement: (t: string) => {
      const e = makeEl(t);
      if (t === "input" || t === "select") (e as unknown as Record<string, unknown>).value = "";
      if (t === "canvas") (e as unknown as Record<string, unknown>).getContext = () => ({ fillStyle: "#888" });
      return e;
    },
    documentElement: {},
  };
  const own = {
    arg,
    call: async (tool: string, args: Record<string, unknown> = {}) => {
      s.calls.push({ tool, args }); s.inflight++; s.max = Math.max(s.max, s.inflight);
      await new Promise((r) => setTimeout(r, 3));
      s.inflight--;
      const a = handle(s, { tool, args });
      return a instanceof Error ? { text: a.message, isError: true } : { text: a, isError: false };
    },
    on: () => {},
  };
  const test: { G?: Record<string, any> } = {};
  new Function("root", "own", "document", "__test", "getComputedStyle", SRC)(root, own, doc, test, () => ({ getPropertyValue: () => "#888" }));
  return { root: root as unknown as El, s, g: test.G! };
}
type M = ReturnType<typeof mount>;
const tick = (ms = 60) => new Promise((r) => setTimeout(r, ms));
const click = (e: El) => (e as unknown as { onclick: (ev: unknown) => void }).onclick({ stopPropagation() {} });
const buttons = (m: M, t: string) => m.root.all().filter((e) => e.tag === "button" && e.textContent === t);
const names = (m: M) => m.root.all().filter((e) => e.tag === "b").map((e) => e.textContent);
const cssOf = (e: El) => String((e.style as unknown as { cssText?: string }).cssText ?? "");
const status = (m: M) => m.root.all().find((e) => e.className === "kv" && /projects:/.test(e.textContent))?.textContent ?? "";
const searchBox = (m: M) => m.root.all().find((e) => e.tag === "input" && (e as any).type === "search") as any;
const allBtn = (m: M) => m.root.all().find((e) => e.tag === "button" && /^index all|^index \d+ repos/.test(e.textContent))!;

function assertPhone(root: El) {
  for (const e of root.all()) {
    const css = cssOf(e);
    if (["button", "input", "select"].includes(e.tag)) assert(css.includes("min-height:44px"), `${e.tag} "${e.textContent.slice(0, 20)}" has no 44 px touch target: ${css}`);
    for (const m of css.matchAll(/(?:^|;)\s*(min-)?width:(\d+)px/g)) assert(+m[2] <= (m[1] ? 300 : 360), `fixed width ${m[0]} on ${e.tag}`);
  }
}
function assertNoMarkupElements(root: El) { for (const e of root.all()) assert(!["script", "img", "iframe", "a", "svg", "object"].includes(e.tag), "element " + e.tag); }

Deno.test("no argument opens the projects page: indexed and not indexed side by side, counts, notes, 44 px targets", async () => {
  const m = mount("");
  await tick();
  assertEquals(m.s.calls.map((c) => [c.tool, c.args.action ?? "", !!c.args.force]), [["projects", "", false], ["projects", "discover", false]]);
  assertEquals(names(m), ["alpha", "beta", "delta", "gamma"], "indexed first, then the repositories without a graph, each by name");
  assertEquals(status(m), "4 projects: 2 indexed, 2 not indexed; showing 4");
  const t = m.root.textContent;
  assert(t.includes("120 files") && t.includes("900 symbols") && t.includes("3000 edges") && t.includes("2.4 MB") && t.includes("indexed 60 min ago") && t.includes("abc123def456"), t);
  assert(t.includes("no graph yet") && t.includes("repository touched"), t);
  assert(t.includes("31 folders walked") && t.includes("cached 5 s old"), "the scan note of the server is shown");
  assertEquals(buttons(m, "open").length, 3, "two row buttons and the box button");
  assertEquals(buttons(m, "index").length, 2);
  assertPhone(m.root); assertNoMarkupElements(m.root);
  // the names of the indexed projects also fill the datalist of the box
  const dl = m.root.all().find((e) => e.tag === "datalist")!;
  assertEquals(dl.children.map((c) => (c as El).tag), ["option", "option"]);
});

Deno.test("projects|WORDS opens the page with that search; words must all match name or path, source and sort filter", async () => {
  const m = mount("projects|ga mm");
  await tick();
  assertEquals(searchBox(m).value, "ga mm");
  assertEquals(names(m), ["gamma"]);
  searchBox(m).value = "/w/"; searchBox(m).oninput();
  assertEquals(names(m).length, 4);
  const [src, sort] = m.root.all().filter((e) => e.tag === "select") as any[];
  src.value = "local"; src.onchange();
  assertEquals(names(m), ["delta", "gamma"]);
  src.value = "indexed"; src.onchange();
  sort.value = "files"; sort.onchange();
  assertEquals(names(m), ["alpha", "beta"]);
  sort.value = "size"; sort.onchange();
  assertEquals(names(m), ["alpha", "beta"]);
  sort.value = "name"; sort.onchange();
  assertEquals(names(m), ["alpha", "beta"]);
  searchBox(m).value = "nothing-like-this"; searchBox(m).oninput();
  assert(m.root.textContent.includes("nothing matches"));
});

Deno.test("every text from the server is drawn as text: hostile names, paths and errors", async () => {
  const s = server();
  s.idx.push(idxRow("/w/" + HOSTILE, 1, 1, 1, NOW, 1000, HOSTILE));
  s.disc.push(["/w/<svg onload=alert(1)>", NOW]);
  s.refuse.set("/w/<svg onload=alert(1)>", "cap <b>of</b> 4 files " + HOSTILE);
  const m = mount("projects", s);
  await tick();
  assert(m.root.textContent.includes(HOSTILE) && m.root.textContent.includes("<svg onload=alert(1)>"));
  assertNoMarkupElements(m.root);
  click(buttons(m, "index").find((b) => (b as any).title.includes("<svg"))!);
  await tick();
  assert(m.root.textContent.includes("cap <b>of</b> 4 files"), "a refusal is shown on the card");
  assertNoMarkupElements(m.root); assertPhone(m.root);
});

Deno.test("a failed scan keeps the indexed projects and shows the error", async () => {
  const s = server(); s.discErr = "/nope is not a folder";
  const m = mount("projects", s);
  await tick();
  assertEquals(names(m), ["alpha", "beta"]);
  assert(m.root.textContent.includes("/nope is not a folder"));
  assertEquals(status(m), "2 projects: 2 indexed, 0 not indexed; showing 2");
});

Deno.test("scan asks for a fresh walk of the typed folder", async () => {
  const m = mount("");
  await tick();
  const box = m.root.all().find((e) => e.tag === "input" && (e as any).type === "text" && /folder to scan/.test((e as any).placeholder)) as any;
  box.value = "/w"; click(buttons(m, "scan")[0]);
  await tick();
  const last = m.s.calls.filter((c) => c.args.action === "discover").pop()!;
  assertEquals([last.args.force, last.args.path], [true, "/w"]);
});

Deno.test("index on a row calls action=index with its path, then the row is an indexed project", async () => {
  const m = mount("");
  await tick();
  click(buttons(m, "index")[0]); // delta: sorted by name
  await tick(80);
  const c = m.s.calls.filter((x) => x.args.action === "index");
  assertEquals(c.map((x) => x.args), [{ action: "index", path: "/w/delta" }]);
  assertEquals(names(m), ["alpha", "beta", "delta", "gamma"]);
  assertEquals(status(m), "4 projects: 3 indexed, 1 not indexed; showing 4");
  assertEquals(buttons(m, "index").length, 1);
});

Deno.test("index all asks twice, then runs one repository at a time and goes on after a refusal", async () => {
  const s = server(); s.refuse.set("/w/delta", "/w/delta: 30000 files, over the cap of 20000 files");
  const m = mount("", s);
  await tick();
  s.max = 0; // the first load asks for the list and the scan together
  assertEquals(allBtn(m).textContent, "index all (2)");
  click(allBtn(m));
  assertEquals(allBtn(m).textContent, "index 2 repos, one at a time? click again");
  assertEquals(s.calls.filter((x) => x.args.action === "index").length, 0, "the first click starts nothing");
  click(allBtn(m));
  await tick(200);
  assertEquals(s.calls.filter((x) => x.args.action === "index").map((x) => x.args.path), ["/w/delta", "/w/gamma"]);
  assertEquals(s.max, 1, "never two calls in flight while indexing");
  assert(m.root.textContent.includes("1 indexed, 1 refused or failed"), m.root.textContent);
  assert(m.root.textContent.includes("over the cap of 20000 files"), "the refusal stays on its card");
  assertEquals(status(m).startsWith("4 projects: 3 indexed, 1 not indexed"), true, status(m));
});

Deno.test("index all takes at most 60 repositories and the stop button ends the run", async () => {
  const s = server(); s.disc = Array.from({ length: 70 }, (_, i) => [`/w/r${String(i).padStart(2, "0")}`, NOW - i] as [string, number]);
  const m = mount("", s);
  await tick();
  assertEquals(allBtn(m).textContent, "index all (60)");
  click(allBtn(m)); click(allBtn(m));
  await tick(30);
  const stop = buttons(m, "stop")[0];
  assert(stop.style.display !== "none", "stop is shown while indexing");
  click(stop);
  await tick(300);
  const n = s.calls.filter((x) => x.args.action === "index").length;
  assert(n >= 1 && n < 60, "stopped early, indexed " + n);
  assert(m.root.textContent.includes("stopped"));
});

Deno.test("a link to a project keeps the old behaviour: no projects page, the tab of the link", async () => {
  const m = mount("/w/alpha|overview");
  await tick();
  assertEquals(m.s.calls.map((c) => c.tool + ":" + (c.args.project ?? "")).sort(), ["map:/w/alpha", "projects:"]);
  assert(m.root.textContent.includes("overview of /w/alpha"));
  assertEquals(m.root.all().filter((e) => e.tag === "b").length, 0, "no project cards");
  assertEquals((m.root.querySelector("#proj") as any).value, "/w/alpha");
  assertEquals(m.root.querySelector("#proj")!.attrs.list, "pl");
  assertEquals(m.root.all().filter((e) => e.tag === "button" && e.id === "").map((e) => e.textContent).slice(0, 2), ["projects", "graph"], "the projects tab comes first");
});

Deno.test("an old server without the new columns still lists its projects", async () => {
  const s = server();
  s.head = "root\tfiles\tnodes\tedges\tindexed\tn\tname\n"; s.idx = ["/w/old\t3\t13\t5\t12s ago\t1\told\n"];
  const m = mount("", s);
  await tick();
  const t = m.root.textContent;
  assertEquals(names(m).slice(0, 1), ["old"]);
  assert(t.includes("3 files") && t.includes("10 symbols"), t);
});

Deno.test("open on an indexed row fills the box with its root and asks the server for that project", async () => {
  (globalThis as any).window = globalThis; // the graph tab registers a hook for the browser tests
  const m = mount("");
  await tick();
  m.s.calls.length = 0;
  const beta = buttons(m, "open").find((b) => (b as any).title.includes("beta"))!;
  click(beta);
  await tick();
  assertEquals((m.root.querySelector("#proj") as any).value, "/w/beta");
  assert(m.s.calls.length > 0 && m.s.calls.every((c) => c.args.project === "/w/beta"), JSON.stringify(m.s.calls.slice(0, 3)));
  assertEquals(names(m).length, 0, "the projects page is gone");
});
