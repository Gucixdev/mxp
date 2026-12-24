// Tests of widget.js without a browser: the parsers, and a render of every view against a fake DOM and canned answers.
// Run: deno test --no-config crates/adapters/gitlab/widget.test.ts
// The fake DOM throws on innerHTML, outerHTML, insertAdjacentHTML and srcdoc, so a widget that used them would fail here.

// No imports: the sandbox has no network, so the three asserts are written here.
function assert(c: unknown, m = "assertion failed"): asserts c { if (!c) throw new Error(m); }
function assertEquals(a: unknown, b: unknown) { const x = JSON.stringify(a), y = JSON.stringify(b); if (x !== y) throw new Error(`expected ${y}, got ${x}`); }
function assertStringIncludes(s: string, t: string) { if (!s.includes(t)) throw new Error(`${JSON.stringify(s.slice(0, 300))} does not include ${JSON.stringify(t)}`); }

const SRC = Deno.readTextFileSync(new URL("./widget.js", import.meta.url));

class Txt { nodeType = 3; constructor(public data: string) {} get textContent() { return this.data; } }
class El {
  nodeType = 1; children: (El | Txt)[] = []; style: Record<string, string> = {}; hidden = false; className = "";
  private cls = new Set<string>(); props: Record<string, unknown> = {};
  constructor(public tag: string) {}
  get classList() { const s = this.cls; const self = this; return { toggle: (c: string) => { s.has(c) ? s.delete(c) : s.add(c); }, add: (c: string) => s.add(c), contains: (c: string) => s.has(c) || self.className.split(" ").includes(c) }; }
  append(...k: (El | Txt | string)[]) { for (const x of k) this.children.push(typeof x === "string" ? new Txt(x) : x); }
  get firstChild() { return this.children[0] ?? null; }
  get textContent(): string { return this.children.map((c) => c.textContent).join(""); }
  set textContent(v: string) { this.children = v === "" ? [] : [new Txt(String(v))]; }
  set innerHTML(_v: string) { throw new Error("innerHTML used"); }
  set outerHTML(_v: string) { throw new Error("outerHTML used"); }
  set srcdoc(_v: string) { throw new Error("srcdoc used"); }
  insertAdjacentHTML() { throw new Error("insertAdjacentHTML used"); }
  get nodeValue() { return this.textContent; }
  all(): El[] { const o: El[] = [this]; for (const c of this.children) if (c instanceof El) o.push(...c.all()); return o; }
}
// every property the widget assigns lands on the element itself (value, onclick, title ...)
function makeEl(tag: string) { return new Proxy(new El(tag), { set(t, k, v) { (t as unknown as Record<string, unknown>)[k as string] = v; return true; } }); }

type Call = { tool: string; args: Record<string, unknown> };
const HOSTILE = '<img src=x onerror=alert(1)>';
const PATH = 'a"><script>alert(2)</script>.txt';
const SHA = "0123456789abcdef0123456789abcdef01234567";

// The answer of `repo action=audit limit=3 as=json` from a real gitforge build (a dry run of `change run`, a commit that
// was accepted with a reason, a commit that was refused), newest first. The token that was in the reason came back as ***.
// `next_page` is set by hand to 2 here so the paging button can be tested; the real answer had 3 lines in all.
const AUDIT = JSON.stringify({
  entries: [
    { accepted: [], action: "run", blocked: false, blocked_ids: [], branch: null, detail: "cmd=cargo test net=false timeout=60", dry_run: true, reason: null, repo: "/tmp/r", time: "2026-12-24 15:15", ts: 1798125311 },
    { accepted: ["b.txt:1"], action: "commit", blocked: false, blocked_ids: [], branch: null, detail: "", dry_run: true, reason: "fixture, token ***", repo: "/tmp/r", time: "2026-12-24 15:15", ts: 1798125311 },
    { accepted: [], action: "commit", blocked: true, blocked_ids: ["b.txt:1"], branch: "main", detail: "", dry_run: true, reason: null, repo: "/tmp/r", time: "2026-12-24 15:15", ts: 1798125311 },
  ],
  limit: 3, next_page: 2, older_not_read: false, page: 1, total: 5, view: "audit",
});

