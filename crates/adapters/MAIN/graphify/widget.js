// graphify widget: pick a project, then overview, architecture report, file flow diagram, search (symbols, source, callers, callees, impact), SQL, module diagram.
// Pure JS, runs in the dashboard's sandboxed frame; `own.call` reaches only this server's tools.
// Links: #w-graphify/PROJECT opens that project; #w-graphify/PROJECT|TAB|TEXT opens a tab, with TEXT as the search or the SQL (own.arg).
root.innerHTML = `
  <div style="display:flex;gap:.5em;margin-bottom:.6em">
    <input type=text id=proj list=pl placeholder="project folder (indexed on first use) or name of an indexed one" style="flex:1" title="Any folder with code. It is indexed the first time and refreshed when files change.">
    <datalist id=pl></datalist>
    <button class=a id=go title="Index (only changed files are parsed) and show the overview">open</button>
  </div>
  <div id=nav style="display:flex;gap:.4em;margin-bottom:.6em"></div>
  <div id=view></div>`;
const $ = (s) => root.querySelector(s), css = (v) => getComputedStyle(document.documentElement).getPropertyValue(v).trim() || "#888";
const TABS0 = ["overview", "architecture", "flow", "search", "sql", "diagram"];
const el = (t, a = {}, ...k) => { const e = document.createElement(t); Object.assign(e, a); e.append(...k); return e; };
const [a0, a1, a2] = (own.arg || "").split("|");
let proj = a0 || "", tab = TABS0.includes(a1) ? a1 : "overview", pre0 = a2 || "";
const call = (tool, args = {}) => own.call(tool, proj ? { project: proj, ...args } : args);
const pre = (t) => el("pre", { textContent: t });
const TABS = { overview: "one screen: languages, modules (communities), most used symbols", architecture: "how the project is built: manifests, entry points, layers, cycles, hubs, flow out of the entry point", flow: "gitdiagram style: how files and folders use each other, drawn in layers (click a folder to zoom in)", search: "find a symbol, then read its source and see who calls it", sql: "ask the graph anything with SQL (read only)", diagram: "architecture: modules and how much they use each other" };
for (const k in TABS) $("#nav").append(el("button", { className: "a", textContent: k, title: TABS[k], onclick: () => show(k) }));

own.call("projects").then((r) => {
  const rows = r.text.split("\n").slice(1).filter(Boolean).map((l) => l.split("\t"));
  for (const x of rows) $("#pl").append(el("option", { value: x[0] }));
  if (!proj && rows[0]) { proj = rows[0][0]; $("#proj").value = proj; show(tab); }
}, () => {});
$("#proj").value = proj;
$("#go").onclick = () => { proj = $("#proj").value.trim(); show(tab); };
$("#proj").onkeydown = (e) => { if (e.key === "Enter") $("#go").onclick(); };

async function run(box, tool, args, render) {
  box.textContent = "…";
  try { const r = await call(tool, args); box.textContent = ""; box.append(r.isError ? el("pre", { textContent: r.text, style: "color:var(--busy)" }) : render(r.text)); }
  catch (e) { box.textContent = e.message; }
}

function show(t) {
  tab = t; const v = $("#view"); v.textContent = "";
  for (const b of $("#nav").children) b.style.opacity = b.textContent === t ? 1 : 0.6;
  if (!proj) { v.append(el("div", { className: "kv", textContent: "enter a project folder above" })); return; }
  ({ overview, architecture, flow, search, sql, diagram })[t](v);
  pre0 = "";
}

function overview(v) { const b = el("div"); v.append(b); run(b, "overview", {}, pre); }
function architecture(v) { const b = el("div"); v.append(b); run(b, "architecture", {}, pre); }

