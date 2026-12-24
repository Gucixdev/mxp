// codemode widget: what ran (heatmap, top commands, timeline), the saved snippets with their three scores, every bash command
// ever run (history), every command used (commands), and the connectors: one list of adapters (services) and own tools, each with an on/off switch and, for an adapter
// that needs keys, a field per key name.
// Runs in the dashboard's sandboxed frame with `root` and `own`; own.call() reaches only this server's tools, no network, no libraries.
// A switch is a write (`adapters action=set`, `tool action=set`): it goes through own.call, so it carries the same page token as every other call.
// A key is typed in a password field and sent once (`adapters action=key`, argument `secret`: that name makes the gateway audit and the bash history
// hide it); the field is emptied before the call, the widget keeps the value nowhere else and the card only ever says set or not set.
// A key field with a `key_url` also gets a "Get key" link (an anchor, https only, target _blank, rel noopener noreferrer): sign in there, create the key, paste it here.
// Open a view with #w-codemode/usage, #w-codemode/snippets or #w-codemode/snippets|NAME, #w-codemode/history or #w-codemode/history|SEARCH,
// #w-codemode/commands or #w-codemode/commands|SEARCH (every command word of bash runs and every tool a ts run called),
// #w-codemode/connectors or #w-codemode/connectors|SEARCH (own.arg); the old name #w-codemode/tools opens the same view.
// Gotcha: the tools answer in text for a model, so every view parses lines (formats live in src/db.rs `stats`, `list_snippets`, `score`);
// a heatmap cell is one block character (8 levels), not a count, so the grid shows the level and the row total is exact.
const V = (n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim();
const cx = document.createElement("canvas").getContext("2d");
const rgb = (c) => { cx.fillStyle = "#888"; cx.fillStyle = c || "#888"; const h = cx.fillStyle; return h[0] === "#" ? [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16)) : (h.match(/\d+/g) || [136, 136, 136]).slice(0, 3).map(Number); };
const rgba = (name, a) => { const [r, g, b] = rgb(V(name)); return `rgba(${r},${g},${b},${a})`; };
const h = (t, a = {}, ...k) => { const e = document.createElement(t); for (const x in a) x === "style" ? (e.style.cssText = a[x]) : x === "dataset" ? Object.assign(e.dataset, a[x]) : (e[x] = a[x]); e.append(...k.flat().filter((y) => y != null && y !== false)); return e; };
const short = (s, n) => (s.length > n ? s.slice(0, n - 1) + "…" : s);
const call = async (tool, args) => { const r = await own.call(tool, args); if (r.isError) throw new Error(r.text); return r.text; };

const navEl = h("div", { id: "nav", style: "display:flex;flex-wrap:wrap;gap:.4em;margin-bottom:.8em;align-items:center" }), viewEl = h("div", { id: "view" });
root.append(navEl, viewEl);
const $ = (s) => (s === "#nav" ? navEl : viewEl);
const VIEWS = { usage: "what ran: when, which commands, how long, what failed", snippets: "saved snippets with their scores; rate them with the stars", commands: "every command that was used, from bash and ts runs: runs, failures, last use, share of snippet runs; click one for the runs that used it", history: "every command ever run through codemode (bash and ts), whole, newest first", connectors: "adapters (services such as Slack, Notion, Gmail) and own tools in one list: an on/off switch each, and fields for the keys an adapter needs" };
const [arg00, arg1] = (own.arg || "").split("|"), arg0 = arg00 === "tools" ? "connectors" : arg00;   // `tools` is the old name of the tab
let view = VIEWS[arg0] ? arg0 : "usage", days = 30, heatOf = "", pick = arg1 || "", sortBy = "score", query = "", hq = arg0 === "history" ? arg1 || "" : "", hpage = 1, cq = arg0 === "commands" ? arg1 || "" : "", clang = "all", csort = "runs", tq = arg0 === "connectors" ? arg1 || "" : "";

for (const k in VIEWS) $("#nav").append(h("button", { className: "a", textContent: k, title: VIEWS[k], style: "min-height:44px;min-width:44px;padding:0 .9em", onclick: () => go(k) }));
const go = (k, name) => { view = k; if (name !== undefined) pick = name; for (const b of $("#nav").children) b.style.opacity = b.textContent === k ? 1 : 0.55; const v = $("#view"); v.textContent = ""; ({ usage, snippets, history: histView, connectors, commands: cmdsView })[k](v); };
own.on("show", () => go(view));

const note = (t, bad) => h("div", { className: "kv", style: bad ? "color:var(--bad)" : "", textContent: t });
const guard = (box, p, f) => p.then((x) => { box.textContent = ""; f(x); }, (e) => { box.textContent = ""; box.append(note(e.message, 1)); });