function answers(overrides: Record<string, string | Error> = {}) {
  const j = (o: unknown) => JSON.stringify(o);
  const base: Record<string, string> = {
    "repo:status": j({ view: "status", head: HOSTILE, upstream: "origin/main", ahead: 2, behind: 1, staged: ["M " + PATH], changed: ["M b.txt"], untracked: [PATH], conflicts: [], state: "rebase", state_detail: "2 of 5" }),
    "repo:log": j({ view: "log", commits: [{ sha: SHA, short: "0123456", date: "2026-12-24", author: HOSTILE, subject: HOSTILE }] }),
    "repo:graph": "* 0123456 (HEAD -> main, origin/main) " + HOSTILE + "\n|\\\n| * 89abcde (tag: v1) side\n|/\n* fedcba9 base",
    "repo:show": j({ view: "show", sha: SHA, author: "A", date: "2026-12-24", message: HOSTILE, files_total: 1, added: 1, removed: 0, files: [{ path: PATH, added: 1, removed: 0, binary: false }] }),
    "repo:branches": j({ view: "branches", base: "main", branches: [{ name: HOSTILE, current: false, upstream: "", track: "", sha: "abc1234", date: "2026-12-24", subject: HOSTILE, ahead: 3, behind: 1, base: "main" }, { name: "main", current: true, upstream: "origin/main", track: "ahead 2", sha: "def5678", date: "2026-12-24", subject: "s", ahead: null, behind: null, base: null }] }),
    "repo:stash": j({ view: "stashes", total: 1, stashes: [{ name: "stash@{0}", date: "2026-12-24", subject: HOSTILE }] }),
    "repo:compare": j({ view: "compare", from: "main", to: HOSTILE, ahead: 1, behind: 0, commits: [{ short: "abc1234", date: "d", author: "a", subject: HOSTILE }], files: [{ file: PATH, added: 1, removed: 0 }] }),
    "repo:diff": j({ view: "diff", ref: null, files_total: 1, added: 1, removed: 1, files: [{ path: PATH, added: 1, removed: 1, binary: false }], file: PATH, patch: "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+" + HOSTILE + "\n--- a removed line that starts with dashes\n", empty: false }),
    "repo:hunks": j({ view: "hunks", staged: false, total: 1, hunks: [{ id: PATH + "@1234", file: PATH, at: "@@ -1 +1 @@", added: 1, removed: 1, preview: "-old +" + HOSTILE }] }),
    "repo:remotes": j({ view: "remotes", remotes: [{ name: "origin", url: HOSTILE, provider: "github", host: "github.com", path: "o/r" }] }),
    "repo:conflicts": j({ view: "conflicts", files: [{ file: PATH, hunks: 1, markers: [{ line: 3, text: "<<<<<<< x" }] }] }),
    "repo:audit": AUDIT,
    "change:push": "DRY RUN, nothing was changed.\npush main to origin (https://example.com/x.git), 1 new commits\n  abc1234 " + HOSTILE + "\nBLOCKED: publish-check found 2 problem(s):\n  " + PATH + " looks like a key [secret]\n  README.md:7 [identity]\nFix them and push again.",
    "forge:ci": j({ view: "ci", provider: "github", project: "o/r", ref: "main", runs: [{ id: 7, result: "failure", name: HOSTILE, branch: "main", sha: SHA, created: "2026-12-24" }], latest: { result: "failure" }, checks: { total: 3, counts: { success: 2, failure: 1 }, failed: [HOSTILE] }, spent: "[2 requests, rate limit 57 of 60 left]" }),
  };
  return { ...base, ...overrides };
}

function mount(arg: string, ans: Record<string, string | Error>) {
  const calls: Call[] = [];
  const root = makeEl("div"); const els: El[] = [];
  const doc = { createElement: (t: string) => { const e = makeEl(t); els.push(e); return e; }, createTextNode: (s: string) => new Txt(s) };
  const handlers: Record<string, (() => void)[]> = {};
  const own = {
    arg,
    call: (tool: string, args: Record<string, unknown>) => {
      calls.push({ tool, args });
      const key = tool + ":" + String(args.action);
      const a = ans[key];
      if (a instanceof Error) return Promise.resolve({ text: a.message, isError: true });
      if (a === undefined) return Promise.resolve({ text: `unknown action "${String(args.action)}"`, isError: true });
      return Promise.resolve({ text: a, isError: false });
    },
    on: (ev: string, f: () => void) => { (handlers[ev] ??= []).push(f); },
  };
  const test: { GF?: Record<string, any> } = {};
  new Function("root", "own", "document", "__test", SRC)(root, own, doc, test);
  return { root, own, calls, els, test: test.GF!, doc };
}
const tick = () => new Promise((r) => setTimeout(r, 20));
const click = (e: El) => (e as unknown as { onclick: () => void }).onclick();
const byText = (els: El[], t: string, tag?: string) => els.find((e) => (!tag || e.tag === tag) && e.textContent === t);

