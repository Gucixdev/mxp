// The forge connector against a fake gateway: `globalThis.__mx` is what the run's bridge is, so every call the adapter makes
// is logged here and nothing reaches a real gitforge, a repository or a network.
import { eq, ok, throws } from "../test/t.ts";
import { dryRunAll } from "../test/conform.ts";
import * as forge from "./adapter.ts";

type Call = { tool: string; args: Record<string, any> };
/** A gateway with the named servers; `say` answers a tool call with text (or throws a string for a tool error). */
function gateway(say: (c: Call) => string, servers = ["gitforge", "forge"]): Call[] {
  const log: Call[] = [];
  forge.configure({ server: null });
  (globalThis as any).__mx = (o: { op: string; tool: string; args: Record<string, any> }) => {
    log.push({ tool: o.tool, args: o.args });
    const [srv] = o.tool.split(".");
    if (!servers.includes(srv)) return Promise.reject(new Error(`no server "${srv}"`));
    try { return Promise.resolve(say({ tool: o.tool, args: o.args })); } catch (e) { return Promise.reject(new Error(String(e))); }
  };
  return log;
}
const done = () => { delete (globalThis as any).__mx; forge.configure({ server: null }); };
const CWD = Deno.cwd();

Deno.test("forge: the views call the repo, blame, find and forge tools with the run's folder as path", async () => {
  const log = gateway((c) => `answer of ${c.tool} ${c.args.action}`);
  try {
    eq(await forge.status(), "answer of gitforge.repo status");
    await forge.log({ n: 3, file: "src/a.rs" });
    await forge.diff({ ref: "staged" });
    await forge.show({ ref: "abc1234" });
    await forge.blame({ file: "a.rs", lines: "10-20" });
    await forge.find({ q: "TODO", action: "added" });
    await forge.remote({ action: "info", repo: "denoland/deno" });
    await forge.remote({ action: "ci", ref: "main" });
    eq(log.filter((c) => c.tool.startsWith("gitforge.")).map((c) => [c.tool, c.args]), [
      ["gitforge.repo", { action: "status", path: CWD }],
      ["gitforge.repo", { action: "log", n: 3, file: "src/a.rs", path: CWD }],
      ["gitforge.repo", { action: "diff", ref: "staged", path: CWD }],
      ["gitforge.repo", { action: "show", ref: "abc1234", path: CWD }],
      ["gitforge.blame", { action: "lines", file: "a.rs", lines: "10-20", path: CWD }],
      ["gitforge.find", { action: "added", q: "TODO", path: CWD }],
      ["gitforge.forge", { action: "info", repo: "denoland/deno" }],
      ["gitforge.forge", { action: "ci", ref: "main", path: CWD }],
    ]);
    eq((await forge.status({ path: "/some/where" }) && log.at(-1)!.args.path), "/some/where");
  } finally { done(); }
});

Deno.test("forge: an old gateway that only has `forge` is found once, then used directly", async () => {
  const log = gateway(() => "clean", ["forge"]);
  try {
    eq(await forge.status(), "clean");
    eq(log.map((c) => c.tool), ["gitforge.repo", "forge.repo"]);
    await forge.log();
    eq(log.map((c) => c.tool), ["gitforge.repo", "forge.repo", "forge.repo"], "no second lookup of gitforge");
    forge.configure({ server: "gitforge" });
    await throws(() => forge.status(), /forge: no server "gitforge"/, "a pinned name is not replaced");
    await throws(async () => forge.configure({ server: "a b" }), /gateway server name/);
  } finally { done(); }
  const log2 = gateway(() => "x", []);
  try {
    await throws(() => forge.status(), /no gateway server gitforge or forge/);
    eq(log2.map((c) => c.tool), ["gitforge.repo", "forge.repo"]);
  } finally { done(); }
});

Deno.test("forge: a view only reads: change, grab and unknown tools are refused, confirm is refused, action is required", async () => {
  const log = gateway(() => "x");
  try {
    await throws(() => forge.view("change", { action: "commit" }), /use adapters\.forge\.change/);
    await throws(() => forge.view("grab", { action: "file" }), /grab is not a view; the views are repo, blame, find, forge/);
    await throws(() => forge.view("repo", { action: "status", confirm: true }), /takes no confirm/);
    await throws(() => forge.view("repo", {}), /action is required/);
    await throws(() => forge.status({ path: "a\0b" }), /path is a folder name/);
    eq(log.length, 0, "nothing reached the gateway");
  } finally { done(); }
});