// ---- parsers ----
const LV = " ▁▂▃▄▅▆▇█";
function parseHeat(t) {
  const m = t.split("\n")[0].match(/(\d+) uses, darkest cell = (\d+)/), rows = [];
  for (const l of t.split("\n")) { const r = l.match(/^(Mon|Tue|Wed|Thu|Fri|Sat|Sun) {2}([\s\S]{48}) (\d+)\s*$/); if (r) rows.push({ day: r[1], cells: [...Array(24).keys()].map((i) => Math.max(0, LV.indexOf(r[2][2 * i]))), total: +r[3] }); }
  return { label: t.split("\n")[0].split(",")[0], total: m ? +m[1] : 0, max: m ? +m[2] : 0, rows };
}
const parseRuns = (t) => t.split("\n").map((l) => l.match(/^(\d\d-\d\d \d\d:\d\d)\s+(\w+)\s+(\d+) ms\s+exit (\S+)\s+(.*)$/)).filter(Boolean).map((m) => ({ at: m[1], lang: m[2], ms: +m[3], exit: m[4], ok: m[4] === "0", what: m[5] }));
function parseTop(t) {
  const o = { snippets: [], cmds: [], slow: [] }; let sec = "";
  for (const l of t.split("\n")) {
    if (l.startsWith("snippets")) sec = "snippets"; else if (l.startsWith("commands")) sec = "cmds"; else if (l.startsWith("slowest")) sec = "slow";
    else if (sec === "snippets") { const m = l.match(/^\s+(\S+)\s+(\d+)\s+(\d+)\s+(\d+)$/); if (m) o.snippets.push({ name: m[1], runs: +m[2], fails: +m[3], ms: +m[4] }); }
    else if (sec === "cmds") { const m = l.match(/^\s+(\S+)\s+(\d+)$/); if (m) o.cmds.push({ word: m[1], n: +m[2] }); }
    else if (sec === "slow") { const m = l.match(/^\s+(\d\d-\d\d \d\d:\d\d)\s+(\w+)\s+(\d+) ms\s+(.*)$/); if (m) o.slow.push({ at: m[1], lang: m[2], ms: +m[3], what: m[4] }); }
  }
  return o;
}
function parseSnips(t) {
  return t.split("\n").map((l) => {
    const m = l.match(/^(\S+) \[(\w+) v(\d+)\] (.*?) runs (\d+) fails (\d+)(?: score (\d+) \(u (\S+) m (\S+) c (\S+)\))?(?:\s+WARNING.*)?$/); if (!m) return null;
    const tm = m[4].match(/(?: #[^\s#]+)+$/), num = (x) => (x == null || x === "-" ? null : +x);
    return { name: m[1], lang: m[2], v: +m[3], about: (tm ? m[4].slice(0, -tm[0].length) : m[4]).trim(), tags: tm ? tm[0].trim().split(" ").map((x) => x.slice(1)) : [], runs: +m[5], fails: +m[6], score: num(m[7]), user: num(m[8]), model: num(m[9]), code: num(m[10]), warn: /WARNING/.test(l) };
  }).filter(Boolean);
}
function parseScore(t) { const m = t.match(/use (\d+)% \((\d+) runs\), reliability (\d+)% \((\d+) failed[^)]*\), spread (\d+)% \((\d+) days\), recency (\d+)%/); return m ? [["use", +m[1], m[2] + " runs"], ["reliability", +m[3], m[4] + " failed"], ["spread", +m[5], m[6] + " days"], ["recency", +m[7], ""]] : []; }

// ---- small drawing helpers ----
const tone = (n) => (n >= 70 ? "--ok" : n >= 40 ? "--busy" : "--bad");
function bar(pct, name, label, title) {
  return h("div", { title, style: "display:flex;align-items:center;gap:.5em;min-width:90px" },
    h("div", { style: `flex:1;height:9px;border-radius:3px;background:${rgba("--line", 1)};overflow:hidden` }, h("div", { style: `width:${Math.max(0, Math.min(100, pct))}%;height:100%;background:var(${name})` })),
    h("span", { style: "min-width:2.4em;text-align:right", textContent: label }));
}
function stars(val, label, onrate) {
  const s = h("span", { title: label + (val ? ": " + val + "/5" : ": not rated yet") + (onrate ? ". Click a star to rate." : ""), style: "white-space:nowrap" });
  for (let i = 1; i <= 5; i++) s.append(h("span", { textContent: "★", style: `cursor:${onrate ? "pointer" : "default"};font-size:1.15em;color:${i <= (val || 0) ? "var(--busy)" : "var(--line)"}`, onclick: onrate ? (e) => { e.stopPropagation(); onrate(i); } : null, title: onrate ? `rate ${label} ${i}/5` : "" }));
  return s;
}
function heatGrid(hm, small) {
  const g = h("div", { style: `display:grid;grid-template-columns:${small ? "2.2em" : "2.6em"} repeat(24,1fr) auto;gap:2px;max-width:${small ? 420 : 780}px;align-items:center` });
  g.append(h("span"), ...[...Array(24).keys()].map((i) => h("span", { className: "kv", style: "font-size:.75em;text-align:center", textContent: i % 3 ? "" : i })), h("span"));
  for (const r of hm.rows) {
    g.append(h("span", { className: "kv", style: "font-size:.8em", textContent: r.day }));
    r.cells.forEach((lv, i) => g.append(h("span", { title: `${r.day} ${i}:00  ${lv ? "up to " + Math.ceil((lv * hm.max) / 8) + " runs (level " + lv + " of 8)" : "no runs"}`, style: `aspect-ratio:1;border-radius:2px;background:${lv ? rgba("--start", 0.12 + (0.88 * lv) / 8) : rgba("--card", 1)};outline:1px solid ${rgba("--line", 0.6)}` })));
    g.append(h("span", { className: "kv", style: "font-size:.8em;padding-left:.4em", textContent: r.total || "" }));
  }
  return g;
}

// ---- usage ----
function usage(v) {
  const top = h("div", { style: "display:flex;gap:.5em;align-items:center;flex-wrap:wrap;margin-bottom:.8em" }), body = h("div");
  const sel = h("select", { title: "How far back" }, ...[7, 30, 90, 365].map((d) => h("option", { value: d, textContent: "last " + d + " days", selected: d === days })));
  sel.onchange = () => { days = +sel.value; go("usage"); };
  top.append(sel);
  if (heatOf) top.append(h("button", { className: "a", textContent: "heatmap of " + heatOf + "  ✕", title: "Show all runs again", onclick: () => { heatOf = ""; go("usage"); } }));
  v.append(top, body); body.textContent = "…";
  Promise.all([call("stats", { view: "heatmap", days, ...(heatOf ? { of: heatOf } : {}) }), call("stats", { view: "top", days }), call("stats", { view: "recent", days }), call("stats", { view: "fails", days }), call("snippet", { action: "list" })]).then(([a, b, c, d, e]) => {
    body.textContent = "";
    const hm = parseHeat(a), tp = parseTop(b), rc = parseRuns(c), fl = parseRuns(d), sn = parseSnips(e);
    const rated = sn.filter((s) => s.score != null), best = rated[0];
    const tile = (n, l, t, c) => h("div", { className: "card", title: t, style: "min-width:120px;padding:.5em .8em" }, h("div", { style: `font-size:1.7em;line-height:1.1;color:${c ? "var(" + c + ")" : "var(--fg)"}`, textContent: n }), h("div", { className: "kv", textContent: l }));
    body.append(h("div", { style: "display:flex;gap:.6em;flex-wrap:wrap;margin-bottom:1em" },
      tile(hm.total, hm.label, "Runs in the period (all runs, or the one command or snippet picked below)"),
      tile(fl.length ? fl.length + (fl.length >= 15 ? "+" : "") : 0, "failed runs", "The list is cut at 15 by the tool", fl.length ? "--bad" : "--ok"),
      tile(sn.length, "saved snippets", "Snippets that are not deleted"),
      tile(best ? best.score : "–", best ? "best: " + short(best.name, 22) : "no scored snippet yet", "Combined score 0-100: user 50%, code 30%, model 20%", best ? tone(best.score) : null)));

    body.append(h("h4", { textContent: "Runs by weekday and hour" + (heatOf ? " · " + heatOf : "") }), hm.total ? heatGrid(hm) : note("no runs in this period"),
      h("div", { className: "kv", style: "margin:.3em 0 1em", textContent: "darker = more runs; the number at the end of a row is its exact total; busiest cell " + hm.max }));

    const two = h("div", { style: "display:grid;grid-template-columns:repeat(auto-fit,minmax(340px,1fr));gap:1.2em;margin-bottom:1em" });
    const cm = h("div", { className: "card" }, h("h4", { style: "margin:0 0 .4em", textContent: "Top commands in bash runs (click one for its heatmap)" }), h("button", { className: "a", textContent: "all commands", title: "Every command that was used, not only the top 15", style: "min-height:44px;min-width:44px;padding:0 .9em;margin-bottom:.4em", onclick: () => go("commands") }));
    const cmax = Math.max(1, ...tp.cmds.map((x) => x.n));
    for (const c of tp.cmds) cm.append(h("div", { style: "display:grid;grid-template-columns:8em 1fr;gap:.5em;cursor:pointer", title: "Heatmap of " + c.word, onclick: () => { heatOf = "cmd:" + c.word; go("usage"); } }, h("span", { textContent: short(c.word, 14) }), bar((c.n / cmax) * 100, "--start", c.n)));
    if (!tp.cmds.length) cm.append(note("no bash runs yet"));
    const sp = h("div", { className: "card" }, h("h4", { style: "margin:0 0 .4em", textContent: "Snippets by runs (red = failed share)" }));
    const smax = Math.max(1, ...tp.snippets.map((x) => x.runs));
    for (const s of tp.snippets) sp.append(h("div", { style: "display:grid;grid-template-columns:9em 1fr 4.5em;gap:.5em;cursor:pointer", title: `${s.runs} runs, ${s.fails} failed, ${s.ms} ms on average. Click to open.`, onclick: () => go("snippets", s.name) },
      h("span", { textContent: short(s.name, 16) }),
      h("div", { style: `height:9px;margin-top:.45em;width:${(s.runs / smax) * 100}%;border-radius:3px;background:linear-gradient(to right,var(--bad) ${(s.fails / s.runs) * 100}%,var(--ok) 0)` }),
      h("span", { className: "kv", textContent: s.ms + " ms" })));
    if (!tp.snippets.length) sp.append(note("no snippet has run yet"));
    two.append(cm, sp); body.append(two);

    body.append(h("h4", { textContent: "Latest runs (oldest left; height = duration on a log scale; red = failed)" }), timeline(rc.slice().reverse()));
    if (tp.slow.length) body.append(h("div", { className: "kv", style: "margin-top:.8em", textContent: "slowest: " + tp.slow.map((s) => `${s.ms} ms ${short(s.what, 28)}`).join("  ·  ") }));
    if (fl.length) body.append(h("h4", { textContent: "Failed runs" }), h("table", {}, ...fl.map((r) => h("tr", { className: "f" }, h("td", { textContent: r.at }), h("td", { textContent: r.lang }), h("td", { textContent: r.ms + " ms" }), h("td", { textContent: "exit " + r.exit }), h("td", { textContent: short(r.what, 80) })))));
  }).catch((e) => { body.textContent = ""; body.append(note(e.message, 1)); });
}
function timeline(rs) {
  if (!rs.length) return note("no runs in this period");
  const W = 780, Hh = 120, bw = Math.min(40, (W - 10) / rs.length), mx = Math.log(1 + Math.max(...rs.map((r) => r.ms)));
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg"); svg.setAttribute("viewBox", `0 0 ${W} ${Hh + 22}`); svg.style.cssText = "width:100%;max-width:780px;display:block";
  const info = h("div", { className: "kv", style: "min-height:1.4em", textContent: "hover a bar" });
  rs.forEach((r, i) => {
    const bh = 4 + (Hh - 8) * (Math.log(1 + r.ms) / (mx || 1)), g = document.createElementNS(svg.namespaceURI, "g"), x = 5 + i * bw;
    const rect = document.createElementNS(svg.namespaceURI, "rect"); for (const [k, val] of Object.entries({ x: x + 1, y: Hh - bh, width: Math.max(2, bw - 3), height: bh, rx: 2, fill: V(r.ok ? "--ok" : "--bad"), opacity: r.ok ? 0.8 : 1 })) rect.setAttribute(k, val);
    const tt = document.createElementNS(svg.namespaceURI, "title"); tt.textContent = `${r.at}  ${r.lang}  ${r.ms} ms  exit ${r.exit}\n${r.what}`; rect.append(tt);
    rect.onmouseenter = () => { info.textContent = `${r.at}  ${r.lang}  ${r.ms} ms  exit ${r.exit}  ${r.what}`; };
    g.append(rect); svg.append(g);
    if (i % Math.ceil(rs.length / 8) === 0) { const t = document.createElementNS(svg.namespaceURI, "text"); t.setAttribute("x", x); t.setAttribute("y", Hh + 15); t.setAttribute("fill", V("--dim")); t.setAttribute("font-size", 10); t.textContent = r.at.slice(6); svg.append(t); }
  });
  return h("div", {}, svg, info);
}

// ---- snippets ----
const SORTS = { score: (a, b) => (b.score ?? -1) - (a.score ?? -1), code: (a, b) => (b.code ?? -1) - (a.code ?? -1), user: (a, b) => (b.user ?? 0) - (a.user ?? 0), model: (a, b) => (b.model ?? 0) - (a.model ?? 0), runs: (a, b) => b.runs - a.runs, fails: (a, b) => b.fails - a.fails, name: (a, b) => a.name.localeCompare(b.name) };
function snippets(v) {
  const q = h("input", { type: "text", placeholder: "search snippets: words in name, about, tags or code", value: query, style: "margin:0;flex:1;min-width:200px" });
  const sort = h("select", { title: "Sort the table (or click a column title)" }, ...Object.keys(SORTS).map((k) => h("option", { value: k, textContent: "sort: " + k, selected: k === sortBy })));
  const tb = h("div"), det = h("div", { style: "margin-top:1em" });
  v.append(h("div", { style: "display:flex;gap:.5em;margin-bottom:.6em" }, q, sort), h("div", { className: "kv", style: "margin-bottom:.5em", textContent: "score = combined 0-100 (user 50%, code 30%, model 20%, only what exists). code = computed from runs, failures, days and recency. user and model = stars 1-5, click to rate." }), tb, det);
  let rows = [];
  const draw = () => {
    tb.textContent = ""; if (!rows.length) { tb.append(note("no snippets: run something with save_as to keep it")); return; }
    const t = h("table"), th = h("tr");
    for (const [k, l, tip] of [["name", "name"], ["", "lang"], ["score", "score", "combined 0-100"], ["code", "code", "from how it ran: 0-100"], ["user", "user ★", "your rating"], ["model", "model ★", "the model's rating"], ["runs", "runs"], ["fails", "fails"], ["", "tags"]]) th.append(h("th", { textContent: l, title: tip || "", style: k ? "cursor:pointer" : "", onclick: k ? () => { sortBy = k; sort.value = k; rows.sort(SORTS[k]); draw(); } : null }));
    t.append(th);
    for (const s of rows) {
      const rate = (by) => (n) => call("snippet", { action: "rate", name: s.name, by, score: n }).then(load, (e) => tb.prepend(note(e.message, 1)));
      t.append(h("tr", { className: "tool", style: s.name === pick ? `background:${rgba("--start", 0.12)}` : "", onclick: () => { pick = s.name; draw(); open(s); } },
        h("td", {}, h("b", { textContent: s.name }), s.warn ? h("span", { style: "color:var(--bad)", title: "failed its last runs", textContent: "  ! failing" }) : null, h("div", { className: "kv", textContent: short(s.about, 60) })),
        h("td", { className: "kv", textContent: s.lang + " v" + s.v }),
        h("td", { style: "min-width:120px" }, s.score == null ? h("span", { className: "kv", textContent: "not scored" }) : bar(s.score, tone(s.score), s.score, "combined score " + s.score + "/100")),
        h("td", { style: "min-width:100px" }, s.code == null ? h("span", { className: "kv", textContent: "never run" }) : bar(s.code, tone(s.code), s.code, "code score " + s.code + "/100")),
        h("td", {}, stars(s.user, "user", rate("user"))), h("td", {}, stars(s.model, "model", rate("model"))),
        h("td", { textContent: s.runs }), h("td", { style: s.fails ? "color:var(--bad)" : "", textContent: s.fails }),
        h("td", { className: "kv", textContent: s.tags.join(" ") })));
    }
    tb.append(t);
  };
  const load = () => call("snippet", query ? { action: "search", query } : { action: "list" }).then((t) => { rows = /^no snippets/.test(t) ? [] : parseSnips(t); rows.sort(SORTS[sortBy]); draw(); const s = rows.find((x) => x.name === pick); if (s) open(s); }, (e) => { tb.textContent = ""; tb.append(note(e.message, 1)); });
  let tm; q.oninput = () => { clearTimeout(tm); tm = setTimeout(() => { query = q.value.trim(); load(); }, 250); };
  sort.onchange = () => { sortBy = sort.value; rows.sort(SORTS[sortBy]); draw(); };
  load();
  function open(s) {
    det.textContent = "…"; const c = h("div", { className: "card" });
    const code = h("pre", { style: "max-height:300px!important;margin:.4em 0" }), ver = h("div"), sc = h("div"), hm = h("div");
    c.append(h("h4", {}, h("span", { style: "margin-right:.6em", textContent: s.name }), h("span", { className: "kv", textContent: `${s.lang} v${s.v}` }), h("button", { className: "a", style: "margin-left:auto", textContent: "heatmap of this", title: "Open the usage view for this snippet", onclick: () => { heatOf = "snippet:" + s.name; go("usage"); } })),
      h("div", { textContent: s.about || "(no description)" }), h("div", { className: "kv", textContent: s.tags.length ? "tags: " + s.tags.join(", ") : "no tags" }), sc, h("div", { className: "kv", style: "margin-top:.6em", textContent: "code" }), code, h("div", { className: "kv", textContent: "versions (click to read an older one)" }), ver, hm);
    det.textContent = ""; det.append(c);
    guard(code, call("snippet", { action: "get", name: s.name }), (t) => { code.textContent = t.split("\n---\n").slice(1).join("\n---\n"); });
    guard(sc, call("snippet", { action: "score", name: s.name }), (t) => {
      sc.append(h("div", { style: "display:flex;gap:1.4em;align-items:center;flex-wrap:wrap;margin:.4em 0" }, h("span", {}, "user ", stars(s.user, "user", null)), h("span", {}, "model ", stars(s.model, "model", null)), h("span", { textContent: "combined " + (s.score ?? "none") }), h("span", { className: "kv", textContent: "code " + (s.code ?? "none") })));
      const parts = parseScore(t);
      if (parts.length) sc.append(h("div", { style: "display:grid;grid-template-columns:repeat(auto-fit,minmax(240px,1fr));gap:.3em 1.2em" }, ...parts.map(([n, p, x]) => h("div", { style: "display:grid;grid-template-columns:8em 1fr", title: n + " " + p + "%" + (x ? " (" + x + ")" : "") }, h("span", { className: "kv", textContent: n }), bar(p, tone(p), p + "%")))));
      else sc.append(note("never run, so no code score yet"));
    });
    guard(ver, call("snippet", { action: "history", name: s.name }), (t) => t.split("\n").filter(Boolean).forEach((l) => { const m = l.match(/^v(\d+)/); ver.append(h("div", { style: "cursor:pointer", className: "kv", textContent: l, onclick: () => m && guard(code, call("snippet", { action: "history", name: s.name, version: +m[1] }), (x) => { code.textContent = x.split("\n---\n").slice(1).join("\n---\n"); }) })); }));
    guard(hm, call("stats", { view: "heatmap", of: "snippet:" + s.name, days: 90 }), (t) => { const x = parseHeat(t); if (x.total) hm.append(h("div", { className: "kv", style: "margin-top:.6em", textContent: x.total + " runs in 90 days" }), heatGrid(x, true)); });
  }
}

// ---- history: every bash command ever run, whole ----
const pad = (n) => String(n).padStart(2, "0");
const stamp = (ts) => { const d = new Date(ts * 1000); return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`; };
const PAGE = 25, TOUCH = "min-height:44px;min-width:44px";
// The text goes to the clipboard when the frame allows it; a sandboxed frame may not, then the text is selected for Ctrl+C.
async function copyText(text, host) {
  try { await navigator.clipboard.writeText(text); return true; } catch (_) { /* blocked or not available: try the old way */ }
  try { const t = h("textarea", { value: text, style: "position:fixed;left:-9999px;top:0" }); host.append(t); t.select(); const ok = document.execCommand("copy"); t.remove(); return !!ok; } catch (_) { return false; }
}
function parseHistory(t) {
  let j; try { j = JSON.parse(t); } catch (_) { throw new Error("this codemode build does not know the history view yet (restart the codemode server): " + short(t, 120)); }
  if (!j || !Array.isArray(j.entries)) throw new Error("unexpected answer for the history view");
  return j;
}
function histRow(e, opened, toggle) {
  const ok = e.exit === 0, first = String(e.cmd).split("\n").find((l) => l.trim()) || "", lines = String(e.cmd).split("\n").length;
  const head = h("button", { className: "a", title: opened ? "Click to fold" : "Click to read the whole command", "aria-expanded": opened ? "true" : "false", style: `${TOUCH};width:100%;display:block;text-align:left;padding:.4em .6em;border:0;background:transparent;color:inherit;cursor:pointer`, onclick: toggle },
    h("div", { style: "display:flex;flex-wrap:wrap;gap:.2em .8em;align-items:baseline" },
      h("span", { className: "kv", textContent: stamp(e.ts) }),
      h("span", { style: `color:var(${ok ? "--ok" : "--bad"})`, textContent: e.exit == null ? (e.timed_out ? "timeout" : "exit ?") : "exit " + e.exit }),
      e.ms != null ? h("span", { className: "kv", textContent: e.ms + " ms" }) : null,
      e.lang === "ts" ? h("span", { className: "pill", title: "A TypeScript run", textContent: "ts" }) : null,
      e.snippet ? h("span", { className: "pill", style: "color:var(--start)", textContent: e.snippet }) : null,
      e.partial ? h("span", { className: "pill", title: "From before the history file existed: only the first line was kept", textContent: "first line only" }) : null,
      h("span", { className: "kv", style: "word-break:break-all", textContent: e.cwd || "" })),
    h("div", { style: "font-family:monospace;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;max-width:100%", textContent: first + (lines > 1 ? "  (+" + (lines - 1) + " lines)" : "") }));
  const card = h("div", { className: "card", style: "padding:0;margin-bottom:.4em;min-width:0" }, head);
  if (opened) {
    const pre = h("pre", { style: "white-space:pre-wrap!important;word-break:break-all;max-height:none!important;margin:0;padding:.5em .6em;overflow-x:auto", textContent: e.cmd });
    const msg = h("span", { className: "kv", textContent: e.cmd.length + " characters" });
    const btn = h("button", { className: "a", textContent: "copy", title: "Copy the whole command", style: TOUCH + ";padding:0 .9em" });
    btn.onclick = async () => { const ok = await copyText(e.cmd, card); msg.textContent = ok ? "copied" : "copy is blocked in this frame: select the text and press Ctrl+C"; if (!ok) { try { const r = document.createRange(); r.selectNodeContents(pre); const g = getSelection(); g.removeAllRanges(); g.addRange(r); } catch (_) { /* no selection API */ } } };
    card.append(pre, h("div", { style: "display:flex;gap:.8em;align-items:center;flex-wrap:wrap;padding:0 .6em .5em" }, btn, msg));
  }
  return card;
}
function histView(v) {
  const q = h("input", { type: "search", placeholder: "search: text, /regex/, snippet or folder", value: hq, style: `margin:0;flex:1;min-width:0;${TOUCH}` });
  const info = h("div", { className: "kv", style: "margin:.4em 0", textContent: "…" }), list = h("div"), pager = h("div", { style: "display:flex;gap:.6em;align-items:center;flex-wrap:wrap;margin-top:.6em" });
  v.append(h("div", { style: "display:flex;gap:.5em;margin-bottom:.4em" }, q), info, list, pager);
  const open = new Set(); let seq = 0;
  const load = () => {
    const mine = ++seq;
    call("stats", { view: "history", q: hq, limit: PAGE, page: hpage, as: "json" }).then((t) => {
      if (mine !== seq) return;
      const j = parseHistory(t); list.textContent = ""; pager.textContent = "";
      info.textContent = j.entries.length ? `${hq ? "matching " + JSON.stringify(hq) + ": " : ""}newest first, page ${hpage}, ${j.entries.length} commands${j.next_page ? " (more on the next page)" : ""}. Click a row for the whole command.` : (hq ? "no command matches " + JSON.stringify(hq) : "no bash command has run through codemode yet");
      j.entries.forEach((e, i) => {
        const key = hpage + ":" + i; let card;
        const toggle = () => { open.has(key) ? open.delete(key) : open.add(key); const n = histRow(e, open.has(key), toggle); card.replaceWith(n); card = n; };
        card = histRow(e, open.has(key), toggle); list.append(card);
      });
      if (hpage > 1) pager.append(h("button", { className: "a", textContent: "newer", style: TOUCH + ";padding:0 .9em", onclick: () => { hpage--; load(); } }));
      if (j.next_page) pager.append(h("button", { className: "a", textContent: "older", style: TOUCH + ";padding:0 .9em", onclick: () => { hpage++; load(); } }));
    }).catch((e) => { if (mine !== seq) return; list.textContent = ""; pager.textContent = ""; info.textContent = ""; list.append(note(e.message, 1)); });
  };
  let tm; q.oninput = () => { clearTimeout(tm); tm = setTimeout(() => { hq = q.value.trim(); hpage = 1; load(); }, 300); };
  load();
}

// ---- commands: every command word of bash runs and every tool a ts run called, not only the top 15 ----
// Text from `stats view=commands` (src/db.rs): a header "... : N commands in R runs ...", then one line per row: word, language, runs, failed, runs via a snippet, last use.
function parseCommands(t) {
  const lines = t.split("\n"), m = (lines[0] || "").match(/: (\d+) commands in (\d+) runs/);
  if (!m) throw new Error("this codemode build does not know the commands view yet (restart the codemode server): " + short(t, 120));
  const rows = lines.slice(1).map((l) => l.match(/^(\S+)\s+(bash|ts)\s+(\d+)\s+(\d+)\s+(\d+)\s+(\d{4}-\d\d-\d\d \d\d:\d\d)$/)).filter(Boolean).map((r) => ({ word: r[1], lang: r[2], runs: +r[3], fails: +r[4], snip: +r[5], last: r[6] }));
  return { total: +m[1], runs: +m[2], rows };
}
const CSORTS = { runs: (a, b) => b.runs - a.runs || a.word.localeCompare(b.word), fails: (a, b) => b.fails - a.fails || b.runs - a.runs || a.word.localeCompare(b.word), last: (a, b) => b.last.localeCompare(a.last) || a.word.localeCompare(b.word), name: (a, b) => a.word.localeCompare(b.word) || a.lang.localeCompare(b.lang) };
function cmdRow(r, max, onpick) {
  const share = r.runs ? Math.round((100 * r.snip) / r.runs) : 0;
  return h("button", { className: "a", dataset: { word: r.word, lang: r.lang }, title: `Open the ${r.runs} runs that used ${r.word} in the history`, style: `${TOUCH};width:100%;display:block;text-align:left;padding:.4em .6em;margin-bottom:.3em;color:inherit;cursor:pointer`, onclick: () => onpick(r) },
    h("div", { style: "display:flex;flex-wrap:wrap;gap:.2em .6em;align-items:baseline" },
      h("b", { style: "word-break:break-all", textContent: r.word }), h("span", { className: "pill", textContent: r.lang }),
      h("span", { className: "kv", textContent: `${r.runs} runs` }),
      h("span", { className: "kv", style: r.fails ? "color:var(--bad)" : "", textContent: `${r.fails} failed` }),
      h("span", { className: "kv", title: `${r.snip} of ${r.runs} runs of ${r.word} were runs of a saved snippet`, textContent: `${share}% via snippet` }),
      h("span", { className: "kv", textContent: "last " + r.last })),
    bar((r.runs / max) * 100, r.fails ? "--busy" : "--start", r.runs, `${r.runs} runs, ${r.fails} failed`));
}
function cmdsView(v) {
  const q = h("input", { type: "search", placeholder: "search a command: part of its name", value: cq, style: `margin:0;flex:1;min-width:0;${TOUCH}` });
  const sel = h("select", { title: "How far back", style: TOUCH }, ...[7, 30, 90, 365].map((d) => h("option", { value: d, textContent: "last " + d + " days", selected: d === days })));
  const lang = h("select", { title: "Which runs", style: TOUCH }, ...[["all", "bash and ts"], ["bash", "bash"], ["ts", "ts"]].map(([k, l]) => h("option", { value: k, textContent: l, selected: k === clang })));
  const sort = h("select", { title: "Sort", style: TOUCH }, ...Object.keys(CSORTS).map((k) => h("option", { value: k, textContent: "sort: " + k, selected: k === csort })));
  const info = h("div", { className: "kv", style: "margin:.4em 0", textContent: "…" }), list = h("div");
  v.append(h("div", { style: "display:flex;gap:.5em;flex-wrap:wrap;margin-bottom:.4em" }, q, lang, sel, sort), h("div", { className: "kv", style: "margin-bottom:.4em", textContent: "bash: the first word of every command (also after |, ;, &&, $( ), and what xargs, env or timeout run; mx:server.tool is a tool called through mx). ts: tools.SERVER.TOOL, adapters.NAME, the program of Deno.Command. Click a row for the runs that used it." }), info, list);
  let data = null, seq = 0;
  const draw = () => {
    if (!data) return;
    list.textContent = "";
    const words = q.value.toLowerCase().split(/\s+/).filter(Boolean), rows = data.rows.filter((r) => words.every((w) => r.word.toLowerCase().includes(w))).sort(CSORTS[csort]);
    info.textContent = `${data.total} commands in ${data.runs} runs, last ${days} days${clang === "all" ? "" : ", " + clang + " only"}; ${rows.length} shown${words.length ? " for " + JSON.stringify(q.value.trim()) : ""}`;
    if (!rows.length) { list.append(note(data.rows.length ? "no command matches" : "no commands in this period")); return; }
    const max = Math.max(1, ...rows.map((r) => r.runs));
    for (const r of rows) list.append(cmdRow(r, max, (x) => { hq = "cmd:" + x.word; hpage = 1; go("history"); }));
  };
  const load = () => {
    const mine = ++seq; list.textContent = ""; info.textContent = "…";
    call("stats", { view: "commands", days, ...(clang === "all" ? {} : { of: clang }) }).then((t) => { if (mine === seq) { data = parseCommands(t); draw(); } }).catch((e) => { if (mine !== seq) return; list.textContent = ""; info.textContent = ""; list.append(note(e.message, 1)); });
  };
  let tm; q.oninput = () => { clearTimeout(tm); tm = setTimeout(() => { cq = q.value.trim(); draw(); }, 150); };
  sel.onchange = () => { days = +sel.value || days; load(); };
  lang.onchange = () => { clang = lang.value || "all"; load(); };
  sort.onchange = () => { csort = CSORTS[sort.value] ? sort.value : "runs"; draw(); };
  load();
}

// ---- connectors: adapters and own tools in one list, each with an on/off switch; keys are typed here ----
const ago = (ts) => (ts ? stamp(ts) : "not used yet");
// Rows for the list: own tools (`tool action=list`, lines name TAB lang TAB about [net: ..] #tags) and adapters (`adapters action=list as=json`).
function toolRows(ownText, ad) {
  const off = new Set(ad ? ad.off || [] : []), used = ad ? ad.last_use || {} : {}, rows = [];
  if (!/^no own tools/.test(ownText)) for (const l of ownText.split("\n").filter(Boolean)) {
    const [name, lang, rest = ""] = l.split("\t"), tags = (rest.match(/ {2}#\S+/g) || []).map((x) => x.trim().slice(1)), net = (rest.match(/\[net: ([^\]]*)\]/) || [])[1];
    rows.push({ type: "tool", id: name, lang, about: rest.replace(/\s*\[net:[^\]]*\]/, "").replace(/ {2}#\S+/g, "").trim(), hosts: net ? net.split(",") : [], keys: [], key_set: true, tags, enabled: !off.has("tool:" + name), state: off.has("tool:" + name) ? "switched off" : "ready", last: used["tool:" + name] || null });
  }
  for (const a of (ad && ad.adapters) || []) {
    const core = (ad.core || []).includes(a.id);
    rows.push({ type: "adapter", id: a.id, lang: "ts", about: a.about || "", hosts: a.hosts || [], keys: a.keys || [], key_state: a.key_state || null, key_url: a.key_url || null, key_set: !!a.key_set, tags: [a.kind, a.writes && a.writes.length ? "writes: " + a.writes.join(", ") : "read only"].filter(Boolean), uses: a.uses || [], enabled: a.enabled !== false, state: a.state || (a.enabled === false ? "switched off" : "ready"), last: used[a.id] || null, core });
  }
  return rows;
}
const STATE_WORDS = { "switched off": "switched off by you", "no key": "no key", ready: "on" };
const KEY_WORDS = { here: "set here", host: "set on the host", no: "not set" };
// The page where a key is created, from `key_url` (name -> URL) of the adapter row. The server checked it (src/adapters.rs `key_url_ok`); it is
// checked again here, because a link is the one place a string from outside becomes something a click acts on: https only, at most 200
// characters, one token, a host, no userinfo, no backslash. Anything else gives no link.
const SAFE_URL = /^https:\/\/[^\s\\\x00-\x1f\x7f\/?#@]+(?:[\/?#][^\s\\\x00-\x1f\x7f]*)?$/;
const safeUrl = (u) => (typeof u === "string" && u.length <= 200 && SAFE_URL.test(u) ? u : null);
function keyLink(r, k) {
  const u = r.key_url && typeof r.key_url === "object" && !Array.isArray(r.key_url) ? safeUrl(r.key_url[k]) : null;
  return u ? h("a", { className: "a", textContent: "Get key", href: u, target: "_blank", rel: "noopener noreferrer", title: "Open the page where you create " + k + " in a new tab: sign in there, create the key, paste it here", style: `${TOUCH};display:inline-flex;align-items:center;padding:0 .9em;text-decoration:none;color:inherit` }) : null;
}
// One field per key name. The value is read and the field emptied before anything is sent; nothing else holds it. Shown only when the
// server reports `key_state` (a build from before the keys has no `adapters action=key`).
function keyBox(r, save, clear) {
  const rows = r.keys.map((k) => {
    const st = r.key_state[k] || "no";
    const inp = h("input", { type: "password", autocomplete: "off", spellcheck: false, placeholder: "paste the value of " + k, title: st === "host" ? k + " is set by the environment or a key file of the host; a value typed here is used only when that is gone" : "Type or paste " + k + ": it is stored, never shown again", style: `margin:0;flex:1 1 150px;min-width:0;${TOUCH}` });
    const go = () => { const v = inp.value.trim(); inp.value = ""; save(r, k, v); };
    inp.onkeydown = (e) => { if (e && e.key === "Enter") go(); };
    return h("div", { style: "margin:.5em 0" },
      h("div", { style: "display:flex;flex-wrap:wrap;gap:.3em .6em;align-items:baseline" }, h("span", { className: "kv", style: "font-family:monospace;word-break:break-all", textContent: k }), h("span", { className: "pill", dataset: { key: k, keystate: st }, style: `color:var(${st === "no" ? "--busy" : "--ok"})`, textContent: KEY_WORDS[st] || st }), keyLink(r, k)),
      h("div", { style: "display:flex;flex-wrap:wrap;gap:.4em;margin-top:.2em" }, inp,
        h("button", { className: "a", textContent: "save", title: "Store the value typed in the field", style: TOUCH + ";padding:0 .9em", onclick: (e) => { e.stopPropagation(); go(); } }),
        st === "here" ? h("button", { className: "a", textContent: "clear", title: "Remove the stored value of " + k, style: TOUCH + ";padding:0 .9em", onclick: (e) => { e.stopPropagation(); clear(r, k); } }) : null));
  });
  return h("details", { open: r.state === "no key", style: "margin-top:.4em" }, h("summary", { style: `${TOUCH};display:flex;align-items:center;cursor:pointer`, textContent: "keys: type or clear (" + r.keys.length + ")" }), ...rows);
}
function toolCard(r, byId, flip, open, keyAct) {
  const off = r.state === "switched off", nokey = r.state === "no key";
  const sw = h("button", { className: "a", textContent: r.core ? "always on" : r.enabled ? "on" : "off", role: "switch", "aria-checked": r.enabled ? "true" : "false", disabled: !!r.core, title: r.core ? r.id + " is part of every run and cannot be switched off" : r.enabled ? "Switch " + r.id + " off: it is not in the next runs" : "Switch " + r.id + " on", style: `${TOUCH};min-width:88px;padding:0 .9em;font-weight:bold;color:var(${r.enabled ? "--ok" : "--bad"})`, onclick: r.core ? null : (e) => { e.stopPropagation(); flip(r, !r.enabled); } });
  const needs = (r.uses || []).map((u) => u + (byId["adapter:" + u] && byId["adapter:" + u].enabled === false ? " (off)" : ""));
  const keyLine = r.type === "tool" ? null : r.keys.length ? `keys: ${r.keys.join(", ")}: ${r.key_set ? "set" : "not set"}` : "no key needed";
  return h("div", { className: "card" + (r.type === "tool" ? " tool" : ""), dataset: { type: r.type, id: r.id, state: r.state }, title: r.type === "tool" ? "Click to read the code and its history" : "", style: `min-width:0;opacity:${off ? 0.5 : 1};${off ? "filter:grayscale(1);" : ""}`, onclick: r.type === "tool" ? () => open(r.id) : null },
    h("div", { style: "display:flex;gap:.6em;align-items:center;justify-content:space-between" },
      h("h4", { style: "margin:0;word-break:break-all;justify-content:flex-start;gap:.5em" }, h("span", { textContent: r.id }), h("span", { className: "pill", style: `color:var(${r.type === "tool" ? "--start" : "--dim"})`, textContent: r.type === "tool" ? "own tool" : r.type })), sw),
    h("div", { style: "margin:.3em 0", textContent: r.about || "(no description)" }),
    h("div", { style: "display:flex;flex-wrap:wrap;gap:.3em;margin-bottom:.2em" },
      h("span", { className: "pill", style: `color:var(${off ? "--bad" : nokey ? "--busy" : "--ok"})`, title: off ? "You switched it off here" : nokey ? "On, but the key it needs is not set on the host, so it cannot do its work" : "On", textContent: STATE_WORDS[r.state] || r.state }), ...r.tags.map((t) => h("span", { className: "pill", textContent: t }))),
    h("div", { className: "kv", textContent: r.hosts.length ? "network: " + r.hosts.join(", ") : "no network" }),
    keyLine ? h("div", { className: "kv", textContent: keyLine }) : null,
    r.type === "adapter" && r.keys.length && r.key_state && keyAct ? keyBox(r, keyAct.save, keyAct.clear) : null,
    needs.length ? h("div", { className: "kv", textContent: "uses " + needs.join(", ") + (needs.some((x) => x.endsWith("(off)")) ? ": it runs without what is off" : "") }) : null,
    h("div", { className: "kv", textContent: "last run that named it: " + ago(r.last) }));
}
function connectors(v) {
  const box = h("div"), det = h("div", { style: "margin-top:1em" }), msg = h("div");
  const q = h("input", { type: "search", placeholder: "search: name, about, tags, hosts, state", value: tq, style: `margin:0;flex:1;min-width:0;${TOUCH}` });
  const kind = h("select", { title: "Show only one kind", style: TOUCH }, ...[["all", "all"], ["tool", "own tools"], ["adapter", "adapters"], ["off", "switched off"], ["nokey", "no key"]].map(([k, l]) => h("option", { value: k, textContent: l })));
  const intro = h("div", { className: "kv", style: "margin-bottom:.6em", textContent: "Connectors: the services your scripts reach as adapters.NAME (Slack, Notion, Gmail, DeepWiki, Context7, CodeRabbit, ...) and your own tools (tools.own.NAME, files in a git repo), in one list. A switch is a persistent on/off: a switched-off adapter is not written into the next runs and says so when named, a switched-off own tool refuses to run. core and list stay on. Save an own tool with the `tool` tool, action save." });
  const keyNote = h("div", { className: "kv", style: "margin-bottom:.6em" });
  v.append(intro, keyNote, h("div", { style: "display:flex;gap:.5em;margin-bottom:.4em;flex-wrap:wrap" }, q, kind), msg, box, det);
  let rows = [];
  const draw = () => {
    box.textContent = ""; const words = q.value.toLowerCase().split(/\s+/).filter(Boolean), k = kind.value || "all";
    const byId = Object.fromEntries(rows.map((r) => [r.type + ":" + r.id, r]));
    const shown = rows.filter((r) => (k === "all" || k === r.type || (k === "off" && r.state === "switched off") || (k === "nokey" && r.state === "no key")) && words.every((w) => [r.id, r.type, r.about, r.tags.join(" "), r.hosts.join(" "), r.keys.join(" "), r.state].join(" ").toLowerCase().includes(w)));
    const nOff = rows.filter((r) => r.state === "switched off").length, nKey = rows.filter((r) => r.state === "no key").length;
    box.append(h("div", { className: "kv", style: "margin-bottom:.5em", textContent: `${shown.length} of ${rows.length} shown; ${rows.length - nOff} on, ${nOff} switched off by you, ${nKey} on but without a key` }));
    if (!shown.length) { box.append(note(rows.length ? "nothing matches" : "no own tools and no adapters yet. Example: tool action=save name=hello lang=ts code=\"// mxp-tool: {\\\"about\\\":\\\"says hi\\\"}\\nconsole.log('hi')\"")); return; }
    const grid = h("div", { style: "display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,300px),1fr));gap:.6em" });
    for (const r of shown) grid.append(toolCard(r, byId, flip, detail, keyAct));
    box.append(grid);
  };
  const load = () => Promise.all([call("tool", { action: "list" }), call("adapters", { action: "list", as: "json" }).then((t) => JSON.parse(t), (e) => ({ error: e.message }))]).then(([own, ad]) => {
    msg.textContent = ""; if (ad.error || !ad.adapters) msg.append(note("adapters are not listed: " + (ad.error || "unexpected answer") + " (restart the codemode server if this build is older)", 1));
    keyNote.textContent = ad.key_file ? "Keys typed here go to " + ad.key_file + ", a file only you can read (mode 0600, outside any repo). They are never shown again: a card says only set or not set. An environment variable or ~/.secrets with the same name wins over a typed key. An adapter that has no key turns on at the next run after you save it." : "";
    rows = toolRows(own, ad.error ? null : ad); draw();
  }).catch((e) => { box.textContent = ""; box.append(note(e.message, 1)); });
  // A key goes out once, in the `secret` argument. Whatever comes back is shown with the value cut out, in case a layer in between echoes it.
  const keyMsg = (t, secret, bad) => { msg.textContent = ""; msg.append(note(secret ? String(t).split(secret).join("***") : String(t), bad)); };
  const keyAct = {
    save: (r, name, secret) => {
      msg.textContent = "";
      if (!secret) { keyMsg("type a value for " + name + " first", "", 1); return; }
      call("adapters", { action: "key", name, secret }).then((t) => load().then(() => keyMsg(t, secret)), (e) => keyMsg(e.message, secret, 1));
    },
    clear: (r, name) => { msg.textContent = ""; call("adapters", { action: "key_clear", name }).then((t) => load().then(() => keyMsg(t, "")), (e) => keyMsg(e.message, "", 1)); },
  };
  const flip = (r, enabled) => { msg.textContent = ""; (r.type === "tool" ? call("tool", { action: "set", name: r.id, enabled }) : call("adapters", { action: "set", id: r.id, enabled })).then(load, (e) => { msg.textContent = ""; msg.append(note(e.message, 1)); }); };
  let tm; q.oninput = () => { clearTimeout(tm); tm = setTimeout(() => { tq = q.value.trim(); draw(); }, 200); };
  kind.onchange = draw;
  load();
  function detail(name) {
    det.textContent = ""; const c = h("div", { className: "card" }), code = h("pre", { style: "max-height:320px!important" }), hist = h("pre", { style: "max-height:160px!important" });
    c.append(h("h4", { textContent: name }), code, h("div", { className: "kv", textContent: "history (git)" }), hist); det.append(c);
    guard(code, call("tool", { action: "get", name }), (t) => { code.textContent = t; });
    guard(hist, call("tool", { action: "history", name }), (t) => { hist.textContent = t; });
  }
}

if (typeof __test !== "undefined") __test.CM = { go, parseCommands, cmdRow, parseHistory, stamp, histRow, toolRows, toolCard, keyBox, copyText, short };
go(view);