Deno.test("splitGraph reads lanes, refs and subject, and keeps markup as text", () => {
  const { test } = mount("", answers());
  const g = test.splitGraph("| * 0123456 (HEAD -> main, origin/main, tag: v1) <b>x</b>");
  assertEquals(g.lane, "| * ");
  assertEquals(g.sha, "0123456");
  assertEquals(g.refs.map((r: { name: string; kind: string }) => r.kind + ":" + r.name), ["head:main", "remote:origin/main", "tag:tag: v1"]);
  assertEquals(g.subject, "<b>x</b>");
  assert(g.commit);
  const lane = test.splitGraph("|/");
  assertEquals([lane.commit, lane.sha, lane.subject], [false, "", ""]);
  assertEquals(test.splitGraph("*-.   abcdef1 octopus").sha, "abcdef1");
});

Deno.test("classifyPatch: a removed line that starts with dashes is a deletion, not a header", () => {
  const { test } = mount("", answers());
  const k = test.classifyPatch("diff --git a/x b/x\nindex 1..2\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n ctx\n-old\n--- dashes\n+new\n\\ No newline at end of file\n")
    .map((l: { k: string }) => l.k);
  assertEquals(k, ["file", "meta", "meta", "meta", "hunk", "ctx", "del", "del", "add", "meta"]);
});

Deno.test("parseGate: blocked with findings, clean, unchecked, nothing to push", () => {
  const { test } = mount("", answers());
  const b = test.parseGate(answers()["change:push"]);
  assertEquals(b.state, "blocked");
  assertEquals(b.findings.map((f: { kind: string }) => f.kind), ["secret", "identity"]);
  assertEquals(b.commits.length, 1);
  assertEquals(test.parseGate("DRY RUN, nothing was changed.\npush main to origin (u), 1 new commits\n  abc1234 s\npublish-check: clean\nnever forced\nTo do it, call again with confirm=true.").state, "clean");
  assertEquals(test.parseGate("DRY RUN\npush a to b (u), 1 new commits\n  abc1234 s\npublish-check not run (x); the remote is a folder on this machine").state, "unchecked");
  assertEquals(test.parseGate("nothing to push: the remote branch has every commit").state, "none");
  const miss = test.parseGate("DRY RUN, nothing was changed.\npush a to b (u), 1 new commits\n  abc1234 s\nBLOCKED: publish-check was not found on PATH. The remote is public.");
  assertEquals([miss.state, miss.findings.length], ["blocked", 0]);
});

Deno.test("tone, parseJson and the older-build message", () => {
  const { test } = mount("", answers());
  assertEquals(["success", "failure", "in_progress", "weird"].map(test.tone), ["ok", "bad", "busy", "dim"]);
  let msg = ""; try { test.parseJson("main -> origin/main, ahead 4 behind 0", "repo status"); } catch (e) { msg = (e as Error).message; }
  assertStringIncludes(msg, "no as=json views");
  assertEquals(test.parseJson('{"a":1}', "x").a, 1);
});

Deno.test("every view renders hostile git text as text only, and calls only reads", async () => {
  const m = mount("/tmp/r|status", answers());
  await tick();
  const root = m.root as unknown as El;
  assertStringIncludes(root.textContent, HOSTILE);            // the branch name is shown literally
  assertStringIncludes(root.textContent, "in progress: rebase (2 of 5)");
  // walk every view
  for (const tab of ["Log", "Branches", "Changes", "Gate", "Audit", "CI"]) {
    const b = byText(m.els, tab, "button")!; assert(b, tab); click(b); await tick();
    if (tab === "Gate") { click(byText(m.els, "Run the push check", "button")!); await tick(); }
    if (tab === "CI") { click(byText(m.els, "Load CI", "button")!); await tick(); }
    if (tab === "Log") {
      for (const r of m.els.filter((e) => e.className === "gf-row" && e.tag === "button")) { click(r); await tick(); }
      click(byText(m.els, "graph", "button")!); await tick();
      for (const r of m.els.filter((e) => e.className === "gf-g" && e.tag === "button")) { click(r); await tick(); }
    }
    if (tab === "Branches" || tab === "Changes" || tab === "CI") {
      for (const r of m.els.filter((e) => e.className === "gf-row" && e.tag === "button")) { click(r); await tick(); }
    }
    const want: Record<string, string[]> = { Log: ["0123456", "v1"], Branches: ["stash@{0}", "+3"], Changes: [PATH, "1 unstaged hunks"], Gate: ["BLOCKED", "README.md:7"], Audit: ["cargo test", "blocked: b.txt:1", "accepted: b.txt:1", "page 1, 3 of 5 lines, newest first"], CI: ["rate limit 57 of 60 left", "latest: failure"] };
    for (const w of want[tab]) assertStringIncludes(root.textContent, w);
  }
  click(byText(m.els, "Changes", "button")!); await tick();
  click(byText(m.els, "staged", "button")!); await tick();
  assertStringIncludes(root.textContent, "staged");
  // nothing hostile became an element
  for (const e of m.els) assert(!["script", "img", "iframe", "a", "svg", "object"].includes(e.tag), "element " + e.tag);
  // only reads: repo, forge, and change push without confirm
  for (const c of m.calls) {
    assert(!("confirm" in c.args), "confirm passed: " + JSON.stringify(c));
    if (c.tool === "change") assertEquals(c.args.action, "push"); else assert(c.tool === "repo" || c.tool === "forge", c.tool);
    assertEquals(c.args.path, "/tmp/r");
  }
  assert(m.calls.some((c) => c.tool === "repo" && c.args.action === "diff" && c.args.file === PATH), "patch of the hostile path was asked for");
});

