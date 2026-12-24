// graphify widget: a graph view of the code (files as nodes, like an Obsidian graph), plus overview, architecture, flow, search, SQL and module diagram.
// Pure JS and canvas, no library, no network; runs in the dashboard's sandboxed frame and `own.call` reaches only this server's tools.
// Links: #w-graphify (or #w-graphify/projects|WORDS) opens the projects page, WORDS is its search; #w-graphify/PROJECT opens that project; #w-graphify/PROJECT|TAB|TEXT opens a tab, TEXT is the search or the SQL (own.arg).
// Gotcha: the tools answer in text for a model. The file graph is read with `sql`, paged because one answer is cut at about 6000 characters
// (see sqlAll); the symbol graph comes from `map view=graph.json`, already ranked and cut, in structuredContent because the gateway cuts long
// text (see graphJson). Drawing stays under CAP nodes: above that folders are drawn as nodes and a click zooms into one, like `flow focus`.
// Everything is wrapped in a function because the frame's own script already owns some top-level names.
(() => {
"use strict";
const el = (t, a = {}, ...k) => { const e = document.createElement(t); for (const x in a) x === "style" ? (e.style.cssText = a[x]) : (e[x] = a[x]); e.append(...k.flat().filter((y) => y != null && y !== false)); return e; };
const TOUCH = "min-height:44px;min-width:44px";
const $ = (s) => root.querySelector(s), V = (n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim();
const projBox = el("input", { type: "text", id: "proj", placeholder: "project folder (indexed on first use) or name of an indexed one", title: "Any folder with code. It is indexed the first time and refreshed when files change.", style: "flex:1;min-width:0;margin:0;" + TOUCH });
projBox.setAttribute("list", "pl"); // `list` is read only as a property
root.append(
  el("div", { style: "display:flex;gap:.5em;margin-bottom:.6em;flex-wrap:wrap" }, projBox, el("datalist", { id: "pl" }), el("button", { className: "a", id: "go", textContent: "open", title: "Index (only changed files are parsed) and show the project", style: TOUCH })),
  el("div", { id: "nav", style: "display:flex;gap:.4em;margin-bottom:.6em;flex-wrap:wrap" }),
  el("div", { id: "view" }));
const TABS0 = ["graph", "overview", "architecture", "flow", "search", "sql", "diagram"];
const [a0, a1, a2] = (own.arg || "").split("|");
const onPage = !a0 || a0 === "projects"; // no argument or `projects`: the projects page
let proj = onPage ? "" : a0, tab = onPage ? "projects" : TABS0.includes(a1) ? a1 : "graph", pre0 = a2 || "";
const call = (tool, args = {}) => own.call(tool, proj ? { project: proj, ...args } : args);
const pre = (t) => el("pre", { textContent: t });
const note = (t, bad) => el("div", { className: "kv", style: bad ? "color:var(--bad)" : "", textContent: t });
const short = (s, n) => (s.length > n ? s.slice(0, n - 1) + "…" : s);
const TABS = {
  projects: "every project: indexed ones with their counts, git repositories on disk that have no graph yet, one click to index or open",
  graph: "the project as a graph: files are nodes, size = how connected, colour = module. Drag, zoom, hover to see neighbours, click for details",
  overview: "one screen: languages, modules (communities), most used symbols",
  architecture: "how the project is built: manifests, entry points, layers, cycles, hubs, flow out of the entry point",
  flow: "gitdiagram style: how files and folders use each other, drawn in layers (click a folder to zoom in)",
  search: "find a symbol, then read its source and see who uses it, as a small graph and as text",
  sql: "ask the graph anything with SQL (read only)",
  diagram: "architecture: modules and how much they use each other",
};
for (const k in TABS) $("#nav").append(el("button", { className: "a", style: TOUCH, textContent: k, title: TABS[k], onclick: () => show(k) }));

if (tab !== "projects") own.call("projects").then((r) => { if (!r.isError) { P.idx = parseTsv(r.text).rows; fillList(); } }, () => {}); // only the names for the box
$("#proj").value = proj;
$("#go").onclick = () => { proj = $("#proj").value.trim(); show(tab === "projects" ? "graph" : tab); };
$("#proj").onkeydown = (e) => { if (e.key === "Enter") $("#go").onclick(); };

async function run(box, tool, args, render) {
  box.textContent = "…";
  try { const r = await call(tool, args); box.textContent = ""; box.append(r.isError ? el("pre", { textContent: r.text, style: "color:var(--busy)" }) : render(r.text)); }
  catch (e) { box.textContent = e.message; }
}

let cur = null; // the force graph on screen, stopped when the tab changes
function show(t) {
  tab = t; const v = $("#view"); v.textContent = "";
  if (cur) { cur.destroy(); cur = null; }
  for (const b of $("#nav").children) b.style.opacity = b.textContent === t ? 1 : 0.6;
  if (!proj && t !== "projects") { v.append(note("enter a project folder above")); return; }
  ({ projects: projectsTab, graph: graphTab, overview, architecture, flow, search, sql, diagram })[t](v);
  pre0 = "";
}
own.on("show", () => { theme(); if (cur) cur.wake(); });

// ---------------------------------------------------------------- projects: every project, indexed or not, one list
// `projects` gives the indexed ones (root first, then counts), `projects action=discover` the git repositories under the configured roots
// that have no graph. A repository is indexed one at a time (`action=index` refuses a folder over the size cap and says the numbers).
// Everything drawn is textContent; a row is a card, because a table of eight columns does not fit a 360 px screen.
const MAXBATCH = 60, RANK = { indexed: 0, local: 1, remote: 2 }, SOURCES = { all: "all", indexed: "indexed", local: "not indexed", remote: "remote" };
const SORTS = {
  "state, name": (a, b) => RANK[a.state] - RANK[b.state] || a.name.localeCompare(b.name),
  name: (a, b) => a.name.localeCompare(b.name),
  "last indexed": (a, b) => b.at - a.at || a.name.localeCompare(b.name),
  "last changed": (a, b) => b.touched - a.touched || a.name.localeCompare(b.name),
  files: (a, b) => b.files - a.files || a.name.localeCompare(b.name),
  size: (a, b) => b.bytes - a.bytes || a.name.localeCompare(b.name),
};
const P = { idx: [], disc: [], notes: [], err: "", loaded: false, busy: false, stop: false, confirm: 0, prog: "", sort: "state, name", src: "all", q: a0 === "projects" ? a1 || "" : "", root: "", msgs: new Map(), done: new Set(), ui: null };
const fmtBytes = (n) => (n >= 1 << 30 ? (n / (1 << 30)).toFixed(1) + " GB" : n >= 1 << 20 ? (n / (1 << 20)).toFixed(1) + " MB" : n >= 1024 ? Math.round(n / 1024) + " KB" : n + " B");
const ago = (s) => (s < 0 ? "0 s" : s < 90 ? s + " s" : s < 5400 ? Math.round(s / 60) + " min" : s < 129600 ? Math.round(s / 3600) + " h" : Math.round(s / 86400) + " d");
const nowS = () => Math.floor(Date.now() / 1000);
// tab separated text with a header line: rows as objects by column name, lines that start with # kept apart as notes
function parseTsv(text) {
  const L = String(text || "").split("\n").filter(Boolean), head = (L[0] || "").split("\t");
  return { rows: L.slice(1).filter((l) => l[0] !== "#").map((l) => { const c = l.split("\t"); return Object.fromEntries(head.map((k, i) => [k, c[i] ?? ""])); }), notes: L.filter((l) => l[0] === "#").map((l) => l.replace(/^#\s*/, "")) };
}
const num = (x) => { const n = Number(x); return Number.isFinite(n) ? n : 0; };
function projRows() {
  const have = new Set(P.idx.map((r) => r.root));
  const idx = P.idx.map((r) => ({ state: "indexed", name: r.name || r.root.split("/").pop(), root: r.root, files: num(r.files), symbols: r.symbols !== undefined ? num(r.symbols) : Math.max(0, num(r.nodes) - num(r.files)), // an older server has no symbols column: its nodes include one per file
    edges: num(r.edges), secrets: num(r.secrets), at: num(r.at), bytes: num(r.bytes), commit: r.commit || "", touched: 0 }));
  const loc = P.disc.filter((r) => !have.has(r.path) && !P.done.has(r.path)).map((r) => ({ state: "local", name: r.name || r.path.split("/").pop(), root: r.path, files: 0, symbols: 0, edges: 0, secrets: 0, at: 0, bytes: 0, commit: "", touched: num(r.touched) }));
  return [...idx, ...loc];
}
function visible() {
  const words = P.q.toLowerCase().split(/\s+/).filter(Boolean);
  return projRows().filter((r) => (P.src === "all" || r.state === P.src) && words.every((w) => (r.name + " " + r.root).toLowerCase().includes(w))).sort(SORTS[P.sort] || SORTS.name);
}
function metrics(r) {
  if (r.state === "indexed") return [r.files + " files", r.symbols + " symbols", r.edges + " edges", r.secrets + " secrets", fmtBytes(r.bytes), r.at ? "indexed " + ago(nowS() - r.at) + " ago" : "", r.commit].filter(Boolean).join(" · ");
  return "no graph yet" + (r.touched ? " · repository touched " + ago(nowS() - r.touched) + " ago" : "");
}
function fillList() { const dl = $("#pl"); dl.textContent = ""; for (const r of P.idx) dl.append(el("option", { value: r.root })); }
async function loadAll(refresh) {
  P.err = ""; P.busy = true; paint();
  const [a, b] = await Promise.all([
    own.call("projects").catch((e) => ({ isError: true, text: e.message })),
    own.call("projects", { action: "discover", force: !!refresh, ...(P.root ? { path: P.root } : {}) }).catch((e) => ({ isError: true, text: e.message })),
  ]);
  if (a.isError) P.err = a.text; else { P.idx = parseTsv(a.text).rows; fillList(); }
  if (b.isError) { P.disc = []; P.notes = []; P.err = (P.err ? P.err + "\n" : "") + b.text; } else { const d = parseTsv(b.text); P.disc = d.rows; P.notes = d.notes; }
  P.loaded = true; P.busy = false; P.done.clear(); paint();
}
async function reloadIndexed() {
  const a = await own.call("projects").catch((e) => ({ isError: true, text: e.message }));
  if (!a.isError) { P.idx = parseTsv(a.text).rows; fillList(); }
}
// one repository: true when it now has a graph; the refusal of the size cap (or any error) stays on its card
async function indexOne(r, quiet) {
  P.msgs.set(r.root, "indexing…"); paint();
  let ok = false;
  try {
    const x = await own.call("projects", { action: "index", path: r.root });
    if (x.isError) P.msgs.set(r.root, x.text); else { P.msgs.delete(r.root); P.done.add(r.root); ok = true; }
  } catch (e) { P.msgs.set(r.root, e.message); }
  if (!quiet) await reloadIndexed();
  paint(); return ok;
}
async function indexAll() {
  const todo = visible().filter((r) => r.state === "local").slice(0, MAXBATCH);
  if (!todo.length) { P.prog = "nothing to index in this view"; paint(); return; }
  if (P.confirm !== todo.length) { P.confirm = todo.length; paint(); return; }
  P.confirm = 0; P.busy = true; P.stop = false;
  let ok = 0, bad = 0;
  for (const [i, r] of todo.entries()) {
    if (P.stop) break;
    P.prog = "indexing " + (i + 1) + " of " + todo.length + ": " + r.name; paint();
    (await indexOne(r, true)) ? ok++ : bad++;
  }
  P.prog = ok + " indexed, " + bad + " refused or failed" + (P.stop ? ", stopped" : ""); P.busy = false;
  await reloadIndexed(); paint();
}
function openProject(r) { proj = r.root; $("#proj").value = proj; show("graph"); }
function paint() {
  const u = P.ui; if (!u || !u.list.parentNode) return;
  const rows = visible(), all = projRows(), nIdx = all.filter((r) => r.state === "indexed").length, nLoc = all.length - nIdx, nTodo = Math.min(rows.filter((r) => r.state === "local").length, MAXBATCH);
  u.scan.textContent = P.busy && !P.prog ? "scanning…" : "scan"; u.scan.disabled = P.busy;
  u.all.textContent = P.confirm ? "index " + P.confirm + " repos, one at a time? click again" : "index all (" + nTodo + ")"; u.all.disabled = P.busy || !nTodo;
  u.stop.style.display = P.busy && P.prog ? "" : "none";
  u.status.textContent = P.loaded ? all.length + " projects: " + nIdx + " indexed, " + nLoc + " not indexed; showing " + rows.length + (P.prog ? ". " + P.prog : "") : "loading…";
  u.notes.textContent = P.notes.join(" | ");
  u.err.textContent = P.err; u.err.style.display = P.err ? "" : "none";
  u.list.textContent = "";
  for (const r of rows) {
    const m = P.msgs.get(r.root), col = r.state === "indexed" ? "var(--ok)" : "var(--dim)";
    u.list.append(el("div", { style: "border:1px solid var(--line);border-radius:6px;padding:.4em .5em;margin-bottom:.4em;display:flex;gap:.5em;align-items:center;flex-wrap:wrap" },
      el("div", { style: "flex:1;min-width:0" },
        el("div", { style: "overflow-wrap:anywhere" }, el("b", { textContent: r.name }), " ", el("span", { className: "kv", style: "color:" + col, textContent: SOURCES[r.state] })),
        el("div", { className: "kv", style: "overflow-wrap:anywhere", textContent: r.root }),
        el("div", { className: "kv", style: "overflow-wrap:anywhere", textContent: metrics(r) }),
        m && el("div", { className: "kv", style: "overflow-wrap:anywhere;color:var(--busy)", textContent: m })),
      r.state === "indexed"
        ? el("button", { className: "a", style: TOUCH, textContent: "open", title: "show the graph of " + r.name, onclick: () => openProject(r) })
        : el("button", { className: "a", style: TOUCH, textContent: "index", title: "parse " + r.name + " into a graph (refused over the size cap)", disabled: P.busy, onclick: () => indexOne(r) })));
  }
  if (P.loaded && !rows.length) u.list.append(note(all.length ? "nothing matches the search and filter" : "no projects found: set a folder above or roots in the graphify config"));
}
function projectsTab(v) {
  const sel = (opts, cur, on, title) => { const s = el("select", { style: TOUCH + ";flex:1;min-width:0;margin:0", title, onchange: () => on(s.value) }, Object.entries(opts).map(([k, t]) => el("option", { value: k, textContent: t }))); s.value = cur; return s; };
  const q = el("input", { type: "search", placeholder: "search name or path", value: P.q, style: TOUCH + ";flex:1;min-width:0;margin:0", oninput: () => { P.q = q.value; P.confirm = 0; paint(); } });
  const rootBox = el("input", { type: "text", placeholder: "folder to scan (empty: the configured roots)", value: P.root, title: "walks this folder for git repositories, never opens a file", style: TOUCH + ";flex:1;min-width:0;margin:0", onchange: () => { P.root = rootBox.value.trim(); } });
  const scan = el("button", { className: "a", style: TOUCH, textContent: "scan", title: "walk the folders again (a scan is kept for ten minutes)", onclick: () => { P.root = rootBox.value.trim(); loadAll(true); } });
  const all = el("button", { className: "a", style: TOUCH, title: "index every repository in this view, one at a time, up to " + MAXBATCH + "; a folder over the size cap is refused", onclick: indexAll });
  const stop = el("button", { className: "a", style: TOUCH + ";display:none", textContent: "stop", onclick: () => { P.stop = true; P.prog += " (stopping after this one)"; paint(); } });
  const bar = (...k) => el("div", { style: "display:flex;gap:.4em;margin-bottom:.4em;flex-wrap:wrap" }, ...k);
  const status = el("div", { className: "kv", style: "margin:.2em 0" }), notes = el("div", { className: "kv", style: "margin-bottom:.4em;overflow-wrap:anywhere" });
  const err = el("pre", { style: "color:var(--busy);display:none;white-space:pre-wrap;overflow-wrap:anywhere" }), list = el("div");
  v.append(bar(q), bar(sel(SOURCES, P.src, (x) => { P.src = x; P.confirm = 0; paint(); }, "which projects"), sel(Object.fromEntries(Object.keys(SORTS).map((k) => [k, k])), P.sort, (x) => { P.sort = x; paint(); }, "sort by")), bar(rootBox, scan), bar(all, stop), status, notes, err, list);
  P.ui = { list, status, notes, err, scan, all, stop };
  paint();
  if (!P.loaded && !P.busy) loadAll(false);
}

// ---------------------------------------------------------------- colours: from the dashboard's CSS variables, read again when the tab is shown
let C = {}, dark = true;
const c2 = document.createElement("canvas").getContext("2d");
const rgbOf = (c) => { c2.fillStyle = "#888"; c2.fillStyle = c || "#888"; const h = c2.fillStyle; return h[0] === "#" ? [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16)) : (h.match(/[\d.]+/g) || [136, 136, 136]).slice(0, 3).map(Number); };
const amemo = new Map();
const al = (c, a) => { a = Math.round(a * 20) / 20; const k = c + a; let s = amemo.get(k); if (!s) { const [r, g, b] = rgbOf(c); amemo.set(k, (s = `rgba(${r},${g},${b},${a})`)); } return s; };
function theme() { for (const k of ["fg", "bg", "card", "line", "dim", "start", "ok", "busy", "bad", "cold"]) C[k] = V("--" + k) || "#888"; const [r, g, b] = rgbOf(C.bg); dark = (r * 299 + g * 587 + b * 114) / 1000 < 128; amemo.clear(); }
theme();
const groupColour = (i) => (i < 4 ? [C.start, C.ok, C.busy, C.bad][i] : `hsl(${(i * 137.508) % 360} ${dark ? 55 : 62}% ${dark ? 64 : 42}%)`);

// ---------------------------------------------------------------- force graph on canvas
// nodes {id,label,group,w?,kind?,tip?,core?}, links {a,b (ids),w?,weak?,kind?}. Repulsion is O(n^2) with a cutoff: fine up to ~400 nodes.
function Graph(host, o = {}) {
  const cv = el("canvas", { style: `display:block;width:100%;height:${o.h || 560}px;touch-action:none;cursor:grab;background:var(--card);border:1px solid var(--line);border-radius:6px` });
  const tipEl = el("div", { style: "position:absolute;pointer-events:none;display:none;background:var(--bg);border:1px solid var(--line);border-radius:4px;padding:2px 6px;font-size:.85em;max-width:340px;z-index:3" });
  host.style.position = "relative"; host.append(cv, tipEl);
  const ctx = cv.getContext("2d"), H = o.h || 560;
  let N = [], L = [], byDeg = [], W = 300, dpr = 1, maxDeg = 1, groups = new Map(), byId = new Map();
  const view = { x: 0, y: 0, k: 1 }, P = { repel: 1, link: 1, dist: 1, centre: 1, size: 1, labels: "auto", paused: false, sizeBy: "deg" };
  let needFit = false, alpha = 1, alphaTarget = 0, hover = -1, sel = -1, dragI = -1, pan = null, dirty = true, raf = 0, tween = null, marks = null, dead = false, ft = 0, lastStat = 0, moved = 0;

  const radius = (n) => Math.min(26, (n.kind === "module" ? 6 : 3) + (P.sizeBy === "lines" ? 0.34 * Math.sqrt(n.w || 1) : 2.2 * Math.sqrt(n.deg)) * P.size);
  function setData(nodes, links) {
    W = host.clientWidth || W; needFit = true;
    N = nodes.map((n, i) => ({ ...n, i, x: 0, y: 0, vx: 0, vy: 0, deg: 0, adj: [], hidden: false }));
    byId = new Map(N.map((n) => [n.id, n.i]));
    L = links.map((l) => ({ a: byId.get(l.a), b: byId.get(l.b), w: l.w || 1, weak: !!l.weak, kind: l.kind || "" })).filter((l) => l.a != null && l.b != null && l.a !== l.b);
    for (const l of L) { N[l.a].deg++; N[l.b].deg++; N[l.a].adj.push(l.b); N[l.b].adj.push(l.a); }
    maxDeg = Math.max(1, ...N.map((n) => n.deg)); byDeg = [...N].sort((a, b) => b.deg - a.deg);
    const cnt = new Map(); for (const n of N) cnt.set(n.group, (cnt.get(n.group) || 0) + 1);
    const hid = new Set([...groups.values()].filter((g) => g.hidden).map((g) => g.key));
    groups = new Map([...cnt].sort((a, b) => b[1] - a[1]).map(([key, n], i) => [key, { key, n, i, hidden: hid.has(key) }]));
    for (const n of N) { n.r = radius(n); n.gi = groups.get(n.group).i; n.hidden = groups.get(n.group).hidden; }
    const R = 40 + 22 * Math.sqrt(N.length);
    for (const n of N) { const g = groups.get(n.group), a = g.i * 2.4 + 0.3, jr = 40 + 12 * Math.sqrt(g.n); n.x = Math.cos(a) * R * 0.6 + (Math.random() - 0.5) * jr; n.y = Math.sin(a) * R * 0.6 + (Math.random() - 0.5) * jr; }
    sel = hover = -1; marks = null; alpha = 1;
    for (let i = 0; i < 150; i++) tick();
    alpha = 0.3; fit(); wake();
  }

  // repulsion only looks at nodes within CUT, found through a hash grid (cell = CUT), so a tick costs about n times the nodes per cell
  const CUT = 170, CUT2 = CUT * CUT;
  let head = new Int32Array(1), nxt = new Int32Array(1), gx = new Float64Array(1), gy = new Float64Array(1), gn = new Float64Array(1);
  function tick() {
    const n = N.length, rep = 1100 * P.repel, kl = 0.05 * P.link, kc = 0.014 * P.centre, d0 = 34 * P.dist, ng = groups.size;
    if (nxt.length < n) { nxt = new Int32Array(n); head = new Int32Array(Math.max(64, 2 ** Math.ceil(Math.log2(n * 2)))); }
    if (gx.length < ng) { gx = new Float64Array(ng); gy = new Float64Array(ng); gn = new Float64Array(ng); }
    head.fill(-1); gx.fill(0, 0, ng); gy.fill(0, 0, ng); gn.fill(0, 0, ng);
    const mask = head.length - 1, cell = (cx, cy) => (((cx * 73856093) ^ (cy * 19349663)) >>> 0) & mask;
    for (let i = 0; i < n; i++) {
      const q = N[i]; if (q.hidden) continue;
      gx[q.gi] += q.x; gy[q.gi] += q.y; gn[q.gi]++;
      const h = cell(Math.floor(q.x / CUT), Math.floor(q.y / CUT)); nxt[i] = head[h]; head[h] = i;
    }
    for (let i = 0; i < n; i++) {
      const a = N[i]; if (a.hidden) continue;
      const cx = Math.floor(a.x / CUT), cy = Math.floor(a.y / CUT);
      for (let ox = -1; ox <= 1; ox++) for (let oy = -1; oy <= 1; oy++) {
        for (let j = head[cell(cx + ox, cy + oy)]; j >= 0; j = nxt[j]) {
          if (j <= i) continue;
          const b = N[j]; let dx = b.x - a.x, dy = b.y - a.y, d2 = dx * dx + dy * dy;
          if (d2 > CUT2) continue; // also drops the nodes of other cells that landed in this hash bucket
          if (d2 < 0.01) { dx = Math.random() - 0.5; dy = Math.random() - 0.5; d2 = 0.5; }
          const d = Math.sqrt(d2), m = a.r + b.r + 6; let f = rep / d2; if (d < m) f += (m - d) * 0.5;
          f *= alpha / d; a.vx -= dx * f; a.vy -= dy * f; b.vx += dx * f; b.vy += dy * f;
        }
      }
    }
    for (const l of L) {
      const a = N[l.a], b = N[l.b]; if (a.hidden || b.hidden) continue;
      const dx = b.x - a.x, dy = b.y - a.y, d = Math.sqrt(dx * dx + dy * dy) + 0.01, rest = d0 + a.r + b.r, s = Math.min(1, 0.45 + 0.2 * Math.log2(1 + l.w));
      const f = ((d - rest) * kl * s * alpha) / d, wa = 1 / Math.sqrt(Math.max(1, a.deg)), wb = 1 / Math.sqrt(Math.max(1, b.deg));
      a.vx += dx * f * (0.4 + wa); a.vy += dy * f * (0.4 + wa); b.vx -= dx * f * (0.4 + wb); b.vy -= dy * f * (0.4 + wb);
    }
    for (let i = 0; i < n; i++) {
      const q = N[i]; if (q.hidden) continue;
      q.vx += (gx[q.gi] / gn[q.gi] - q.x) * 0.012 * alpha; q.vy += (gy[q.gi] / gn[q.gi] - q.y) * 0.012 * alpha;
      q.vx -= q.x * kc * alpha; q.vy -= q.y * kc * alpha;
      if (i === dragI) { q.vx = q.vy = 0; continue; }
      q.vx *= 0.8; q.vy *= 0.8; const s = Math.hypot(q.vx, q.vy); if (s > 40) { q.vx *= 40 / s; q.vy *= 40 / s; }
      q.x += q.vx; q.y += q.vy;
    }
    alpha += (alphaTarget - alpha) * 0.0228;
  }

  function fit() {
    const vis = N.filter((n) => !n.hidden); if (!vis.length) return;
    let x0 = 1e9, x1 = -1e9, y0 = 1e9, y1 = -1e9; for (const n of vis) { x0 = Math.min(x0, n.x); x1 = Math.max(x1, n.x); y0 = Math.min(y0, n.y); y1 = Math.max(y1, n.y); }
    const k = Math.max(0.05, Math.min(2.2, Math.min(W / (x1 - x0 + 120), H / (y1 - y0 + 120))));
    view.k = k; view.x = W / 2 - ((x0 + x1) / 2) * k; view.y = H / 2 - ((y0 + y1) / 2) * k; wake();
  }
  const toWorld = (sx, sy) => [(sx - view.x) / view.k, (sy - view.y) / view.k];
  function hit(sx, sy) { const [x, y] = toWorld(sx, sy); let best = -1, bd = 1e9; for (const n of N) { if (n.hidden) continue; const d = Math.hypot(n.x - x, n.y - y); if (d < n.r + 4 / view.k && d < bd) { bd = d; best = n.i; } } return best; }

  function draw() {
    const w = host.clientWidth || W; if (w !== W || cv.width !== Math.round(w * dpr)) { const grew = w !== W; W = w; dpr = devicePixelRatio || 1; cv.width = Math.round(W * dpr); cv.height = Math.round(H * dpr); if (grew && needFit) fit(); }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0); ctx.clearRect(0, 0, W, H);
    ctx.setTransform(dpr * view.k, 0, 0, dpr * view.k, dpr * view.x, dpr * view.y);
    const f = hover >= 0 ? hover : sel, act = new Set(); if (f >= 0) { act.add(f); for (const j of N[f].adj) act.add(j); }
    const k = view.k, mk = marks;
    ctx.lineCap = "round";
    for (const l of L) {
      const a = N[l.a], b = N[l.b]; if (a.hidden || b.hidden) continue;
      const on = f >= 0 && (l.a === f || l.b === f), dim = (f >= 0 && !on) || (mk && !(mk.has(l.a) && mk.has(l.b)));
      ctx.strokeStyle = on ? al(C.fg, 0.9) : al(l.kind === "extends" || l.kind === "implements" ? C.busy : C.dim, dim ? 0.06 : 0.38);
      ctx.lineWidth = (on ? 1.8 : 0.7 + 0.35 * Math.log2(1 + l.w)) / k; ctx.setLineDash(l.weak ? [4 / k, 4 / k] : []);
      ctx.beginPath(); ctx.moveTo(a.x, a.y); ctx.lineTo(b.x, b.y); ctx.stroke();
      if (on || k > 1.8) { const dx = b.x - a.x, dy = b.y - a.y, d = Math.hypot(dx, dy) || 1, ux = dx / d, uy = dy / d, tx = b.x - ux * (b.r + 1), ty = b.y - uy * (b.r + 1), s = 5 / k; ctx.setLineDash([]); ctx.fillStyle = ctx.strokeStyle; ctx.beginPath(); ctx.moveTo(tx, ty); ctx.lineTo(tx - ux * s - uy * s * 0.5, ty - uy * s + ux * s * 0.5); ctx.lineTo(tx - ux * s + uy * s * 0.5, ty - uy * s - ux * s * 0.5); ctx.fill(); }
    }
    ctx.setLineDash([]);
    for (const n of N) {
      if (n.hidden) continue;
      const dim = (f >= 0 && !act.has(n.i)) || (mk && !mk.has(n.i)), col = n.group === "?" ? C.cold : groupColour(groups.get(n.group).i);
      ctx.globalAlpha = dim ? 0.14 : 1; ctx.fillStyle = col; ctx.beginPath();
      if (n.kind === "module") { const r = n.r; ctx.roundRect(n.x - r, n.y - r, 2 * r, 2 * r, r * 0.35); } else ctx.arc(n.x, n.y, n.r, 0, 6.2832);
      ctx.fill();
      if (n.core || n.i === sel || (mk && mk.has(n.i))) { ctx.strokeStyle = n.i === sel || n.core ? C.fg : C.busy; ctx.lineWidth = 2 / k; ctx.stroke(); }
      else if (n.kind === "module") { ctx.strokeStyle = al(C.fg, 0.5); ctx.lineWidth = 1 / k; ctx.setLineDash([3 / k, 2 / k]); ctx.stroke(); ctx.setLineDash([]); }
    }
    ctx.globalAlpha = 1; ctx.font = `${11 / k}px ui-monospace,monospace`; ctx.textBaseline = "middle"; ctx.textAlign = "left";
    let shown = 0; // at most 90 labels from the size rule, so a zoomed out crowd stays readable; hover, selection and search hits always get one
    for (const n of byDeg) {
      if (n.hidden) continue;
      const imp = n.deg / maxDeg, near = f >= 0 && act.has(n.i);
      let a = P.labels === "on" || o.mini ? 1 : P.labels === "off" ? 0 : Math.max(0, Math.min(1, (imp * k - 0.07) / 0.1));
      const forced = n.i === f || n.i === sel || n.core || (mk && mk.has(n.i)) || (near && P.labels !== "off");
      if (forced) a = 1;
      if (f >= 0 && !near) a *= 0.2;
      if (a < 0.05) continue;
      if (!forced && P.labels === "auto" && ++shown > 90) continue;
      const t = n.label.length > 34 ? n.label.slice(0, 33) + "…" : n.label, x = n.x + n.r + 3 / k;
      ctx.lineWidth = 3 / k; ctx.strokeStyle = al(C.card, a); ctx.strokeText(t, x, n.y); ctx.fillStyle = al(C.fg, a); ctx.fillText(t, x, n.y);
    }
    needFit = false;
  }

  function frame() {
    raf = 0; if (dead || document.hidden) return; // a hidden tab wakes the loop again on `show`
    const t0 = performance.now();
    if (tween) { const u = Math.min(1, (t0 - tween.t0) / tween.dur), e = u * (2 - u); for (const q of ["x", "y", "k"]) view[q] = tween.from[q] + (tween.to[q] - tween.from[q]) * e; if (u >= 1) tween = null; dirty = true; }
    const hot = !P.paused && alpha > 0.004; if (hot) { tick(); dirty = true; }
    if (dirty) { dirty = false; draw(); const ms = performance.now() - t0; ft = ft ? ft * 0.9 + ms * 0.1 : ms; }
    if (o.onStat && t0 - lastStat > 400) { lastStat = t0; o.onStat({ nodes: N.filter((n) => !n.hidden).length, links: L.length, ms: ft, hot }); }
    if (hot || tween || dirty || dragI >= 0) raf = requestAnimationFrame(frame);
  }
  function wake() { dirty = true; if (!raf && !dead) raf = requestAnimationFrame(frame); }

  const local = (e) => { const r = cv.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  cv.addEventListener("pointerdown", (e) => {
    const [x, y] = local(e), i = hit(x, y); cv.setPointerCapture(e.pointerId); moved = 0;
    if (i >= 0) { dragI = i; alphaTarget = 0.25; alpha = Math.max(alpha, 0.25); } else pan = { x, y, vx: view.x, vy: view.y };
    cv.style.cursor = "grabbing"; wake();
  });
  cv.addEventListener("pointermove", (e) => {
    const [x, y] = local(e);
    if (dragI >= 0) { const [wx, wy] = toWorld(x, y), n = N[dragI]; moved++; n.x = wx; n.y = wy; wake(); return; }
    if (pan) { moved++; view.x = pan.vx + x - pan.x; view.y = pan.vy + y - pan.y; wake(); return; }
    const i = hit(x, y); if (i !== hover) { hover = i; cv.style.cursor = i >= 0 ? "pointer" : "grab"; wake(); }
    if (i >= 0) { tipEl.style.display = "block"; tipEl.textContent = N[i].tip || N[i].label; tipEl.style.left = Math.min(x + 14, W - 200) + "px"; tipEl.style.top = y + 14 + "px"; } else tipEl.style.display = "none";
  });
  cv.addEventListener("pointerup", (e) => {
    const [x, y] = local(e); alphaTarget = 0; cv.style.cursor = "grab";
    if (moved < 4) { const i = hit(x, y); sel = i; if (o.onSelect) o.onSelect(i >= 0 ? N[i] : null); }
    dragI = -1; pan = null; wake();
  });
  cv.addEventListener("pointerleave", () => { if (hover >= 0) { hover = -1; tipEl.style.display = "none"; wake(); } });
  cv.addEventListener("dblclick", (e) => { const [x, y] = local(e), i = hit(x, y); if (i >= 0 && o.onOpen) o.onOpen(N[i]); });
  cv.addEventListener("wheel", (e) => {
    e.preventDefault(); const [x, y] = local(e), k = Math.max(0.04, Math.min(10, view.k * Math.exp(-e.deltaY * 0.0015)));
    view.x = x - ((x - view.x) / view.k) * k; view.y = y - ((y - view.y) / view.k) * k; view.k = k; tween = null; wake();
  }, { passive: false });
  const ro = new ResizeObserver(() => wake()); ro.observe(host);

  return {
    setData, fit, wake, frameMs: () => ft,
    // for the tests: ticks + draws done back to back, the real cost of one frame in ms
    bench(n = 120) { const t0 = performance.now(); alpha = 1; for (let i = 0; i < n; i++) { tick(); draw(); alpha = Math.max(alpha, 0.5); } alpha = 0.3; return (performance.now() - t0) / n; },
    destroy() { dead = true; ro.disconnect(); cancelAnimationFrame(raf); },
    nodes: () => N, links: () => L, groups: () => [...groups.values()], index: (id) => (byId.has(id) ? byId.get(id) : -1),
    set(k, v) { P[k] = v; if (k === "sizeBy" || k === "size") for (const n of N) n.r = radius(n); if (["repel", "link", "dist", "centre"].includes(k)) alpha = Math.max(alpha, 0.4); wake(); },
    get: (k) => P[k],
    screen: (i) => [N[i].x * view.k + view.x, N[i].y * view.k + view.y],
    select(i) { sel = i; wake(); },
    mark(set) { marks = set; wake(); },
    centre(i, k) { const n = N[i]; if (!n) return; k = k || Math.max(view.k, 1.4); tween = { t0: performance.now(), dur: 350, from: { ...view }, to: { x: W / 2 - n.x * k, y: H / 2 - n.y * k, k } }; wake(); },
    hide(key, on) { const g = groups.get(key); if (!g) return; g.hidden = on; for (const n of N) if (n.group === key) n.hidden = on; alpha = Math.max(alpha, 0.3); wake(); },
    linksOf: (i) => L.filter((l) => l.a === i || l.b === i),
  };
}

// ---------------------------------------------------------------- reading the code graph with sql
// One answer holds about 6000 characters, so rows come in pages: the footer "(N rows shown, ...)" says the page was cut.
async function sqlAll(q, perPage = 1000) {
  const out = [];
  for (let off = 0, page = 0; page < 80; page++) {
    let r;
    // the first call of a project indexes it, and a call made meanwhile can get "database is locked": wait and ask again
    for (let t = 0; t < 8; t++) { r = await call("sql", { q: `${q} LIMIT ${perPage} OFFSET ${off}`, n: perPage, chars: 20000 }); if (!(r.isError && /locked|busy/i.test(r.text))) break; await new Promise((k) => setTimeout(k, 1500 * (t + 1))); }
    if (r.isError) throw new Error(r.text);
    const ls = r.text.split("\n"); ls.shift(); let more = false, got = 0;
    for (const l of ls) { if (!l) continue; if (l.startsWith("(")) { more = more || /rows shown/.test(l); continue; } out.push(l.split("\t")); got++; }
    if (!got) break; off += got; if (!more && got < perPage) break;
  }
  return out;
}
let CAP = 400; const cache = {};
async function loadProject() {
  if (cache[proj]) return cache[proj];
  const pairs = (kind) => `SELECT na.file_id,nb.file_id,count(*),sum(e.conf IN ('name','ambiguous')) FROM edges e JOIN nodes na ON na.id=e.src JOIN nodes nb ON nb.id=e.dst WHERE na.file_id<>nb.file_id AND e.kind${kind} GROUP BY 1,2 ORDER BY 1,2`;
  const files = await sqlAll("SELECT id,path,lines,community FROM files ORDER BY id"), comm = await sqlAll("SELECT id,name FROM communities ORDER BY id");
  const calls = await sqlAll(pairs("<>'imports'")), imports = await sqlAll(pairs("='imports'"));
  const F = new Map(files.map(([id, path, lines, c]) => [id, { id, path, lines: +lines || 0, comm: /^\d+$/.test(c) ? c : "?" }]));
  const E = new Map();
  for (const [a, b, w, weak] of [...calls, ...imports]) { const k = a + ">" + b, e = E.get(k) || { a, b, w: 0, weak: 0 }; e.w += +w; e.weak += +weak || 0; E.set(k, e); }
  return (cache[proj] = { F, E: [...E.values()], comm: new Map(comm) });
}

// files -> nodes: inside `scope` single files (folders when there are too many), outside it one node per folder
function build(D, scope) {
  const dirs = (p) => p.split("/").slice(0, -1), inside = (f) => !scope || f.path.startsWith(scope + "/"), s0 = scope ? scope.split("/").length : 0;
  const keyAt = (f, dIn) => { const d = dirs(f.path); if (inside(f)) return d.length > dIn ? "d:" + d.slice(0, dIn).join("/") : "f" + f.id; return d.length ? "d:" + d.slice(0, Math.min(2, d.length)).join("/") : "f" + f.id; };
  const count = (dIn) => new Set([...D.F.values()].map((f) => keyAt(f, dIn))).size;
  let dIn = Infinity;
  if (count(dIn) > CAP) { const deepest = Math.max(...[...D.F.values()].map((f) => dirs(f.path).length)); dIn = s0 + 1; for (let d = deepest; d > s0; d--) if (count(d) <= CAP) { dIn = d; break; } }
  const nodes = new Map(), of = new Map();
  for (const f of D.F.values()) {
    const k = keyAt(f, dIn); of.set(f.id, k);
    let n = nodes.get(k); if (!n) nodes.set(k, (n = { id: k, kind: k[0] === "d" ? "module" : "file", dir: k[0] === "d" ? k.slice(2) : "", fid: k[0] === "f" ? f.id : null, path: k[0] === "f" ? f.path : k.slice(2), w: 0, files: 0, comm: {} }));
    n.w += f.lines; n.files++; n.comm[f.comm] = (n.comm[f.comm] || 0) + 1;
  }
  const agg = new Map();
  for (const e of D.E) { const a = of.get(e.a), b = of.get(e.b); if (!a || !b || a === b) continue; const k = a + ">" + b, x = agg.get(k) || { a, b, w: 0, weak: 0 }; x.w += e.w; x.weak += e.weak; agg.set(k, x); }
  let list = [...nodes.values()], links = [...agg.values()], cut = 0;
  if (list.length > CAP) {
    const deg = new Map(); for (const l of links) { deg.set(l.a, (deg.get(l.a) || 0) + 1); deg.set(l.b, (deg.get(l.b) || 0) + 1); }
    list.sort((x, y) => (deg.get(y.id) || 0) - (deg.get(x.id) || 0)); cut = list.length - CAP; list = list.slice(0, CAP);
    const keep = new Set(list.map((n) => n.id)); links = links.filter((l) => keep.has(l.a) && keep.has(l.b));
  }
  return { list, links, cut, depth: dIn };
}

// The symbols around a file, a folder or one symbol (`depth` hops), ranked by links and cut to `n` on the server: `map view=graph.json`.
// The answer is in structuredContent. An older graphify answers in text, which the gateway cuts past its limit: ask again for fewer nodes.
async function graphJson(args) {
  let n = args.n || CAP;
  for (let t = 0; t < 8; t++) {
    const r = await call("map", { view: "graph.json", ...args, n });
    if (r.isError) { if (/locked|busy|being indexed/i.test(r.text)) { await new Promise((k) => setTimeout(k, 1500 * (t + 1))); continue; } throw new Error(r.text); }
    const j = r.raw && r.raw.structuredContent;
    if (j) return j;
    const m = /\[cut: (\d+) of (\d+) bytes shown/.exec(r.text);
    if (m) { n = Math.max(20, Math.floor(n * (+m[1] / +m[2]) * 0.8)); continue; }
    return JSON.parse(r.text);
  }
  throw new Error("the graph is still being indexed: try again in a minute");
}
const symGraphData = (j, core) => ({
  nodes: j.nodes.map((x) => ({ id: "s" + x.id, sid: String(x.id), sym: 1, kind: "sym", group: x.file, label: x.name, tip: `${x.kind} ${x.name}  ${x.file}:${x.line}`, core: String(x.id) === String(core), path: x.file })),
  links: j.edges.map((e) => ({ a: "s" + e.s, b: "s" + e.t, kind: e.kind, weak: e.conf === "name" || e.conf === "ambiguous" })),
});
const cutNote = (j) => (j.cut && j.cut.nodes ? `; ${j.cut.nodes} least linked left out` : "");
const legendOf = (api, into, names) => { into.textContent = ""; for (const gr of api.groups().slice(0, 24)) { const sw = el("span", { style: `display:inline-flex;gap:.3em;align-items:center;cursor:pointer;${gr.hidden ? "opacity:.35" : ""}`, title: "Click to hide or show this group" }, el("span", { style: `width:10px;height:10px;border-radius:50%;background:${gr.key === "?" ? C.cold : groupColour(gr.i)}` }), el("span", { textContent: `${names(gr.key)} (${gr.n})` })); sw.onclick = () => { gr.hidden = !gr.hidden; api.hide(gr.key, gr.hidden); sw.style.opacity = gr.hidden ? 0.35 : 1; }; into.append(sw); } if (api.groups().length > 24) into.append(note("+ " + (api.groups().length - 24) + " more groups")); };

function graphTab(v) {
  let D = null, scope = "", colourBy = "community", api = null, searchRes = [];
  const bar = el("div", { style: "display:flex;gap:.4em;align-items:center;flex-wrap:wrap;margin-bottom:.4em;position:relative" });
  const q = el("input", { type: "text", placeholder: "search a file or folder, Enter", style: "margin:0;width:230px", title: "Finds files by path; Enter centres the best match, Esc clears." });
  const list = el("div", { style: "position:absolute;top:34px;left:0;z-index:5;background:var(--bg);border:1px solid var(--line);border-radius:4px;max-height:260px;overflow:auto;display:none;min-width:320px" });
  const mkSel = (opts, val, tip, f) => { const s = el("select", { title: tip }, ...opts.map(([k, l]) => el("option", { value: k, textContent: l, selected: k === val }))); s.onchange = () => f(s.value); return s; };
  const pause = el("button", { className: "a", textContent: "pause physics", title: "Freeze the layout; dragging still moves a node", onclick: () => { const p = !api.get("paused"); api.set("paused", p); pause.textContent = p ? "resume physics" : "pause physics"; } });
  const slider = (label, key, min, max, step, tip) => { const i = el("input", { type: "range", min, max, step, value: 1, title: tip, style: "width:90px;vertical-align:middle;margin:0", oninput: () => api.set(key, +i.value) }); return el("label", { className: "kv", style: "display:inline-flex;gap:.3em;align-items:center", title: tip }, label, i); };
  bar.append(q, list, el("button", { className: "a", textContent: "fit", title: "Show the whole graph", onclick: () => api && api.fit() }), pause,
    mkSel([["deg", "size: links"], ["lines", "size: lines"]], "deg", "What makes a node big", (x) => api.set("sizeBy", x)),
    mkSel([["community", "colour: module"], ["folder", "colour: folder"]], colourBy, "Module = the community graphify found; folder = the top folders", (x) => { colourBy = x; paint(true); }),
    mkSel([["auto", "labels: auto"], ["on", "labels: all"], ["off", "labels: none"]], "auto", "auto = big nodes and the ones you hover, more as you zoom in", (x) => api.set("labels", x)),
    mkSel([["200", "max 200 nodes"], ["400", "max 400 nodes"], ["800", "max 800 nodes"], ["1500", "max 1500 nodes"]], String(CAP), "More nodes are heavier to draw: above the limit folders are drawn and a click zooms in", (x) => { CAP = +x; if (D) paint(); }),
    el("button", { className: "a", textContent: "reload", title: "Read the graph again from the index", onclick: () => { delete cache[proj]; start(); } }));
  const sets = el("div", { style: "display:flex;gap:1em;flex-wrap:wrap;margin-bottom:.5em;align-items:center" },
    slider("centre", "centre", 0, 3, 0.1, "How hard everything is pulled to the middle"), slider("repel", "repel", 0.2, 4, 0.1, "How hard nodes push each other away"), slider("links", "link", 0.1, 3, 0.1, "How hard linked nodes pull together"), slider("distance", "dist", 0.4, 3, 0.1, "How long a link wants to be"), slider("size", "size", 0.5, 2.5, 0.1, "Scale of all nodes"));
  const crumbs = el("div", { className: "kv", style: "margin-bottom:.4em;min-height:1.4em;flex:1" }), stat = el("span", { className: "kv", style: "white-space:nowrap" });
  const host = el("div", { style: "flex:1 1 560px;min-width:0" }), side = el("div", { className: "card", style: "flex:0 1 300px;min-width:260px;max-height:600px;overflow:auto" });
  const legend = el("div", { style: "display:flex;flex-wrap:wrap;gap:.2em .8em;margin-top:.4em;font-size:.85em" });
  v.append(bar, sets, el("div", { style: "display:flex;gap:.6em" }, crumbs, stat), el("div", { style: "display:flex;gap:.7em;align-items:stretch;flex-wrap:wrap" }, host, side), legend);
  const hint = (t) => { crumbs.textContent = t; };
  const comm = (k) => (k === "?" ? "no module" : k[0] === "c" ? short(D.comm.get(k.slice(1)) || "module " + k.slice(1), 40) : k);

  async function start() {
    hint("reading the graph…");
    try { D = await loadProject(); } catch (e) { crumbs.textContent = ""; crumbs.append(el("span", { style: "color:var(--bad)", textContent: "could not read the graph: " + e.message + "  " }), el("button", { className: "a", textContent: "try again", onclick: () => start() })); return; }
    paint();
  }
  const folderOf = (p) => p.split("/").slice(0, -1).slice(0, 2).join("/") || ".";
  const main = (n) => { let best = "?", bc = 0; for (const c in n.comm) if (n.comm[c] > bc) { bc = n.comm[c]; best = c; } return best === "?" ? "?" : "c" + best; };
  function paint(keep) {
    const B = build(D, scope);
    const nodes = B.list.map((n) => ({ id: n.id, kind: n.kind, group: colourBy === "folder" ? folderOf(n.kind === "module" ? n.dir + "/_" : n.path) : main(n), label: n.kind === "module" ? n.dir.split("/").slice(-2).join("/") + "/" : n.path.split("/").pop(), w: n.w, path: n.path, dir: n.dir, fid: n.fid, files: n.files, tip: n.kind === "module" ? `${n.dir}/  ${n.files} files, ${n.w} lines (double click to zoom in)` : `${n.path}  ${n.w} lines` }));
    if (!api) api = Graph(host, { onSelect: pick, onOpen: (n) => n.kind === "module" && zoom(n.dir), onStat: (s) => { stat.textContent = `${s.nodes} nodes, ${s.links} links, ${s.ms.toFixed(1)} ms/frame${s.hot ? ", settling" : ""}`; } });
    cur = api; api.setData(nodes, B.links.map((l) => ({ a: l.a, b: l.b, w: l.w, weak: l.weak >= l.w })));
    legendOf(api, legend, comm);
    crumbs.textContent = ""; if (scope) crumbs.append(el("button", { className: "a", textContent: "← all", onclick: () => zoom("") }), " ");
    crumbs.append(el("span", { textContent: (scope || proj) + `  ·  ${D.F.size} files` + (B.depth !== Infinity ? `; over ${CAP} nodes, so folders are drawn: double click one to zoom in` : "") + (B.cut ? `; ${B.cut} least linked left out` : "") + "; dashed = matched by name only" }));
    if (!nodes.length) crumbs.append(el("span", { style: "color:var(--busy)", textContent: "  nothing to draw: the index has no files here (check the folder, then reload)" }));
    else if (!B.links.length) crumbs.append(el("span", { style: "color:var(--busy)", textContent: "  no links between these files, so the nodes sit apart" }));
    if (!keep) sidePlain();
    if (pre0) { q.value = pre0; pre0 = ""; find(); }
  }
  const zoom = (dir) => { scope = dir; paint(); };

  // ---- side panel
  function sidePlain() { side.textContent = ""; side.append(el("b", { style: "word-break:break-all", textContent: scope || proj }), note(`${D.F.size} files, ${D.E.length} file-to-file links`), note("Click a node for details. Hover shows its neighbours. Double click a folder to zoom in. Drag to move, wheel to zoom, drag the background to pan.")); }
  function neighbours(n) {
    const i = api.index(n.id), N = api.nodes(), out = [], inn = [];
    for (const l of api.linksOf(i)) (l.a === i ? out : inn).push([N[l.a === i ? l.b : l.a], l.w]);
    const part = (title, rows) => { const d = el("div", { style: "margin-top:.5em" }, el("div", { className: "kv", textContent: title + " (" + rows.length + ")" })); for (const [m, w] of rows.sort((a, b) => b[1] - a[1]).slice(0, 12)) d.append(el("div", { style: "cursor:pointer;white-space:nowrap;overflow:hidden;text-overflow:ellipsis", title: m.path || m.dir, onclick: () => { api.select(m.i); api.centre(m.i); pick(m); } }, el("span", { className: "kv", textContent: w + "× " }), m.label)); return d; };
    return [part("uses", out), part("used by", inn)];
  }
  function pick(n) {
    side.textContent = ""; if (!n) { sidePlain(); return; }
    if (n.sym) return symPanel(n);
    side.append(el("b", { style: "word-break:break-all", textContent: n.kind === "module" ? n.dir + "/" : n.path }), note(n.kind === "module" ? `${n.files} files, ${n.w} lines` : `${n.w} lines · ${comm(n.group)}`));
    if (n.kind === "module") side.append(el("button", { className: "a", style: "margin-top:.4em", textContent: "zoom into this folder", title: "Like flow focus: its files, and the folders around it", onclick: () => zoom(n.dir) }));
    else side.append(el("div", { style: "margin-top:.4em" }, el("button", { className: "a", textContent: "its symbols", title: "Functions and types of this file and who calls them", onclick: () => symbolGraph(n) }), el("button", { className: "a", textContent: "search tab", onclick: () => { pre0 = n.label.replace(/\.[^.]*$/, ""); show("search"); } })));
    side.append(...neighbours(n));
    if (n.kind === "file") { const b = el("pre", { style: "max-height:260px!important;font-size:.85em" }); side.append(el("div", { className: "kv", style: "margin-top:.5em", textContent: "outline" }), b); call("show", { target: n.path }).then((r) => { b.textContent = r.text; }, (e) => { b.textContent = e.message; }); }
  }
  function symPanel(n) {
    side.append(el("b", { textContent: n.label }), note(n.tip), ...neighbours(n));
    const b = el("pre", { style: "max-height:300px!important;font-size:.85em" }); side.append(el("div", { className: "kv", style: "margin-top:.5em", textContent: "source" }), b);
    call("show", { target: n.sid, n: 40 }).then((r) => { b.textContent = r.text; }, (e) => { b.textContent = e.message; });
  }

  // ---- the symbols of one file as a graph, who calls what
  async function symbolGraph(n) {
    hint("reading the symbols of " + n.path + "…");
    try {
      const j = await graphJson({ focus: n.path, n: CAP });
      const g = symGraphData(j, null); api.setData(g.nodes, g.links);
      crumbs.textContent = ""; crumbs.append(el("button", { className: "a", textContent: "← files", onclick: () => paint() }), el("span", { textContent: `  symbols of ${n.path} and what they call or are called by: ${g.nodes.length} nodes, ${g.links.length} links${cutNote(j)}; dashed = matched by name only` }));
      side.textContent = ""; side.append(note("Click a symbol to read it. Colour = the file it lives in."));
      legendOf(api, legend, (k) => k);
    } catch (e) { hint(e.message); }
  }

  // ---- search: files by path, client side over the whole project
  function matches(t) { t = t.toLowerCase(); const out = []; for (const f of D.F.values()) { const p = f.path.toLowerCase(), b = p.split("/").pop(), s = b === t ? 0 : b.startsWith(t) ? 1 : b.includes(t) ? 2 : p.includes(t) ? 3 : 9; if (s < 9) out.push([s, f]); } return out.sort((a, b) => a[0] - b[0] || a[1].path.length - b[1].path.length).map((x) => x[1]); }
  function markHits() {
    const keys = new Set(searchRes.map((f) => f.id)), hits = new Set();
    for (const n of api.nodes()) if ((n.fid && keys.has(n.fid)) || (n.kind === "module" && searchRes.some((f) => f.path.startsWith(n.dir + "/")))) hits.add(n.i);
    api.mark(hits.size ? hits : null);
  }
  function find() {
    const t = q.value.trim(); list.textContent = ""; if (!D || !t) { searchRes = []; if (api) api.mark(null); list.style.display = "none"; return; }
    searchRes = matches(t);
    for (const f of searchRes.slice(0, 20)) list.append(el("div", { style: "padding:2px 8px;cursor:pointer;white-space:nowrap", textContent: f.path, onmousedown: () => goTo(f) }));
    list.style.display = searchRes.length ? "block" : "none";
    if (!searchRes.length) hint("no file matches '" + t + "'; the search tab finds symbols");
    markHits();
  }
  function goTo(f) {
    list.style.display = "none";
    let i = api.index("f" + f.id);
    if (i < 0) { scope = f.path.split("/").slice(0, -1).join("/"); paint(true); markHits(); i = api.index("f" + f.id); if (i < 0) i = api.nodes().findIndex((n) => n.kind === "module" && f.path.startsWith(n.dir + "/")); }
    if (i < 0) return; api.select(i); api.centre(i, 2); pick(api.nodes()[i]);
  }
  q.oninput = find;
  q.onkeydown = (e) => { if (e.key === "Enter" && searchRes[0]) goTo(searchRes[0]); if (e.key === "Escape") { q.value = ""; find(); } };
  q.onblur = () => setTimeout(() => (list.style.display = "none"), 150);

  start();
  window.__graphify = { retheme: () => { theme(); api.wake(); }, api: () => api, scope: () => scope, ms: () => api.frameMs(), cap: (n) => { CAP = n; paint(); } }; // for the tests in target-dev/e2e-widgets
}

// ---------------------------------------------------------------- the older tabs
function overview(v) { const b = el("div"); v.append(b); run(b, "map", {}, pre); }
function architecture(v) { const b = el("div"); v.append(b); run(b, "map", { view: "arch" }, pre); }

// flow: layers run left to right, entry points and glue on the left, what everything uses on the right
let fl = { nodes: [], edges: [] }, fcv, ftip, ffocus = "";
function flow(v, focus) {
  ffocus = focus || "";
  const back = ffocus ? el("button", { className: "a", textContent: "← all", title: "Back to the whole project", onclick: () => { v.textContent = ""; flow(v); } }) : "";
  fcv = el("canvas", { width: 960, height: 520, style: "width:100%;background:var(--card);border:1px solid var(--line);border-radius:6px" });
  ftip = el("div", { className: "kv", style: "min-height:1.4em", textContent: ffocus ? "files of " + ffocus + " and what they use or are used by" : "click a folder to zoom in; arrows point from the user to what it uses, thicker = more links" });
  v.append(back, fcv, ftip);
  call("map", { view: "flow.json", ...(ffocus ? { focus: ffocus } : {}) }).then((r) => {
    if (r.isError) { v.append(pre(r.text)); return; }
    const j = JSON.parse(r.text); fl = { nodes: j.nodes, edges: j.edges }; layout(); fdraw();
    if (!fl.nodes.length) ftip.textContent = "nothing to draw at the top level of a project this size: the graph tab shows it all";
  }, (e) => { ftip.textContent = e.message; });
  fcv.onmousemove = (e) => { const n = fhit(e); fcv.style.cursor = n && n.kind === "module" ? "pointer" : "default"; if (n) ftip.textContent = `${n.group}/${n.kind === "file" ? n.label : ""}  ${n.lines} lines` + (n.entry ? "  (entry point)" : ""); };
  fcv.onclick = (e) => { const n = fhit(e); if (n && n.kind === "module") { v.textContent = ""; flow(v, n.group); } };
}
function layout() {
  const W = fcv.width, H = fcv.height, cols = {};
  for (const n of fl.nodes) (cols[n.layer] ||= []).push(n);
  const keys = Object.keys(cols).map(Number).sort((a, b) => b - a), nc = keys.length || 1;
  keys.forEach((k, ci) => {
    const col = cols[k].sort((a, b) => a.group.localeCompare(b.group) || a.label.localeCompare(b.label));
    col.forEach((n, i) => { n.x = 70 + (nc === 1 ? (W - 140) / 2 : ci * (W - 140) / (nc - 1)); n.y = 24 + (i + 0.5) * (H - 48) / col.length; });
  });
}
function fdraw() {
  const c = fcv.getContext("2d"), by = Object.fromEntries(fl.nodes.map((n) => [n.id, n])), mx = Math.max(1, ...fl.edges.map((e) => e[2]));
  c.clearRect(0, 0, fcv.width, fcv.height); c.font = "11px ui-monospace,monospace"; c.textBaseline = "middle";
  for (const [a, b, w] of fl.edges) {
    const A = by[a], B = by[b]; if (!A || !B) continue;
    c.strokeStyle = V("--line"); c.lineWidth = 1 + 3 * Math.log(1 + w) / Math.log(1 + mx);
    c.beginPath(); c.moveTo(A.x, A.y); c.lineTo(B.x, B.y); c.stroke();
    const t = 0.82, x = A.x + (B.x - A.x) * t, y = A.y + (B.y - A.y) * t; c.fillStyle = V("--dim"); c.fillRect(x - 2.5, y - 2.5, 5, 5);
  }
  for (const n of fl.nodes) {
    c.fillStyle = n.entry ? V("--busy") : n.kind === "module" ? V("--start") : V("--dim"); c.beginPath(); c.arc(n.x, n.y, n.kind === "module" ? 6 : 4, 0, 7); c.fill();
    c.fillStyle = V("--fg"); c.textAlign = "center";
    const t = n.kind === "module" ? n.group.split("/").slice(-2).join("/") : n.label; c.fillText(t.length > 22 ? t.slice(0, 21) + "…" : t, n.x, n.y - 11);
  }
}
const fhit = (e) => { const r = fcv.getBoundingClientRect(), x = (e.clientX - r.left) * fcv.width / r.width, y = (e.clientY - r.top) * fcv.height / r.height; return fl.nodes.find((n) => Math.hypot(n.x - x, n.y - y) < 12); };

// search: names first, then for one symbol a small graph around it (who uses it, what it uses) and the text answers
function search(v) {
  const q = el("input", { type: "text", placeholder: "symbol name (part of it is fine), Enter", style: "width:100%", title: "Calls find: exact names first" });
  const res = el("div", { style: "margin:.5em 0" }), det = el("div");
  v.append(q, res, det);
  q.onkeydown = (e) => e.key === "Enter" && q.value.trim() && run(res, "find", { q: q.value.trim(), n: 25 }, (t) => {
    const rows = t.split("\n").slice(1).filter(Boolean).map((l) => l.split("\t"));
    if (!rows.length) return el("div", { className: "kv", textContent: "no match" });
    const tb = el("table");
    for (const r of rows) {
      tb.append(el("tr", { style: "cursor:pointer", title: r[4] || "", onclick: () => detail(det, r) }, el("td", { textContent: r[1] }), el("td", { textContent: r[2] }), el("td", { className: "kv", textContent: r[3] })));
    }
    return tb;
  });
  if (pre0) { q.value = pre0; q.onkeydown({ key: "Enter" }); }
}

function detail(box, r) {
  box.textContent = ""; box.scrollIntoView({ block: "nearest" });
  box.append(el("b", { textContent: r[2] + "  " }), el("span", { className: "kv", textContent: r[3] }));
  if (/^\d+$/.test(r[0])) localGraph(box, r[0]);
  for (const [title, tool, args] of [["source", "show", { target: r[0] }], ["who uses it (a change can reach all of these)", "links", { target: r[0], dir: "in", depth: 3 }], ["what it uses", "links", { target: r[0], dir: "out", depth: 1 }]]) {
    const b = el("div"); box.append(el("div", { className: "kv", textContent: title, style: "margin-top:.6em" }), b); run(b, tool, args, pre);
  }
}
// the local graph of Obsidian: one symbol in the middle, callers on one side, callees on the other, 1 or 2 hops
function localGraph(box, id) {
  const depth = el("select", { title: "How many calls away to look" }, el("option", { value: 1, textContent: "1 hop" }), el("option", { value: 2, textContent: "2 hops", selected: true }));
  const host = el("div", { style: "margin-top:.5em" }), info = note("reading…");
  box.append(el("div", { style: "margin-top:.6em;display:flex;gap:.6em;align-items:center" }, el("span", { className: "kv", textContent: "around it" }), depth, info), host);
  let api = null;
  const load = async () => {
    try {
      const j = await graphJson({ focus: String(id), depth: +depth.value, n: CAP }), g = symGraphData(j, id);
      if (!api) { api = Graph(host, { h: 320, mini: true, onSelect: (n) => { if (n) info.textContent = n.tip; } }); if (cur) cur.destroy(); cur = api; }
      api.setData(g.nodes, g.links); info.textContent = `${g.nodes.length} symbols, ${g.links.length} links${cutNote(j)}; ring = this symbol, dashed = matched by name only`;
    } catch (e) { info.textContent = e.message; }
  };
  depth.onchange = load; load();
}

function sql(v) {
  const ta = el("textarea", { rows: 4, style: "width:100%;box-sizing:border-box;font:inherit;background:var(--card);color:var(--fg);border:1px solid var(--line);border-radius:6px;padding:6px", value: pre0 || "SELECT name,file,end_line-line AS len FROM symbols WHERE kind IN ('fn','method') ORDER BY len DESC" });
  const out = el("div", { style: "margin-top:.5em" });
  const go = el("button", { className: "a", textContent: "run", title: "Read-only: one SELECT, 40 rows, stops after 3 s" });
  const sc = el("button", { className: "a", textContent: "schema + examples", title: "Tables, columns and example queries" });
  go.onclick = () => run(out, "sql", { q: ta.value }, pre);
  if (pre0) go.onclick();
  sc.onclick = () => run(out, "sql", {}, pre);
  ta.onkeydown = (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) go.onclick(); };
  v.append(ta, el("div", { style: "display:flex;gap:.4em;margin-top:.4em" }, go, sc, el("span", { className: "kv", textContent: "Ctrl+Enter runs" })), out);
}

let nodes = [], edges = [], cv, tip;
function diagram(v, community) {
  cv = el("canvas", { width: 900, height: 460, style: "width:100%;background:var(--card);border:1px solid var(--line);border-radius:6px" });
  tip = el("div", { className: "kv", style: "min-height:1.4em", textContent: community ? "files of community " + community + " (click the background to go back)" : "click a module to see its files" });
  v.append(cv, tip);
  call("map", { view: "diagram", ...(community ? { focus: String(community) } : {}) }).then((r) => {
    if (r.isError) { v.append(pre(r.text)); return; }
    nodes = []; edges = [];
    for (const l of r.text.split("\n")) {
      let m = l.match(/^\s+(\w+)\["(.+)"\]$/); if (m) { nodes.push({ id: m[1], label: m[2].replace("<br/>", " · ") }); continue; }
      m = l.match(/^\s+(\w+) -->\|(\d+)\| (\w+)$/); if (m) edges.push({ a: m[1], b: m[3], w: +m[2] });
    }
    draw();
  }, (e) => { tip.textContent = e.message; });
  cv.onmousemove = (e) => { const n = hit(e); cv.style.cursor = n || community ? "pointer" : "default"; if (n) tip.textContent = n.label; };
  cv.onclick = (e) => { const n = hit(e); if (n && !community) { v.textContent = ""; diagram(v, +n.id.slice(1)); } else if (!n && community) { v.textContent = ""; diagram(v); } };
}
function draw() {
  const c = cv.getContext("2d"), W = cv.width, H = cv.height, n = nodes.length || 1;
  c.clearRect(0, 0, W, H); c.font = "12px ui-monospace,monospace"; c.textBaseline = "middle";
  nodes.forEach((x, i) => { const a = (i / n) * 6.2832 - 1.5708; x.x = W / 2 + Math.cos(a) * (W / 2 - 190); x.y = H / 2 + Math.sin(a) * (H / 2 - 40); });
  const by = Object.fromEntries(nodes.map((x) => [x.id, x])), mx = Math.max(1, ...edges.map((e) => e.w));
  for (const e of edges) {
    const A = by[e.a], B = by[e.b]; if (!A || !B) continue;
    c.strokeStyle = V("--line"); c.lineWidth = 1 + 3 * Math.log(1 + e.w) / Math.log(1 + mx);
    c.beginPath(); c.moveTo(A.x, A.y); c.lineTo(B.x, B.y); c.stroke();
    const t = 0.78, x = A.x + (B.x - A.x) * t, y = A.y + (B.y - A.y) * t; c.fillStyle = V("--dim"); c.fillRect(x - 2, y - 2, 4, 4);
  }
  for (const x of nodes) {
    c.fillStyle = V("--start"); c.beginPath(); c.arc(x.x, x.y, 5, 0, 7); c.fill();
    c.fillStyle = V("--fg"); c.textAlign = x.x < W / 2 ? "right" : "left";
    c.fillText(x.label.length > 34 ? x.label.slice(0, 33) + "…" : x.label, x.x + (x.x < W / 2 ? -9 : 9), x.y);
  }
}
const hit = (e) => { const r = cv.getBoundingClientRect(), x = (e.clientX - r.left) * cv.width / r.width, y = (e.clientY - r.top) * cv.height / r.height; return nodes.find((n) => Math.hypot(n.x - x, n.y - y) < 14); };

if (typeof __test !== "undefined") __test.G = { P, parseTsv, projRows, visible, metrics, fmtBytes, ago, indexAll, loadAll }; // for widget.test.ts
show(tab);
})();