Deno.test("forge: long text is cut at a line with the footer, max is checked, a tool error is one short line", async () => {
  const rows = Array.from({ length: 2000 }, (_, i) => `${(1000 + i).toString(16)} 2026-12-24 Demo  commit number ${i}`).join("\n");
  gateway((c) => c.args.action === "boom" ? (() => { throw "diff failed: not a git work tree: /x"; })() : rows);
  try {
    const t = await forge.log({ n: 100 });
    ok(t.length < 8300 && /\n\[cut: \d+ of \d+ bytes shown; pass \{max: /.test(t), t.slice(-160));
    ok((await forge.log({ max: 100000 })).length > 50000);
    await throws(() => forge.log({ max: 10 }), /max is a whole number of bytes from 500 to 100000/);
    await throws(() => forge.view("repo", { action: "boom" }), /^forge: diff failed: not a git work tree: \/x$/);
  } finally { done(); }
});

Deno.test("forge: gate is the push dry run, never a push: no confirm reaches the gateway", async () => {
  const log = gateway(() => "DRY RUN, nothing was changed.\npush main -> origin/main: 2 commits\npublish check: 0 findings");
  try {
    const t = await forge.gate();
    ok(t.includes("publish check: 0 findings"));
    eq(log, [{ tool: "gitforge.change", args: { action: "push", path: CWD } }]);
    await forge.gate({ path: "/r" });
    eq(log.at(-1)!.args, { action: "push", path: "/r" });
    ok(log.every((c) => !("confirm" in c.args)));
  } finally { done(); }
});

Deno.test("forge: change without confirm (or with anything but true) is gitforge's dry run as a plan, with confirm: true it is passed on", async () => {
  const log = gateway((c) => c.args.confirm === true ? "committed 1f2e3d4 wip" : "DRY RUN, nothing was changed.\ncommit on main: wip\nTo do it, call again with confirm=true.");
  try {
    const p = await forge.change({ action: "commit", msg: "wip", files: ["a.txt"] }) as any;
    eq([p.dry_run, p.plan.action, p.plan.text.startsWith("DRY RUN"), p.note.includes("confirm: true")], [true, "forge change commit", true, true]);
    for (const c of ["true", 1, "yes", undefined, false] as any[]) {
      const q = await forge.change({ action: "commit", msg: "wip", confirm: c }) as any;
      eq(q.dry_run, true, `confirm ${JSON.stringify(c)}`);
    }
    ok(log.every((c) => !("confirm" in c.args)), "no confirm went to the gateway");
    eq(log[0].args, { action: "commit", msg: "wip", files: ["a.txt"], path: CWD });
    const r = await forge.change({ action: "commit", msg: "wip", confirm: true }) as any;
    eq([r.dry_run, r.text], [undefined, "committed 1f2e3d4 wip"]);
    eq(log.at(-1)!.args, { action: "commit", msg: "wip", confirm: true, path: CWD });
    await throws(() => forge.change({ action: "no way; rm" } as any), /action is required/);
    await throws(() => forge.change({} as any), /action is required/);
  } finally { done(); }
});

Deno.test("forge: every name in adapter.json writes is a plan without confirm and reaches the gateway only without confirm", async () => {
  const log = gateway(() => "DRY RUN");
  try {
    await dryRunAll("forge", { log: [] }, { change: () => forge.change({ action: "push" }) });
    ok(log.length === 1 && !("confirm" in log[0].args));
  } finally { done(); }
});

Deno.test("forge: outside codemode there is no bridge, and it says so", async () => {
  delete (globalThis as any).__mx;
  await throws(() => forge.status(), /forge: no bridge: run this inside codemode\.run/);
});

Deno.test("forge: the manifest is a dev connector with no host, no key and one write", async () => {
  const m = JSON.parse(await Deno.readTextFile(new URL("./adapter.json", import.meta.url)));
  eq([m.kind, m.hosts, m.writes, m.auth, m.base], ["dev", [], ["change"], undefined, undefined]);
  ok(m.about.length < 200 && m.notes.length < 300 && !/guard/.test(JSON.stringify(m)), "short row");
});