Deno.test("audit rows are shown in the order the server sends them (newest first) and the older button pages", async () => {
  const m = mount("/r|audit", answers());
  await tick();
  const t = (m.root as unknown as El).textContent;
  // the real row shape: blocked_ids, accepted, reason with a masked token, detail of a run
  assertStringIncludes(t, "blocked: b.txt:1"); assertStringIncludes(t, "accepted 1"); assertStringIncludes(t, "reason: fixture, token ***");
  assertStringIncludes(t, "cmd=cargo test net=false timeout=60"); assertStringIncludes(t, "dry run");
  assert(t.indexOf("cargo test") < t.indexOf("fixture, token"), "the first line of the answer is shown first, it is not reversed");
  assertEquals(m.calls.filter((c) => c.args.action === "audit").map((c) => [c.args.limit, c.args.page]), [[20, 1]]);
  assert(!byText(m.els, "newer", "button"), "no newer button on page 1");
  click(byText(m.els, "older", "button")!); await tick();
  assertEquals(m.calls.filter((c) => c.args.action === "audit").map((c) => [c.args.limit, c.args.page]), [[20, 1], [20, 2]]);
  assert(byText(m.els, "newer", "button"), "a newer button on page 2");
  // a hostile reason stays text
  const h = mount("/r|audit", answers({ "repo:audit": JSON.stringify({ view: "audit", total: 1, page: 1, next_page: null, entries: [{ ts: 1766577700, action: "commit", repo: "/r", dry_run: false, blocked: ["x"], accepted: ["a.rs:1"], reason: HOSTILE }] }) }));
  await tick();
  assertStringIncludes((h.root as unknown as El).textContent, HOSTILE);
  for (const e of h.els) assert(!["script", "img", "iframe", "a", "svg", "object"].includes(e.tag), "element " + e.tag);
  const empty = mount("/r|audit", answers({ "repo:audit": JSON.stringify({ view: "audit", total: 0, page: 1, next_page: null, entries: [] }) }));
  await tick();
  assertStringIncludes((empty.root as unknown as El).textContent, "no audit lines yet");
  // an older build does not know the action: the tab says so
  const none = mount("/r|audit", answers({ "repo:audit": new Error('unknown action "audit"') }));
  await tick();
  assertStringIncludes((none.root as unknown as El).textContent, "no audit view");
  // a build without as=json views answers text
  const old = mount("/r|log", answers({ "repo:status": "main -> origin/main, ahead 4 behind 0" }));
  await tick();
  assertStringIncludes((old.root as unknown as El).textContent, "no as=json views");
});

Deno.test("a late answer for the previous repository is dropped", async () => {
  let release: (v: { text: string; isError: boolean }) => void = () => {};
  const m = mount("/a|log", answers());
  const slow = new Promise<{ text: string; isError: boolean }>((r) => { release = r; });
  const orig = m.own.call;
  m.own.call = (tool: string, args: Record<string, unknown>) => (args.action === "log" && args.path === "/a" ? slow : orig(tool, args));
  m.test.openRepo("/a"); await tick();
  m.test.openRepo("/b"); await tick();
  release({ text: JSON.stringify({ view: "log", commits: [{ sha: SHA, short: "LATE", date: "d", author: "a", subject: "from the old repo" }] }), isError: false });
  await tick();
  assert(!(m.root as unknown as El).textContent.includes("from the old repo"));
});

Deno.test("source rules: no innerHTML, no network, touch targets, no hover-only controls", () => {
  assert(!/innerHTML|outerHTML|insertAdjacentHTML|document\.write|eval\(|new Function|fetch\(|XMLHttpRequest|localStorage/.test(SRC.replace(/^\/\/.*$/gm, "")), "forbidden construct");
  assertStringIncludes(SRC, "min-height:44px");
  assert(!/:hover/.test(SRC) && !/onmouse/.test(SRC), "hover-only control");
  assert(!/confirm\s*:/.test(SRC.replace(/^\/\/.*$/gm, "")), "the widget never passes confirm");
});