// flow: layers run left to right, entry points and glue on the left, what everything uses on the right
let fl = { nodes: [], edges: [] }, fcv, ftip, ffocus = "";
function flow(v, focus) {
  ffocus = focus || "";
  const back = ffocus ? el("button", { className: "a", textContent: "← all", title: "Back to the whole project", onclick: () => { v.textContent = ""; flow(v); } }) : "";
  fcv = el("canvas", { width: 960, height: 520, style: "width:100%;background:var(--card);border:1px solid var(--line);border-radius:6px" });
  ftip = el("div", { className: "kv", style: "min-height:1.4em", textContent: ffocus ? "files of " + ffocus + " and what they use or are used by" : "click a folder to zoom in; arrows point from the user to what it uses, thicker = more links" });
  v.append(back, fcv, ftip);
  call("flow", { format: "json", ...(ffocus ? { focus: ffocus } : {}) }).then((r) => {
    if (r.isError) { v.append(pre(r.text)); return; }
    const j = JSON.parse(r.text); fl = { nodes: j.nodes, edges: j.edges }; layout(); fdraw();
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
    c.strokeStyle = css("--line"); c.lineWidth = 1 + 3 * Math.log(1 + w) / Math.log(1 + mx);
    c.beginPath(); c.moveTo(A.x, A.y); c.lineTo(B.x, B.y); c.stroke();
    const t = 0.82, x = A.x + (B.x - A.x) * t, y = A.y + (B.y - A.y) * t; c.fillStyle = css("--dim"); c.fillRect(x - 2.5, y - 2.5, 5, 5);
  }
  for (const n of fl.nodes) {
    c.fillStyle = n.entry ? css("--busy") : n.kind === "module" ? css("--start") : css("--dim"); c.beginPath(); c.arc(n.x, n.y, n.kind === "module" ? 6 : 4, 0, 7); c.fill();
    c.fillStyle = css("--fg"); c.textAlign = "center";
    const t = n.kind === "module" ? n.group.split("/").slice(-2).join("/") : n.label; c.fillText(t.length > 22 ? t.slice(0, 21) + "…" : t, n.x, n.y - 11);
  }
}
const fhit = (e) => { const r = fcv.getBoundingClientRect(), x = (e.clientX - r.left) * fcv.width / r.width, y = (e.clientY - r.top) * fcv.height / r.height; return fl.nodes.find((n) => Math.hypot(n.x - x, n.y - y) < 12); };

function search(v) {
  const q = el("input", { type: "text", placeholder: "symbol name (part of it is fine), Enter", style: "width:100%", title: "Calls find: exact names first" });
  const res = el("div", { style: "margin:.5em 0" }), det = el("div");
  v.append(q, res, det);
  q.onkeydown = (e) => e.key === "Enter" && q.value.trim() && run(res, "find", { name: q.value.trim(), limit: 25 }, (t) => {
    const rows = t.split("\n").slice(1).filter(Boolean).map((l) => l.split("\t"));
    if (!rows.length) return el("div", { className: "kv", textContent: "no match" });
    const tb = el("table");
    for (const r of rows) {
      tb.append(el("tr", { style: "cursor:pointer", title: r[4] || "", onclick: () => detail(det, r) }, el("td", { textContent: r[1] }), el("td", { textContent: r[2] }), el("td", { className: "kv", textContent: r[3] })));
    }
    return tb;
  });
  if (pre0) { q.value = pre0; q.onkeydown({ key: "Enter" }); }
  q.focus();
}

function detail(box, r) {
  box.textContent = "";
  box.append(el("b", { textContent: r[2] + "  " }), el("span", { className: "kv", textContent: r[3] }));
  for (const [title, tool, args] of [["source", "read", { symbol: r[0] }], ["callers (who breaks if this changes)", "trace", { symbol: r[0], dir: "callers", depth: 2 }], ["callees (what it uses)", "trace", { symbol: r[0], dir: "callees", depth: 1 }], ["impact (everything a change can reach)", "impact", { symbol: r[0], depth: 3 }]]) {
    const b = el("div"); box.append(el("div", { className: "kv", textContent: title, style: "margin-top:.6em" }), b); run(b, tool, args, pre);
  }
}

function sql(v) {
  const ta = el("textarea", { rows: 4, style: "width:100%;box-sizing:border-box;font:inherit;background:var(--card);color:var(--fg);border:1px solid var(--line);border-radius:6px;padding:6px", value: pre0 || "SELECT name,file,end_line-line AS len FROM symbols WHERE kind IN ('fn','method') ORDER BY len DESC" });
  const out = el("div", { style: "margin-top:.5em" });
  const go = el("button", { className: "a", textContent: "run", title: "Read-only: one SELECT, 40 rows, stops after 3 s" });
  const sc = el("button", { className: "a", textContent: "schema + examples", title: "Tables, columns and example queries" });
  go.onclick = () => run(out, "sql", { query: ta.value }, pre);
  if (pre0) go.onclick();
  sc.onclick = () => run(out, "schema", {}, pre);
  ta.onkeydown = (e) => { if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) go.onclick(); };
  v.append(ta, el("div", { style: "display:flex;gap:.4em;margin-top:.4em" }, go, sc, el("span", { className: "kv", textContent: "Ctrl+Enter runs" })), out);
}

let nodes = [], edges = [], cv, tip;
function diagram(v, community) {
  cv = el("canvas", { width: 900, height: 460, style: "width:100%;background:var(--card);border:1px solid var(--line);border-radius:6px" });
  tip = el("div", { className: "kv", style: "min-height:1.4em", textContent: community ? "files of community " + community + " (click the background to go back)" : "click a module to see its files" });
  v.append(cv, tip);
  call("diagram", community ? { community } : {}).then((r) => {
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
    c.strokeStyle = css("--line"); c.lineWidth = 1 + 3 * Math.log(1 + e.w) / Math.log(1 + mx);
    c.beginPath(); c.moveTo(A.x, A.y); c.lineTo(B.x, B.y); c.stroke();
    const t = 0.78, x = A.x + (B.x - A.x) * t, y = A.y + (B.y - A.y) * t; c.fillStyle = css("--dim"); c.fillRect(x - 2, y - 2, 4, 4);
  }
  for (const x of nodes) {
    c.fillStyle = css("--start"); c.beginPath(); c.arc(x.x, x.y, 5, 0, 7); c.fill();
    c.fillStyle = css("--fg"); c.textAlign = x.x < W / 2 ? "right" : "left";
    c.fillText(x.label.length > 34 ? x.label.slice(0, 33) + "…" : x.label, x.x + (x.x < W / 2 ? -9 : 9), x.y);
  }
}
const hit = (e) => { const r = cv.getBoundingClientRect(), x = (e.clientX - r.left) * cv.width / r.width, y = (e.clientY - r.top) * cv.height / r.height; return nodes.find((n) => Math.hypot(n.x - x, n.y - y) < 14); };

show(tab);
