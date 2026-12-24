// Forge connector: gitforge (crates/adapters/gitlab) from a codemode script. gitforge stays its own server with its own tools
// and widget; this is its scriptable face inside a run. Every call goes through the run's bridge to the gateway tool
// `gitforge.<tool>` (`forge.<tool>` on a gateway that still has the old name), so what a script sees is what an agent sees.
// What it adds: the run's folder as the default repository, short text with the `[cut: ...]` footer of the other adapters,
// views that cannot write, and `change` as a plan until `confirm: true`.
import { type Plan, brief } from "../core.ts";
import { cap, fail, maxOf } from "../svc.ts";

declare const __mx: ((o: unknown) => Promise<unknown>) | undefined;

const WHO = "forge";
/** The tools that only read. `change` writes; `grab` writes files into a folder, so it is called as `tools.<server>.grab`. */
const VIEWS = ["repo", "blame", "find", "forge"];
let pinned: string | null = null, seen: string | null = null;

/** Names the gateway server by hand (`"forge"` or `"gitforge"`); `null` finds it again. Normally not needed. */
export function configure(o: { server?: string | null }) {
  if (o.server != null && !/^[A-Za-z][A-Za-z0-9_-]*$/.test(o.server)) throw fail(WHO, 0, "server is a gateway server name");
  pinned = o.server ?? null;
  seen = null;
}

async function call(tool: string, args: Record<string, unknown>): Promise<string> {
  if (typeof __mx === "undefined") throw fail(WHO, 0, "no bridge: run this inside codemode.run");
  for (const s of pinned ? [pinned] : seen ? [seen] : ["gitforge", "forge"]) {
    try {
      const v = await __mx({ op: "call", tool: `${s}.${tool}`, args });
      seen = s;
      return typeof v === "string" ? v : JSON.stringify(v);
    } catch (e) {
      const m = String((e as Error).message ?? e);
      if (!pinned && !seen && m.startsWith(`no server "${s}"`)) continue;
      throw fail(WHO, 0, brief(m, 600));
    }
  }
  throw fail(WHO, 0, "no gateway server gitforge or forge: add the gitforge entry to servers.toml (see crates/adapters/gitlab/README.md)");
}

/** The repository: `path`, else the run's folder. A gateway server does not know the run's folder, so it is always sent. */
function withPath(tool: string, a: Record<string, unknown>): Record<string, unknown> {
  if (a.path != null && (typeof a.path !== "string" || a.path.includes("\0"))) throw fail(WHO, 0, "path is a folder name");
  const remote = tool === "forge" && typeof a.repo === "string" && a.repo !== "";
  return a.path != null || remote ? a : { ...a, path: Deno.cwd() };
}

type Common = { path?: string; max?: number };
/** One read-only view: `tool` is `repo`, `blame`, `find` or `forge`, `args` as in the tool list (`action`, `file`, `ref`, `n`, `as`, ...). */
export async function view(tool: string, args: Record<string, unknown> & { max?: number }): Promise<string> {
  if (!VIEWS.includes(tool)) throw fail(WHO, 0, tool === "change" ? "change writes: use adapters.forge.change (a plan until confirm: true)" : `${tool} is not a view; the views are ${VIEWS.join(", ")}`);
  const { max, ...rest } = args ?? {};
  if (typeof rest.action !== "string" || !rest.action) throw fail(WHO, 0, "action is required (see tools.forge.repo for the list)");
  if ("confirm" in rest) throw fail(WHO, 0, "a view takes no confirm: it only reads");
  const m = maxOf(WHO, max as number | undefined);
  return cap(await call(tool, withPath(tool, rest)), m);
}

/** Branch, ahead and behind, changed and untracked files. */
export const status = (o: Common = {}) => view("repo", { action: "status", ...o });
/** The last `n` commits (default 20), of the repository or of one `file`. */
export const log = (o: Common & { n?: number; file?: string; ref?: string } = {}) => view("repo", { action: "log", ...o });
/** The change per file; `ref` is `staged` or `a..b`; `file` gives the patch of one file. */
export const diff = (o: Common & { ref?: string; file?: string } = {}) => view("repo", { action: "diff", ...o });
/** One commit with its stat (`ref`), or a file at a ref (`ref`, `file`). */
export const show = (o: Common & { ref?: string; file?: string } = {}) => view("repo", { action: "show", ...o });
/** Who changed what: `action` lines (default), history, who or summary; `lines` is `10-20` or `:function`. */
export const blame = (o: Common & { file: string; action?: string; lines?: string; ref?: string; n?: number }) => view("blame", { action: "lines", ...o });
/** Search: `action` code (default, the working tree), added (`git log -S`), changed (`-G`), msg, author, path. */
export const find = (o: Common & { q: string; action?: string; ref?: string; file?: string; n?: number }) => view("find", { action: "code", ...o });
/** GitHub or GitLab without a clone: `action` info, tree, log, contributors, issues, issue, prs, pr, ci, job, releases; `repo` is `owner/name`, default the remote of `path`. */
export const remote = (o: Common & { action: string; repo?: string; id?: string; q?: string; ref?: string; file?: string; state?: string; n?: number; page?: number; recursive?: boolean }) => view("forge", o);

/** The push gate as a dry run: what `change push` would send and what the publish check says. It never pushes. */
export async function gate(o: Common = {}): Promise<string> {
  return cap(await call("change", withPath("change", { action: "push", path: o.path })), maxOf(WHO, o.max));
}

type ChangeArgs = { action: string; confirm?: boolean; max?: number; [k: string]: unknown };
/** The writer: commit, stage, branch, push, pr, issue, rebase, ... A plan until `confirm: true`; the plan is gitforge's own dry run. */
export async function change(a: ChangeArgs): Promise<Plan | { dry_run?: false; text: string }> {
  if (!a || typeof a.action !== "string" || !/^[a-z][a-z-]*$/.test(a.action)) throw fail(WHO, 0, "action is required (commit, stage, branch, push, pr, ...)");
  const { confirm, max, ...rest } = a;
  const m = maxOf(WHO, max);
  const go = confirm === true;
  const text = cap(await call("change", withPath("change", go ? { ...rest, confirm: true } : rest)), m);
  if (go) return { text };
  return { dry_run: true, plan: { action: `forge change ${a.action}`, provider: WHO, text }, note: "nothing was changed; call again with confirm: true (exactly true) to do it" };
}
