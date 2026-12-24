// A widget runs as a second <script> in the same global scope as the shell's frame script (BOOT in
// crates/mxp-core/src/dashboard.html), so a top-level let, const, class or var with a name the shell
// already declared is a SyntaxError in the browser. The per-widget tests wrap the source in a function
// and never see it; this one runs both as scripts of one vm context, the way a page does.
import vm from "node:vm";

const ROOT = new URL("../../..", import.meta.url).pathname;
const SHELL_NAMES = ["root", "pending", "hand", "seq", "own", "last"];
const WIDGETS = [
  "crates/adapters/MAIN/graphify/widget.js",
  "crates/adapters/MAIN/codemode/widget.js",
  "crates/adapters/MAIN/mem0/widget.js",
  "crates/adapters/MAIN/llmwiki/widget.js",
  "crates/adapters/MAIN/gitforge/widget.js",
  "crates/adapters/MAIN/mediactx/widget.js",
];

function redeclared(src: string): string | null {
  const ctx = vm.createContext({});
  vm.runInContext(`let ${SHELL_NAMES.join(", ")};`, ctx);
  try {
    vm.runInContext(src, ctx, { timeout: 200 });
  } catch (e) {
    const m = String((e as Error).message);
    if ((e as Error).name === "SyntaxError" && m.includes("already been declared")) return m;
  }
  return null;
}

Deno.test("the shell still declares the names this test guards", async () => {
  const html = await Deno.readTextFile(ROOT + "crates/mxp-core/src/dashboard.html");
  const boot = html.slice(html.indexOf("const BOOT="));
  for (const n of SHELL_NAMES) {
    if (!new RegExp(`(const|let)\\s+(?:[^;]*,)?${n}=`).test(boot)) throw new Error(`BOOT no longer declares ${n}: update SHELL_NAMES`);
  }
});

for (const w of WIDGETS) {
  Deno.test(`no top-level name of ${w} clashes with the shell frame`, async () => {
    const src = await Deno.readTextFile(ROOT + w);
    const bad = redeclared(src);
    if (bad) throw new Error(bad);
  });
}

Deno.test("the check itself sees a clash", () => {
  if (!redeclared("let seq = 0;")) throw new Error("a top-level let seq must be reported");
  if (redeclared("function f() { let seq = 0; return seq; }")) throw new Error("a nested let seq is fine");
});
