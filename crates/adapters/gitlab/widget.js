// gitforge widget: a read-only look at one local git repository, built for a phone first (one column, buttons of 44 px,
// nothing that needs hover). Views: Status, Log (list or graph), Branches (with ahead/behind and stashes), Changes (files,
// hunks, patch), Gate (the push gate as a dry run), Audit (tail of audit.jsonl), CI (runs of a ref).
// Runs in the dashboard's sandboxed frame with `root` and `own`; own.call() reaches only this server's tools (repo, change,
// forge), no network, no storage. Open it with #w-NAME/PATH or #w-NAME/PATH|VIEW (VIEW: status log branches changes gate audit ci).
// Rules this file keeps: it never writes (every call is a read, the one `change` call is `push` WITHOUT confirm, a dry run);
// every string that came from git (subjects, paths, branch names, authors, log text) goes in with textContent or a text node,
// never innerHTML; the only attributes set are listed in ATTR.
// Gotchas: `repo diff` without ref compares with HEAD (staged and unstaged together); `repo hunks` lists unstaged hunks unless
// ref=staged; the graph has no JSON form, it is parsed from git's ASCII lanes; `forge ci` asks the network, so it runs on a tap.
(() => {
// ---------- pure logic (tested with deno, see widget.test.ts) ----------
const short = (s, n) => { s = String(s ?? ""); return s.length > n ? s.slice(0, n - 1) + "…" : s; };
const num = (x) => (Number.isFinite(+x) ? +x : 0);

// A JSON view that came back as text means an older gitforge build (before the as=json views): say so, do not guess.
function parseJson(text, what) {
  try { const j = JSON.parse(text); if (j && typeof j === "object") return j; } catch (e) { /* falls through */ }
  throw new Error(what + ": the server answered text, not JSON. This gitforge build has no as=json views: rebuild the adapter and restart the server. It said: " + short(String(text).split("\n")[0], 100));
}

// One line of `git log --graph --decorate=short --format="%h%d %s"`: the lane characters, then sha, refs, subject.
function splitGraph(line) {
  const m = /^([ |\\/*_.\-]*)(.*)$/.exec(String(line));
  const lane = m[1], rest = m[2];
  const c = /^([0-9a-f]{4,40})(?: \(([^)]*)\))? ?(.*)$/.exec(rest);
  if (!c) return { lane, sha: "", refs: [], subject: rest, commit: false };
  const refs = (c[2] || "").split(", ").filter(Boolean).map((r) => {
    const head = r.startsWith("HEAD -> "), name = head ? r.slice(8) : r;
    const kind = r === "HEAD" ? "head" : head ? "head" : r.startsWith("tag: ") ? "tag" : r === "refs/stash" ? "stash" : /^[^/]+\//.test(r) ? "remote" : "local";
    return { name, kind };
  });
  return { lane, sha: c[1], refs, subject: c[3], commit: lane.includes("*") };
}

// A patch as lines with a kind. Lines between `diff --git` and the first `@@` are file headers, so a removed line that
// starts with "-- " is not mistaken for a header.
function classifyPatch(text) {
  const out = []; let head = false;
  for (const l of String(text).split("\n")) {
    if (l.startsWith("diff --git")) { head = true; out.push({ k: "file", t: l }); continue; }
    if (l.startsWith("@@")) { head = false; out.push({ k: "hunk", t: l }); continue; }
    if (head) { out.push({ k: "meta", t: l }); continue; }
    out.push({ k: l[0] === "+" ? "add" : l[0] === "-" ? "del" : l[0] === "\\" ? "meta" : "ctx", t: l });
  }
  if (out.length && out[out.length - 1].t === "") out.pop();
  return out;
}

// The dry-run answer of `change push`: what would go, and what publish-check said.
function parseGate(text) {
  const t = String(text);
  const o = { state: "plan", title: "", commits: [], notes: [], findings: [], more: "", blocked: "", raw: t };
  if (/^nothing to push/.test(t)) { o.state = "none"; o.title = t; return o; }
  let phase = "head";
  for (const l of t.split("\n")) {
    if (l.startsWith("DRY RUN") || l.startsWith("To do it")) continue;
    if (phase === "head" && /^push /.test(l)) { o.title = l; continue; }
    if (phase === "head" && /^ {2}[0-9a-f]{4,} /.test(l)) { o.commits.push(l.trim()); continue; }
    if (l.startsWith("BLOCKED:")) { phase = "blocked"; o.blocked = l.slice(8).trim(); continue; }
    if (phase === "blocked") {
      const f = /^ {2}(.*) \[(\w+)\]$/.exec(l);
      if (f) { o.findings.push({ text: f[1], kind: f[2] }); continue; }
      const mo = /^ {2}\(\+(\d+) more\)$/.exec(l);
      if (mo) { o.more = mo[1]; continue; }
      if (/^Fix them/.test(l)) { phase = "after"; continue; }
      if (l.trim() && !/^ {2}/.test(l)) o.blocked += " " + l.trim();
      continue;
    }
    if (l.trim() && phase === "head") o.notes.push(l.trim());
  }
  if (o.blocked) o.state = "blocked";
  else if (o.notes.some((n) => /^publish-check: clean/.test(n) || /all accepted/.test(n))) o.state = "clean";
  else if (o.notes.some((n) => /publish-check not run/.test(n))) o.state = "unchecked";
  return o;
}

// "success" -> ok, "failure" -> bad, "in_progress" -> busy.
function tone(r) {
  r = String(r || "").toLowerCase();
  if (/^(success|passed|completed|neutral|skipped)$/.test(r)) return "ok";
  if (/^(failure|failed|timed_out|cancelled|canceled|error|action_required)$/.test(r)) return "bad";
  if (/^(in_progress|queued|running|pending|waiting|created|preparing|requested)$/.test(r)) return "busy";
  return "dim";
}

// Audit rows, as `repo action=audit as=json` returns them, newest first:
// {view, total, page, limit, next_page, entries: [{ts, time, action, repo, dry_run, blocked, blocked_ids, branch, reason, accepted, detail}]}.
function auditRows(j) {
  const a = Array.isArray(j.entries) ? j.entries : Array.isArray(j.rows) ? j.rows : [];
  const ids = (x) => Array.isArray(x) ? x.map(String) : [];
  return a.map((e) => ({ ts: num(e.ts), action: String(e.action ?? ""), repo: String(e.repo ?? ""), dry: !!e.dry_run, blocked: e.blocked === true || (Array.isArray(e.blocked) && e.blocked.length > 0), blockedIds: ids(e.blocked_ids), reason: e.reason ? String(e.reason) : "", accepted: ids(e.accepted), branch: e.branch ? String(e.branch) : "", detail: e.detail ? String(e.detail) : "" }));
}
const when = (ts) => { if (!ts) return "?"; const d = new Date(ts > 1e12 ? ts : ts * 1000); const p = (n) => String(n).padStart(2, "0"); return `${p(d.getMonth() + 1)}-${p(d.getDate())} ${p(d.getHours())}:${p(d.getMinutes())}`; };

// ---------- DOM helpers: no innerHTML anywhere ----------
const ATTR = new Set(["className", "textContent", "title", "type", "value", "placeholder", "disabled", "onclick", "onkeydown", "onchange", "spellcheck", "autocapitalize", "autocomplete"]);
const CSS = new Set(["color", "width", "background"]);
function h(tag, attrs, ...kids) {
  const e = document.createElement(tag);
  for (const k in attrs || {}) {
    if (k === "css") { for (const p in attrs.css) { if (!CSS.has(p)) throw new Error("css property not allowed: " + p); e.style[p] = attrs.css[p]; } continue; }
    if (!ATTR.has(k)) throw new Error("attribute not allowed: " + k);
    e[k] = attrs[k];
  }
  for (const kid of kids.flat()) if (kid != null && kid !== false) e.append(typeof kid === "object" ? kid : document.createTextNode(String(kid)));
  return e;
}
const chip = (text, t, title) => h("span", { className: "gf-chip " + (t || ""), textContent: text, title: title || "" });
const note = (t, bad) => h("div", { className: "gf-note" + (bad ? " bad" : ""), textContent: t });
const LANES = ["var(--start)", "var(--ok)", "var(--busy)", "var(--bad)", "var(--dim)"];

const STYLE = `
.gf{color:var(--fg)}.gf *{box-sizing:border-box;min-width:0}
.gf button,.gf input,.gf select{font:inherit;color:var(--fg)}
.gf-top{display:flex;gap:6px;flex-wrap:wrap;margin-bottom:6px}
.gf-in{flex:1 1 180px;min-height:44px;background:var(--card);border:1px solid var(--line);border-radius:6px;padding:0 10px}
.gf-b{min-height:44px;min-width:44px;padding:0 14px;background:var(--card);border:1px solid var(--line);border-radius:6px;cursor:pointer;white-space:nowrap}
.gf-b.on{border-color:var(--start);color:var(--start)}
.gf button:focus-visible,.gf input:focus-visible,.gf select:focus-visible{outline:2px solid var(--start);outline-offset:1px}
.gf-sel{min-height:44px;background:var(--card);border:1px solid var(--line);border-radius:6px;padding:0 8px}
.gf-tabs{display:flex;flex-wrap:wrap;gap:4px;margin:8px 0}.gf-tabs .gf-b{flex:1 1 auto}
.gf-card{background:var(--card);border:1px solid var(--line);border-radius:6px;padding:8px 10px;margin-bottom:8px}
.gf-h{display:flex;flex-wrap:wrap;gap:6px;align-items:center}.gf-h b{font-size:1.15em;overflow-wrap:anywhere}
.gf-chip{display:inline-block;padding:1px 8px;border:1px solid currentColor;border-radius:99px;font-size:.85em;color:var(--dim);overflow-wrap:anywhere}
.gf-chip.ok{color:var(--ok)}.gf-chip.bad{color:var(--bad)}.gf-chip.busy{color:var(--busy)}.gf-chip.start{color:var(--start)}
button.gf-chip{min-height:44px;background:none;cursor:pointer;padding:0 12px}
.gf-row{display:block;width:100%;min-height:44px;text-align:left;padding:7px 4px;background:none;border:0;border-bottom:1px solid var(--line);cursor:pointer}
.gf-row>span{display:block;overflow-wrap:anywhere}.gf-row .sub,.gf-sub{color:var(--dim);font-size:.9em}
.gf-row.open{background:var(--card)}div.gf-row{cursor:default}
.gf-det{padding:6px 4px 10px 10px;border-left:2px solid var(--line);margin:0 0 6px 4px}
.gf-sec{margin:12px 0 4px;color:var(--dim);display:flex;gap:8px;align-items:center;flex-wrap:wrap}
.gf-note{color:var(--dim);padding:6px 0;overflow-wrap:anywhere}.gf-note.bad{color:var(--bad)}
.gf pre,.gf-pre{margin:4px 0;padding:6px;background:var(--bg);border:1px solid var(--line);border-radius:6px;overflow-x:auto;white-space:pre-wrap;overflow-wrap:anywhere;max-height:none}
.gf-diff{margin:4px 0;border:1px solid var(--line);border-radius:6px;background:var(--bg);font-size:.88em;overflow-x:auto}
.gf-diff div{white-space:pre-wrap;overflow-wrap:anywhere;padding:0 6px;min-height:1.3em}
.gf-diff .add{background:rgba(95,207,128,.14);color:var(--ok)}.gf-diff .del{background:rgba(255,107,107,.14);color:var(--bad)}
.gf-diff .hunk{color:var(--start)}.gf-diff .meta,.gf-diff .file{color:var(--dim)}.gf-diff .file{padding-top:4px}
.gf-g{display:flex;gap:6px;align-items:flex-start;min-height:44px;width:100%;text-align:left;background:none;border:0;border-bottom:1px solid var(--line);padding:2px 4px;cursor:pointer}
.gf-g.plain{cursor:default}.gf-lane{flex:none;white-space:pre;font-weight:700;line-height:1.45}.gf-gt{flex:1 1 0;overflow-wrap:anywhere;padding-top:1px}
.gf-gt .sha{color:var(--dim);margin-right:6px}
.gf-bar{display:flex;height:8px;gap:2px;margin-top:3px}.gf-bar i{display:block;border-radius:2px;min-width:2px}
`;

// ---------- state ----------
const A = (own.arg || "").split("|");
const S = { path: A[0] || "", view: "", epoch: 0, recent: [], logMode: "list", logN: 30, changeRef: "", ciRef: "", head: "" };
const VIEWS = { status: "Status", log: "Log", branches: "Branches", changes: "Changes", gate: "Gate", audit: "Audit", ci: "CI" };

root.textContent = "";
const sty = h("style"); sty.textContent = STYLE;
const pathIn = h("input", { className: "gf-in", type: "text", placeholder: "path of a local git repository", value: S.path, spellcheck: false, autocapitalize: "off", autocomplete: "off", title: "Folder of a git repository on the machine that runs the gateway" });
const openBtn = h("button", { className: "gf-b", textContent: "Open", title: "Read this repository" });
const recent = h("div", { className: "gf-top" });
const card = h("div", { className: "gf-card" });
const tabs = h("div", { className: "gf-tabs" });
const box = h("div");
root.append(sty, h("div", { className: "gf" }, h("div", { className: "gf-top" }, pathIn, openBtn), recent, card, tabs, box,
  note("Read only: nothing here changes the repository. Commit, push and the rest go through an agent with confirm=true.")));

const tabBtn = {};
for (const k in VIEWS) { tabBtn[k] = h("button", { className: "gf-b", textContent: VIEWS[k], onclick: () => go(k) }); tabs.append(tabBtn[k]); }

// ---------- calls ----------
async function call(tool, args) {
  const a = { ...args }; if (S.path) a.path = S.path;
  const r = await own.call(tool, a);
  if (r.isError) throw new Error(r.text);
  return r.text;
}
const repo = async (args) => parseJson(await call("repo", { ...args, as: "json" }), "repo " + args.action);
// run a loader only while it is still the current one; a late answer for an older repo or tab is dropped
function run(target, fn) {
  const my = S.epoch; target.textContent = ""; target.append(note("…"));
  fn().then((nodes) => { if (my !== S.epoch) return; target.textContent = ""; target.append(...[].concat(nodes)); },
    (e) => { if (my !== S.epoch) return; target.textContent = ""; target.append(note(e.message, true)); });
}

// ---------- shared pieces ----------
function filesList(files, onpick, kind) {
  const wrap = h("div");
  if (!files.length) return note("no files");
  for (const f of files.slice(0, 300)) {
    const p = f.path ?? f.file ?? "";
    const det = h("div", { className: "gf-det" }); det.hidden = true;
    const row = h("button", { className: "gf-row", onclick: () => { row.classList.toggle("open"); det.hidden = !det.hidden; if (!det.hidden && !det.firstChild) onpick(p, det); } },
      h("span", { textContent: p }),
      h("span", { className: "sub", textContent: f.binary ? "binary" : `+${num(f.added)} −${num(f.removed)}${f.hunks ? "  ·  " + f.hunks + " hunk" + (f.hunks > 1 ? "s" : "") : ""}` }));
    wrap.append(row, det);
  }
  if (files.length > 300) wrap.append(note(`${files.length - 300} more files not shown`));
  return wrap;
}
function patchView(text, empty) {
  const lines = classifyPatch(text), box2 = h("div", { className: "gf-diff" });
  if (!String(text).trim()) return note(empty || "no changes in this file");
  for (const l of lines.slice(0, 1500)) box2.append(h("div", { className: l.k, textContent: l.t === "" ? " " : l.t }));
  if (lines.length > 1500) box2.append(h("div", { className: "meta", textContent: `… ${lines.length - 1500} more lines not shown` }));
  return box2;
}

// ---------- status card (always visible) ----------
function loadCard() {
  const my = S.epoch;
  repo({ action: "status" }).then((s) => {
    if (my !== S.epoch) return;
    S.head = s.head || "";
    card.textContent = "";
    const top = h("div", { className: "gf-h" }, h("b", { textContent: s.head || "(no branch)" }));
    if (s.upstream) top.append(chip("↑" + num(s.ahead) + " ahead", num(s.ahead) ? "busy" : "", "commits not on " + s.upstream), chip("↓" + num(s.behind) + " behind", num(s.behind) ? "bad" : "", "commits on " + s.upstream + " that this branch lacks"), h("span", { className: "gf-sub", textContent: "of " + s.upstream }));
    else top.append(chip("no upstream", "busy", "this branch does not track a remote branch"));
    card.append(top);
    const st = h("div", { className: "gf-h" });
    if (s.state) st.append(chip("in progress: " + s.state + (s.state_detail ? " (" + s.state_detail + ")" : ""), "bad", "an operation waits for you or an agent to finish or abort it"));
    for (const [k, n, t] of [["staged", (s.staged || []).length, "ok"], ["changed", (s.changed || []).length, "busy"], ["untracked", (s.untracked || []).length, ""], ["conflicts", (s.conflicts || []).length, "bad"]]) {
      if (n) st.append(h("button", { className: "gf-chip " + t, textContent: n + " " + k, title: "Open the changes", onclick: () => go(k === "untracked" || k === "conflicts" ? "status" : "changes") }));
    }
    if (!st.firstChild) st.append(chip("clean", "ok", "no staged, changed or untracked files"));
    card.append(st);
    S.status = s;
    if (S.view === "status") renderStatus(s);
  }, (e) => { if (my !== S.epoch) return; card.textContent = ""; card.append(note(e.message, true)); S.status = null; if (S.view === "status") box.textContent = ""; });
}

// ---------- views ----------
function renderStatus(s) {
  const out = [];
  const grp = (name, items, t) => {
    if (!items || !items.length) return;
    out.push(h("div", { className: "gf-sec" }, h("b", { textContent: name }), chip(String(items.length), t)));
    for (const it of items.slice(0, 80)) {
      const m = name !== "untracked" ? /^(\S{1,2}) (.*)$/.exec(it) : null;
      out.push(h("div", { className: "gf-row", css: {} }, m ? h("span", { textContent: m[1] + "  " + m[2] }) : h("span", { textContent: it })));
    }
    if (items.length > 80) out.push(note(`${items.length - 80} more not shown`));
  };
  grp("conflicts", s.conflicts, "bad"); grp("staged", s.staged, "ok"); grp("changed", s.changed, "busy"); grp("untracked", s.untracked, "");
  if (!out.length) out.push(note("Nothing staged, changed or untracked."));
  const more = h("div");
  out.push(more);
  box.textContent = ""; box.append(...out);
  const my = S.epoch;
  Promise.all([repo({ action: "remotes" }), repo({ action: "conflicts" })]).then(([r, c]) => {
    if (my !== S.epoch || S.view !== "status") return;
    if ((c.files || []).length) {
      more.append(h("div", { className: "gf-sec" }, h("b", { textContent: "conflicted files" })));
      for (const f of c.files) more.append(h("div", { className: "gf-row" }, h("span", { textContent: f.file }), h("span", { className: "sub", textContent: num(f.hunks) + " conflict hunk(s); markers at line " + (f.markers || []).map((m) => m.line).join(", ") })));
    }
    more.append(h("div", { className: "gf-sec" }, h("b", { textContent: "remotes" })));
    for (const x of r.remotes || []) more.append(h("div", { className: "gf-row" }, h("span", { textContent: x.name + "  " + x.url }), h("span", { className: "sub", textContent: x.provider ? x.provider + (x.host ? " · " + x.host : "") : "not a known forge host" })));
    if (!(r.remotes || []).length) more.append(note("no remotes"));
  }, () => {});
}

function commitDetail(sha, det) {
  run(det, async () => {
    const j = await repo({ action: "show", ref: sha });
    return [h("pre", { textContent: j.message || "" }), h("div", { className: "gf-sub", textContent: `${j.author || "?"} · ${j.date || ""} · ${num(j.files_total)} files +${num(j.added)} −${num(j.removed)}` }),
      filesList(j.files || [], (p, d) => run(d, async () => { const x = await repo({ action: "show", ref: sha, file: p }); return patchView(x.patch, "no textual changes in this file"); }))];
  });
}
function commitRow(c) {
  const det = h("div", { className: "gf-det" }); det.hidden = true;
  const row = h("button", { className: "gf-row", onclick: () => { row.classList.toggle("open"); det.hidden = !det.hidden; if (!det.hidden && !det.firstChild) commitDetail(c.sha || c.short, det); } },
    h("span", { textContent: c.subject }), h("span", { className: "sub", textContent: `${c.short} · ${c.author} · ${c.date}` }));
  return [row, det];
}

function viewLog() {
  const bar = h("div", { className: "gf-top" });
  const body = h("div");
  const sel = h("select", { className: "gf-sel", title: "How many commits", onchange: () => { S.logN = +sel.value; load(); } });
  for (const n of [15, 30, 60, 120]) { const o = h("option", { value: String(n), textContent: n + " commits" }); o.selected = n === S.logN; sel.append(o); }
  for (const m of ["list", "graph"]) bar.append(h("button", { className: "gf-b" + (S.logMode === m ? " on" : ""), textContent: m, title: m === "graph" ? "ASCII lanes of every branch" : "newest first, current branch", onclick: () => { S.logMode = m; viewLog(); } }));
  bar.append(sel);
  box.textContent = ""; box.append(bar, body);
  function load() {
    run(body, async () => {
      if (S.logMode === "list") {
        const j = await repo({ action: "log", n: S.logN }), out = [];
        for (const c of j.commits || []) out.push(...commitRow(c));
        return out.length ? out : note("no commits");
      }
      const text = await call("repo", { action: "graph", n: S.logN }), out = [];
      for (const l of text.split("\n")) {
        if (!l) continue;
        const g = splitGraph(l);
        const lane = h("span", { className: "gf-lane" });
        [...g.lane].forEach((ch, i) => lane.append(h("span", { css: { color: LANES[Math.floor(i / 2) % LANES.length] }, textContent: ch })));
        const t = h("span", { className: "gf-gt" });
        if (g.sha) t.append(h("span", { className: "sha", textContent: g.sha }));
        for (const r of g.refs) t.append(chip(r.name, r.kind === "head" ? "ok" : r.kind === "remote" ? "start" : r.kind === "tag" ? "busy" : "", r.kind), " ");
        t.append(g.subject);
        if (g.commit) {
          const det = h("div", { className: "gf-det" }); det.hidden = true;
          const row = h("button", { className: "gf-g", onclick: () => { det.hidden = !det.hidden; if (!det.hidden && !det.firstChild) commitDetail(g.sha, det); } }, lane, t);
          out.push(row, det);
        } else out.push(h("div", { className: "gf-g plain" }, lane, t));
      }
      return out.length ? out : note("no commits");
    });
  }
  load();
}

function viewBranches() {
  const body = h("div"); box.textContent = ""; box.append(body);
  run(body, async () => {
    const [b, st] = await Promise.all([repo({ action: "branches", n: 100 }), repo({ action: "stash" })]);
    const out = [h("div", { className: "gf-sec" }, h("b", { textContent: "branches" }), h("span", { textContent: b.base ? "compared with " + b.base : "no main or master to compare with" }))];
    const max = Math.max(1, ...(b.branches || []).map((x) => Math.max(num(x.ahead), num(x.behind))));
    for (const x of b.branches || []) {
      const det = h("div", { className: "gf-det" }); det.hidden = true;
      const head = h("span", {}, h("b", { textContent: x.name }), " ");
      if (x.current) head.append(chip("current", "ok"), " ");
      if (x.ahead != null || x.behind != null) head.append(chip("+" + num(x.ahead), num(x.ahead) ? "busy" : "", "commits on this branch that " + b.base + " lacks"), " ", chip("−" + num(x.behind), num(x.behind) ? "bad" : "", "commits on " + b.base + " that this branch lacks"));
      if (x.upstream) head.append(" ", chip(x.upstream + (x.track ? " " + x.track : ""), "start"));
      const bar = h("span", { className: "gf-bar" }, h("i", { css: { width: Math.round((num(x.ahead) / max) * 45) + "%", background: "var(--busy)" } }), h("i", { css: { width: Math.round((num(x.behind) / max) * 45) + "%", background: "var(--bad)" } }));
      const row = h("button", { className: "gf-row", onclick: () => { row.classList.toggle("open"); det.hidden = !det.hidden; if (!det.hidden && !det.firstChild) compareDetail(x.name, b.base, det); } },
        head, h("span", { className: "sub", textContent: `${x.sha} · ${x.date} · ${x.subject}` }), (x.ahead || x.behind) ? bar : null);
      out.push(row, det);
    }
    if (!(b.branches || []).length) out.push(note("no branches"));
    out.push(h("div", { className: "gf-sec" }, h("b", { textContent: "stashes" }), chip(String(num(st.total)))));
    for (const s of st.stashes || []) out.push(h("div", { className: "gf-row" }, h("span", { textContent: s.name + "  " + s.subject }), h("span", { className: "sub", textContent: s.date })));
    if (!(st.stashes || []).length) out.push(note("no stashes"));
    return out;
  });
}
function compareDetail(name, base, det) {
  run(det, async () => {
    if (name === base) return note("this is the base branch");
    const j = await repo({ action: "compare", ref: name, n: 40 });
    const out = [h("div", { className: "gf-sub", textContent: `${j.from}..${j.to}: ${num(j.ahead)} ahead, ${num(j.behind)} behind` })];
    for (const c of j.commits || []) out.push(h("div", { className: "gf-row" }, h("span", { textContent: c.subject }), h("span", { className: "sub", textContent: `${c.short} · ${c.author} · ${c.date}` })));
    if ((j.files || []).length) out.push(h("div", { className: "gf-sec" }, h("b", { textContent: "files since the fork point" })), filesList(j.files, (p, d) => d.append(note("open the commit in the Log to read a patch"))));
    return out;
  });
}

function viewChanges() {
  const bar = h("div", { className: "gf-top" }), body = h("div");
  for (const [k, l, tip] of [["", "all vs HEAD", "staged and unstaged together"], ["staged", "staged", "what the next commit contains"]]) bar.append(h("button", { className: "gf-b" + (S.changeRef === k ? " on" : ""), textContent: l, title: tip, onclick: () => { S.changeRef = k; viewChanges(); } }));
  box.textContent = ""; box.append(bar, body);
  run(body, async () => {
    const ref = S.changeRef ? { ref: S.changeRef } : {};
    const [d, hk] = await Promise.all([repo({ action: "diff", ...ref }), repo({ action: "hunks", ...ref })]);
    const per = {}; for (const x of hk.hunks || []) (per[x.file] ||= []).push(x);
    const files = (d.files || []).map((f) => ({ ...f, hunks: (per[f.path] || []).length }));
    const out = [h("div", { className: "gf-sec" }, h("b", { textContent: S.changeRef ? "staged" : "changed against HEAD" }), chip(`${num(d.files_total)} files`), chip("+" + num(d.added), "ok"), chip("−" + num(d.removed), "bad"), chip(num(hk.total) + " " + (S.changeRef ? "staged" : "unstaged") + " hunks", ""))];
    out.push(filesList(files, (p, det) => {
      const hs = per[p] || [];
      if (hs.length) det.append(...hs.map((x) => h("div", { className: "gf-sub", textContent: `${x.at}  +${num(x.added)} −${num(x.removed)}  ${x.preview}  [${x.id}]` })));
      const holder = h("div"); det.append(holder);
      run(holder, async () => patchView((await repo({ action: "diff", file: p, ...ref })).patch));
    }));
    if (!files.length) out.push(note(S.changeRef ? "nothing staged" : "no changes against HEAD (untracked files are listed under Status)"));
    return out;
  });
}

function viewGate() {
  const out = h("div"); box.textContent = ""; box.append(
    h("div", { className: "gf-card" }, h("div", { className: "gf-sub", textContent: "Asks gitforge for the plan of a push without confirm. That runs publish-check over the working tree, the history and the unpushed commits, which can take a while, and adds one dry-run line to the audit. Nothing is pushed." }),
      h("button", { className: "gf-b", textContent: "Run the push check", onclick: () => run(out, async () => gateNodes(parseGate(await call("change", { action: "push" })))) })), out);
}
function gateNodes(g) {
  const out = [];
  const head = h("div", { className: "gf-h" }, chip({ none: "nothing to push", blocked: "BLOCKED", clean: "clean", unchecked: "check did not run", plan: "plan" }[g.state], { none: "", blocked: "bad", clean: "ok", unchecked: "busy", plan: "" }[g.state]));
  if (g.title) head.append(h("span", { textContent: g.title }));
  out.push(h("div", { className: "gf-card" }, head));
  if (g.commits.length) { out.push(h("div", { className: "gf-sec" }, h("b", { textContent: "commits that would go" }))); for (const c of g.commits) out.push(h("div", { className: "gf-row" }, h("span", { textContent: c }))); }
  if (g.blocked) out.push(h("div", { className: "gf-sec" }, h("b", { textContent: "why it is blocked" })), note(g.blocked, true));
  if (g.findings.length) { out.push(h("div", { className: "gf-sec" }, h("b", { textContent: "findings" }), chip(String(g.findings.length + (g.more ? num(g.more) : 0)), "bad"))); for (const f of g.findings) out.push(h("div", { className: "gf-row" }, h("span", { textContent: f.text }), h("span", { className: "sub", textContent: f.kind }))); if (g.more) out.push(note(`${g.more} more not listed`)); }
  for (const n of g.notes) out.push(note(n));
  return out;
}

function viewAudit(page) {
  page = page > 1 ? page : 1;
  const body = h("div"); box.textContent = ""; box.append(body);
  run(body, async () => {
    let j;
    try { j = await repo({ action: "audit", limit: 20, page }); } catch (e) {
      if (/unknown action/.test(e.message)) return [note("This gitforge build has no audit view: `repo` does not know the action audit, so the tail of audit.jsonl cannot be read from here. The file is written (one JSON line per commit, push and rewrite, dry runs included) in the gitforge state folder.", true)];
      throw e;
    }
    const rows = auditRows(j); // the server sends the newest line first
    if (!rows.length) return note(page > 1 ? "no audit lines on this page" : "no audit lines yet");
    const out = rows.map((r) => h("div", { className: "gf-row" }, h("span", {}, chip(r.action, r.blocked ? "bad" : ""), " ", r.dry ? chip("dry run") : chip("done", "ok"), r.blocked ? [" ", chip("blocked", "bad")] : null, r.accepted.length ? [" ", chip("accepted " + r.accepted.length, "busy")] : null),
      h("span", { className: "sub", textContent: `${when(r.ts)} · ${r.repo}${r.branch ? " · " + r.branch : ""}${r.blockedIds.length ? " · blocked: " + r.blockedIds.join(", ") : ""}${r.accepted.length ? " · accepted: " + r.accepted.join(", ") : ""}${r.reason ? " · reason: " + r.reason : ""}${r.detail ? " · " + r.detail : ""}` })));
    const total = num(j.total), next = num(j.next_page);
    out.push(note(`page ${page}, ${rows.length} of ${total || rows.length} lines, newest first`));
    const nav = h("div", { className: "gf-top" });
    if (page > 1) nav.append(h("button", { className: "gf-b", textContent: "newer", onclick: () => viewAudit(page - 1) }));
    if (next) nav.append(h("button", { className: "gf-b", textContent: "older", onclick: () => viewAudit(next) }));
    if (nav.children.length) out.push(nav);
    return out;
  });
}

function viewCi() {
  const ref = h("input", { className: "gf-in", type: "text", placeholder: "branch, tag or sha (empty: the provider's latest runs)", value: S.ciRef || S.head, spellcheck: false, autocapitalize: "off", autocomplete: "off" });
  const out = h("div");
  const go2 = () => { S.ciRef = ref.value.trim(); run(out, async () => ciNodes(parseJson(await call("forge", { action: "ci", as: "json", n: 10, ...(S.ciRef ? { ref: S.ciRef } : {}) }), "forge ci"))); };
  ref.onkeydown = (e) => { if (e.key === "Enter") go2(); };
  box.textContent = ""; box.append(h("div", { className: "gf-card" }, h("div", { className: "gf-sub", textContent: "Asks GitHub or GitLab (chosen from the remote of this repository) for the runs of a ref. It uses your rate limit; the cost is shown below." }), h("div", { className: "gf-top" }, ref, h("button", { className: "gf-b", textContent: "Load CI", onclick: go2 }))), out);
}
function ciNodes(j) {
  const out = [], runs = j.runs || [];
  const head = h("div", { className: "gf-h" }, h("b", { textContent: (j.project || "") + (j.ref ? " @ " + j.ref : "") }), chip(j.provider || "?"));
  if (j.latest) head.append(chip("latest: " + j.latest.result, tone(j.latest.result)));
  out.push(h("div", { className: "gf-card" }, head));
  if (j.checks) { const c = h("div", { className: "gf-h" }, h("span", { className: "gf-sub", textContent: "checks of the newest commit:" })); for (const k in j.checks.counts || {}) c.append(chip(j.checks.counts[k] + " " + k, tone(k))); if ((j.checks.failed || []).length) c.append(h("span", { className: "gf-sub", textContent: "failed: " + j.checks.failed.join(", ") })); out.push(h("div", { className: "gf-card" }, c)); }
  for (const r of runs) {
    const det = h("div", { className: "gf-det" }); det.hidden = true;
    const row = h("button", { className: "gf-row", onclick: () => { row.classList.toggle("open"); det.hidden = !det.hidden; if (!det.hidden && !det.firstChild) run(det, async () => runNodes(parseJson(await call("forge", { action: "ci", as: "json", id: String(r.id), ...(S.ciRef ? { ref: S.ciRef } : {}) }), "forge ci"))); } },
      h("span", {}, chip(r.result, tone(r.result)), " ", r.name || "run " + r.id), h("span", { className: "sub", textContent: `${r.branch || ""} · ${String(r.sha || "").slice(0, 7)} · ${r.created || ""}` }));
    out.push(row, det);
  }
  if (!runs.length) out.push(note("no runs"));
  if (j.spent) out.push(note(j.spent));
  return out;
}
function runNodes(j) {
  const out = [];
  for (const x of j.jobs || []) out.push(h("div", { className: "gf-row" }, h("span", {}, chip(x.result, tone(x.result)), " ", x.name), (x.failed_step || x.stage) ? h("span", { className: "sub", textContent: x.failed_step ? "failed step: " + x.failed_step : "stage " + x.stage }) : null));
  if (j.failed_job) out.push(h("div", { className: "gf-sub", textContent: "log of " + j.failed_job.name + " (text from the forge, untrusted):" }), h("pre", { textContent: j.failed_job.log_tail || "" }));
  if (!out.length) out.push(note("no jobs"));
  return out;
}

// ---------- navigation ----------
const VIEWFN = { status: () => S.status ? renderStatus(S.status) : (box.textContent = "", box.append(note("…"))), log: viewLog, branches: viewBranches, changes: viewChanges, gate: viewGate, audit: viewAudit, ci: viewCi };
function go(k) {
  if (!VIEWFN[k]) k = "status";
  S.view = k; S.epoch++;
  for (const n in tabBtn) tabBtn[n].classList.toggle("on", n === k);
  loadCard();
  if (k !== "status") VIEWFN[k]();
}
function openRepo(p) {
  S.path = String(p ?? "").trim(); pathIn.value = S.path;
  if (S.path && !S.recent.includes(S.path)) { S.recent.unshift(S.path); S.recent.length = Math.min(S.recent.length, 5); }
  recent.textContent = "";
  for (const r of S.recent) recent.append(h("button", { className: "gf-chip start", textContent: short(r.split("/").filter(Boolean).pop() || r, 24), title: r, onclick: () => openRepo(r) }));
  S.status = null; S.ciRef = ""; go(S.view || "status");
}
openBtn.onclick = () => openRepo(pathIn.value);
pathIn.onkeydown = (e) => { if (e.key === "Enter") openRepo(pathIn.value); };
own.on("show", () => go(S.view || "status"));
S.view = VIEWFN[A[1]] ? A[1] : "status";
openRepo(S.path);
if (typeof __test !== "undefined") __test.GF = { short, parseJson, splitGraph, classifyPatch, parseGate, tone, auditRows, when, S, go, openRepo };
})();
