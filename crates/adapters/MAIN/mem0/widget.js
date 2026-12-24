// mem0 widget (read only): what is in the memory (overview), every memory with filters and a search box (browse), and the latest changes (recent).
// Runs in the dashboard's sandboxed frame with `root` and `own`; own.call() reaches only this server's tools, no network, no libraries.
// Every text from the server goes through mask() before it is drawn: token-like strings, key=value pairs of secrets and key blocks are
// replaced by "[masked N chars]". Nothing is written: only get_all, search and history are called, never add, update or delete.
// Open a view with #w-mem0/overview or #w-mem0/overview|AGENT1,AGENT2, #w-mem0/browse or #w-mem0/browse|SEARCH, #w-mem0/recent.
// Gotchas that shape it: (1) the server has no tool that counts or lists scopes, and get_all needs a user_id, agent_id or run_id, so the
// page asks for the ids (defaults mxp-dev and me) and counts what it can read; (2) the gateway cuts one answer at 24 KiB, which breaks the
// JSON, so parseJson() keeps the whole entries before the cut and the page says it was cut; (3) get_all has no offset: "more" asks for a bigger top_k.
const h = (t, a = {}, ...k) => { const e = document.createElement(t); for (const x in a) x === "style" ? (e.style.cssText = a[x]) : x === "dataset" ? Object.assign(e.dataset, a[x]) : (e[x] = a[x]); e.append(...k.flat().filter((y) => y != null && y !== false)); return e; };
const short = (s, n) => (s.length > n ? s.slice(0, n - 1) + "…" : s);
const call = async (tool, args) => { const r = await own.call(tool, args); if (r.isError) throw new Error(r.text); return r.text; };
const TOUCH = "min-height:44px;min-width:44px", PAGE = 15, MAXPAGE = 90, COUNT = 50;
const pad = (n) => String(n).padStart(2, "0");
const stamp = (ts) => { if (ts == null) return "never"; const d = new Date(ts * 1000); return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`; };
const KINDS = ["fact", "experience", "note"], KCOL = { fact: "--start", experience: "--busy", note: "--ok" };

// ---- secrets: never drawn ----
const PREFIXED = [
  /-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|$)/g,
  /\bBearer\s+[A-Za-z0-9._~+\/=-]{16,}/gi,
  /\b(?:sk|pk|rk)-[A-Za-z0-9_-]{16,}/g, /\bgh[pousr]_[A-Za-z0-9]{20,}/g, /\bgithub_pat_[A-Za-z0-9_]{20,}/g, /\bglpat-[A-Za-z0-9_-]{12,}/g,
  /\bxox[abprs]-[A-Za-z0-9-]{10,}/g, /\bAKIA[0-9A-Z]{16}\b/g, /\bAIza[A-Za-z0-9_-]{30,}/g, /\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{4,}/g,
];
const KEYVAL = /\b([A-Za-z0-9_.-]*(?:password|passwd|secret|token|api[_-]?key|apikey|authorization|credential)[A-Za-z0-9_.-]*)(\s*[:=]\s*)(["']?)([^\s"',;\[]{4,})/gi;
const LONG = /[A-Za-z0-9_+=-]{28,}/g;
const looksSecret = (m) => /[A-Za-z]/.test(m) && /\d/.test(m) && (!/[_-]/.test(m) || (m.match(/\d/g) || []).length >= 3);
function mask(s) {
  let t = String(s == null ? "" : s);
  const hide = (m) => "[masked " + m.length + " chars]";
  for (const re of PREFIXED) t = t.replace(re, hide);
  t = t.replace(KEYVAL, (_m, k, sep, q, val) => k + sep + q + hide(val));
  return t.replace(LONG, (m) => (looksSecret(m) ? hide(m) : m));
}
const T = (s, n) => (n ? short(mask(s), n) : mask(s));

// ---- parsing the answers (JSON text of the server) ----
// The gateway appends "\n[cut: ...]" when an answer is over 24 KiB; the JSON before it is then broken. Entries of `results` sit at
// indent 4 in the pretty-printed text, so the last "\n    }," ends the last whole one.
function parseJson(t) {
  let s = String(t), cut = false; const i = s.indexOf("\n[cut:");
  if (i >= 0) { cut = true; s = s.slice(0, i); }
  try { return { j: JSON.parse(s), cut }; } catch (_) { /* cut or not JSON */ }
  const k = s.lastIndexOf("\n    },");
  if (cut && k > 0) { try { return { j: JSON.parse(s.slice(0, k + 6) + "\n  ]\n}"), cut }; } catch (_) { /* give up below */ } }
  throw new Error("this mem0 build answered something the widget does not read: " + short(String(t), 120));
}
function norm(m) {
  const md = m.metadata && typeof m.metadata === "object" ? m.metadata : m, num = (x) => (x == null || x === "" || isNaN(+x) ? null : +x), str = (x) => (x == null ? "" : String(x));
  return { id: str(m.id), text: str(m.memory ?? m.text), kind: str(md.kind) || "fact", name: str(md.name), description: str(md.description), trigger: str(md.trigger), evidence: str(md.evidence), seen: num(md.seen), created: num(m.created_at), updated: num(m.updated_at), agent: str(m.agent_id), user: str(m.user_id), run: str(m.run_id), score: num(m.score), meta: m.metadata && typeof m.metadata === "object" ? m.metadata : null };
}

// ---- state shared by the tabs ----
const VIEWS = { overview: "what is stored: counts per agent_id or user_id and per kind, newest memories, the most repeated experiences", browse: "every memory with filters by kind and id, a search box, and the whole text of one memory on click", recent: "the latest adds and updates of the newest memories" };
const [arg00, arg1] = (own.arg || "").split("|");
let view = VIEWS[arg00] ? arg00 : "overview", agents = arg00 === "overview" && arg1 ? arg1 : "mxp-dev", users = "me", bq = arg00 === "browse" ? arg1 || "" : "", bkind = "all", bscope = "all", bn = PAGE;
const split = (s) => [...new Set(String(s || "").split(/[,\s]+/).map((x) => x.trim()).filter(Boolean))].slice(0, 8);
const items = () => [...split(agents).map((a) => ({ agent: a })), ...split(users).map((u) => ({ user: u }))];
const sc = (it) => (it.agent ? { agent_id: it.agent } : { user_id: it.user });
const label = (it) => (it.agent ? "agent_id " + it.agent : "user_id " + it.user);

const navEl = h("div", { id: "nav", style: "display:flex;flex-wrap:wrap;gap:.4em;margin-bottom:.6em;align-items:center" }), scopeEl = h("div", { id: "scope", style: "display:flex;flex-wrap:wrap;gap:.4em;margin-bottom:.4em" }), hintEl = h("div", { className: "kv", style: "margin-bottom:.8em" }), viewEl = h("div", { id: "view" });
root.append(navEl, scopeEl, hintEl, viewEl);
const note = (t, bad) => h("div", { className: "kv", style: (bad ? "color:var(--bad);" : "") + "overflow-wrap:anywhere;margin:.3em 0", textContent: t });
const pill = (t, col, title) => h("span", { className: "pill", title: title || "", style: col ? `color:var(${col})` : "", textContent: t });
function bar(pct, name, label2, title) {
  return h("div", { title, style: "display:flex;align-items:center;gap:.5em;min-width:0" },
    h("div", { style: "flex:1;height:9px;border-radius:3px;background:var(--line);overflow:hidden" }, h("div", { style: `width:${Math.max(0, Math.min(100, pct))}%;height:100%;background:var(${name})` })),
    h("span", { style: "min-width:2.4em;text-align:right", textContent: label2 }));
}

for (const k in VIEWS) navEl.append(h("button", { className: "a", textContent: k, title: VIEWS[k], style: `${TOUCH};padding:0 .9em`, onclick: () => go(k) }));
const agentsIn = h("input", { type: "text", placeholder: "agent_ids, comma separated", value: agents, title: "agent_id values to read (the server cannot list them)", style: `margin:0;flex:1 1 150px;min-width:0;${TOUCH}` });
const usersIn = h("input", { type: "text", placeholder: "user_ids, comma separated", value: users, title: "user_id values to read", style: `margin:0;flex:1 1 150px;min-width:0;${TOUCH}` });
const reread = () => { agents = agentsIn.value; users = usersIn.value; bscope = "all"; bn = PAGE; go(view); };
for (const i of [agentsIn, usersIn]) { i.onchange = reread; i.onkeydown = (e) => { if (e && e.key === "Enter") reread(); }; }
scopeEl.append(agentsIn, usersIn, h("button", { className: "a", textContent: "load", title: "Read these ids again", style: `${TOUCH};padding:0 .9em`, onclick: reread }));
hintEl.textContent = "read only. The server has no tool that lists agent_ids, so type the ones to read; counts are of what one answer can carry (the newest " + COUNT + " per id).";
function go(k) { view = k; for (const b of navEl.children) b.style.opacity = b.textContent === k ? 1 : 0.55; viewEl.textContent = ""; ({ overview, browse, recent })[k](viewEl); }
own.on("show", () => go(view));

// ---- reading ----
// One call per id; the rows of all ids are merged, newest first (or best score first), and the same memory is listed once.
async function gather(its, tool, args, by) {
  const outs = await Promise.all(its.map((it) => call(tool, { ...sc(it), ...args }).then((t) => { const r = parseJson(t), l = r.j && Array.isArray(r.j.results) ? r.j.results : null; if (!l) throw new Error("this mem0 build answered something the widget does not read: " + short(String(t), 120)); return { rows: l.map(norm), cut: r.cut }; }).catch((e) => ({ err: e.message }))));
  if (outs.length && outs.every((o) => o.err)) throw new Error(outs[0].err);
  const seen = new Set(), rows = [];
  for (const o of outs) for (const r of o.rows || []) if (!seen.has(r.id)) { seen.add(r.id); rows.push(r); }
  rows.sort(by === "score" ? (a, b) => (b.score ?? 0) - (a.score ?? 0) : by === "seen" ? (a, b) => (b.seen ?? 0) - (a.seen ?? 0) || (b.updated ?? 0) - (a.updated ?? 0) : (a, b) => (b.updated ?? 0) - (a.updated ?? 0));
  return { rows, cut: outs.some((o) => o.cut), errs: outs.map((o, i) => (o.err ? label(its[i]) + ": " + o.err : null)).filter(Boolean) };
}
const firstLine = (t) => String(t).split("\n").find((l) => l.trim()) || "";
const line = (...k) => h("div", { style: `${TOUCH};display:flex;flex-wrap:wrap;gap:.2em .6em;align-items:center;overflow-wrap:anywhere;min-width:0` }, ...k);
const noScope = () => note("type at least one agent_id or user_id above: the server needs one to list memories");
const empty = (it) => note("no memories for " + label(it) + ": nothing is stored under this id, or it is spelled differently");

// ---- overview ----
function overview(v) {
  const its = items(), body = h("div");
  v.append(body);
  if (!its.length) { body.append(noScope()); return; }
  body.append(note("…"));
  Promise.all(its.map(async (it) => {
    try {
      const [a, s] = await Promise.all([gather([it], "get_all", { top_k: COUNT, brief: true }), gather([it], "get_all", { kind: "experience", order: "seen", top_k: 5, brief: true }, "seen")]);
      return { it, a, s };
    } catch (e) { return { it, err: e.message }; }
  })).then((res) => {
    body.textContent = "";
    const grid = h("div", { style: "display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,300px),1fr));gap:.6em" });
    for (const r of res) grid.append(card(r));
    body.append(grid);
  });
  function card(r) {
    const c = h("div", { className: "card", dataset: { scope: label(r.it) }, style: "min-width:0" });
    if (r.err) { c.append(h("h4", { style: "margin:0 0 .4em", textContent: label(r.it) }), note(r.err, 1)); return c; }
    const rows = r.a.rows, n = rows.length, more = r.a.cut || n >= COUNT, cnt = (k) => rows.filter((m) => m.kind === k).length, other = n - KINDS.reduce((x, k) => x + cnt(k), 0);
    c.append(h("h4", { style: "margin:0 0 .4em;overflow-wrap:anywhere", textContent: label(r.it) }));
    if (!n) { c.append(empty(r.it)); return c; }
    c.append(h("div", { className: "kv", dataset: { total: n }, textContent: n + (more ? "+" : "") + " memories" + (more ? " (the newest ones that one answer carries; the server has no count)" : "") }));
    for (const k of [...KINDS, ...(other ? ["other"] : [])]) { const x = k === "other" ? other : cnt(k); c.append(h("div", { dataset: { kind: k }, style: "display:grid;grid-template-columns:6.5em 1fr;gap:.5em;align-items:center" }, h("span", { textContent: k }), bar((x / n) * 100, KCOL[k] || "--cold", x, x + " of " + n + (more ? "+" : "") + " " + k))); }
    c.append(h("div", { className: "kv", style: "margin-top:.6em", textContent: "newest" }), ...rows.slice(0, 5).map((m) => line(pill(m.kind, KCOL[m.kind]), h("span", { textContent: T(m.name || m.trigger || m.text, 80) }))));
    const top = r.s.rows;
    c.append(h("div", { className: "kv", style: "margin-top:.6em", textContent: "most repeated experiences" }));
    if (!top.length) c.append(note("no experience recorded under this id"));
    for (const m of top) c.append(line(pill("seen " + (m.seen ?? 1), "--busy"), h("span", { textContent: T(m.trigger || m.name || m.text, 80) })));
    c.append(h("div", { className: "kv", style: "margin-top:.4em" }, h("button", { className: "a", textContent: "browse this id", style: `${TOUCH};padding:0 .9em`, onclick: () => { bscope = label(r.it); go("browse"); } })));
    return c;
  }
}

// ---- one memory in full ----
function metaLines(m) {
  const o = [];
  if (m.meta) for (const k of Object.keys(m.meta)) o.push(T(k) + ": " + T(typeof m.meta[k] === "string" ? m.meta[k] : JSON.stringify(m.meta[k])));
  o.push("id: " + m.id.slice(0, 8) + "…");
  for (const [k, x] of [["agent_id", m.agent], ["user_id", m.user], ["run_id", m.run]]) if (x) o.push(k + ": " + T(x));
  o.push("created: " + stamp(m.created), "updated: " + stamp(m.updated));
  return o;
}
const histText = (j) => (j.history || []).map((e) => `${stamp(e.created_at)}  ${e.event}${e.actor_id ? "  by " + T(e.actor_id) : ""}${e.event === "UPDATE" ? "\n    was: " + T(firstLine(e.old_memory || ""), 160) + "\n    now: " + T(firstLine(e.new_memory || ""), 160) : ""}`).join("\n");
function detail(m) {
  const box = h("div", { dataset: { detail: m.id }, style: "padding:0 .6em .6em;min-width:0" }), hist = h("pre", { style: "white-space:pre-wrap!important;overflow-wrap:anywhere;max-height:200px!important;margin:.3em 0", textContent: "…" });
  box.append(h("pre", { dataset: { part: "text" }, style: "white-space:pre-wrap!important;overflow-wrap:anywhere;max-height:none!important;margin:.3em 0", textContent: T(m.text) }),
    h("pre", { dataset: { part: "meta" }, style: "white-space:pre-wrap!important;overflow-wrap:anywhere;max-height:200px!important;margin:.3em 0", textContent: metaLines(m).join("\n") }),
    h("div", { className: "kv", textContent: "history" }), hist);
  call("history", { memory_id: m.id }).then((t) => { hist.textContent = histText(parseJson(t).j) || "no history"; }, (e) => { hist.textContent = /no history/.test(e.message) ? "no history" : e.message; });
  return box;
}
function memRow(m, onclick, opened) {
  return h("button", { className: "a", dataset: { id: m.id, kind: m.kind }, "aria-expanded": opened ? "true" : "false", title: "Click to read the whole memory", style: `${TOUCH};width:100%;display:block;text-align:left;padding:.4em .6em;margin:0;color:inherit;cursor:pointer;min-width:0`, onclick },
    h("div", { style: "display:flex;flex-wrap:wrap;gap:.2em .6em;align-items:baseline" }, pill(m.kind, KCOL[m.kind]), m.name ? h("b", { style: "overflow-wrap:anywhere", textContent: T(m.name, 60) }) : null,
      m.seen != null && m.kind === "experience" ? pill("seen " + m.seen, "--busy", "how often the same experience was recorded") : null,
      m.score != null ? h("span", { className: "kv", textContent: "score " + m.score }) : null, h("span", { className: "kv", textContent: "updated " + stamp(m.updated) })),
    h("div", { style: "overflow-wrap:anywhere", textContent: T(firstLine(m.text), 140) }),
    m.trigger ? h("div", { className: "kv", style: "overflow-wrap:anywhere", textContent: "trigger: " + T(m.trigger, 100) }) : null);
}

// ---- browse ----
function browse(v) {
  const q = h("input", { type: "search", placeholder: "search the words of a memory (empty: newest first)", value: bq, style: `margin:0;flex:1 1 200px;min-width:0;${TOUCH}` });
  const kind = h("select", { title: "Only this kind", style: TOUCH }, ...["all", ...KINDS].map((k) => h("option", { value: k, textContent: k === "all" ? "all kinds" : k, selected: k === bkind })));
  const its = items(), scopes = ["all", ...its.map(label)];
  const sel = h("select", { title: "Only this id", style: TOUCH }, ...scopes.map((k) => h("option", { value: k, textContent: k === "all" ? "all ids" : k, selected: k === bscope })));
  const info = h("div", { className: "kv", style: "margin:.4em 0", textContent: "…" }), list = h("div"), more = h("div", { style: "margin-top:.6em" });
  v.append(h("div", { style: "display:flex;gap:.5em;flex-wrap:wrap" }, q, kind, sel), info, list, more);
  let seq = 0; const open = new Set();
  const load = () => {
    const mine = ++seq, picked = its.filter((it) => bscope === "all" || label(it) === bscope);
    if (!picked.length) { info.textContent = ""; list.textContent = ""; list.append(noScope()); return; }
    info.textContent = "…";
    const args = { top_k: bn, ...(bkind === "all" ? {} : { kind: bkind }), ...(bq ? { query: bq } : {}) };
    gather(picked, bq ? "search" : "get_all", args, bq ? "score" : "new").then((r) => {
      if (mine !== seq) return;
      list.textContent = ""; more.textContent = "";
      const rows = r.rows.slice(0, bn);
      info.textContent = rows.length ? `${rows.length} ${bq ? "found for " + JSON.stringify(bq) : "newest"}${bkind === "all" ? "" : ", " + bkind + " only"}. Click a row for the whole memory.${r.cut ? " The answer was cut at 24 KiB: ask for fewer or narrow the filters." : ""}` : "";
      for (const e of r.errs) list.append(note(e, 1));
      if (!rows.length && !r.errs.length) list.append(note(bq ? "no memory matches " + JSON.stringify(bq) + (bkind === "all" ? "" : " as " + bkind) : "no memories for these ids" + (bkind === "all" ? "" : " as " + bkind) + ": nothing is stored under them, or they are spelled differently"));
      for (const m of rows) {
        const card = h("div", { className: "card", style: "padding:0;margin-bottom:.4em;min-width:0" }); let head;
        const toggle = () => { open.has(m.id) ? open.delete(m.id) : open.add(m.id); draw(); };
        const draw = () => { card.textContent = ""; head = memRow(m, toggle, open.has(m.id)); card.append(head); if (open.has(m.id)) card.append(detail(m)); };
        draw(); list.append(card);
      }
      if (rows.length >= bn && bn < MAXPAGE) more.append(h("button", { className: "a", textContent: "show more", title: "Ask for " + Math.min(MAXPAGE, bn + PAGE) + " (the server has no offset)", style: `${TOUCH};padding:0 .9em`, onclick: () => { bn = Math.min(MAXPAGE, bn + PAGE); load(); } }));
    }).catch((e) => { if (mine !== seq) return; info.textContent = ""; list.textContent = ""; list.append(note(e.message, 1)); });
  };
  let tm; q.oninput = () => { clearTimeout(tm); tm = setTimeout(() => { bq = q.value.trim(); bn = PAGE; load(); }, 300); };
  kind.onchange = () => { bkind = kind.value || "all"; bn = PAGE; load(); };
  sel.onchange = () => { bscope = sel.value || "all"; bn = PAGE; load(); };
  load();
}

// ---- recent ----
// There is no tool that lists changes across memories (history needs a memory id), so this is built from the newest memories and the
// history of the first ones. A deleted memory is not in get_all, so a delete never shows here.
function recent(v) {
  const its = items(), info = h("div", { className: "kv", style: "margin:.4em 0", textContent: "…" }), list = h("div");
  v.append(info, list);
  if (!its.length) { info.textContent = ""; list.append(noScope()); return; }
  gather(its, "get_all", { top_k: PAGE }).then(async (r) => {
    const rows = r.rows.slice(0, PAGE);
    info.textContent = ""; list.textContent = "";
    for (const e of r.errs) list.append(note(e, 1));
    if (!rows.length) { if (!r.errs.length) list.append(note("no memories for these ids: nothing is stored under them, or they are spelled differently")); return; }
    list.append(note("Changes of the newest " + rows.length + " memories, newest first. Deletes are not listed: the server has no tool that lists changes across memories (history needs the id of a memory, and a deleted one is not found by get_all)." + (r.cut ? " The answer was cut at 24 KiB." : "")));
    const feed = h("div", { dataset: { feed: "1" } }); list.append(feed);
    const hs = await Promise.all(rows.slice(0, 10).map((m) => call("history", { memory_id: m.id }).then((t) => (parseJson(t).j.history || []).map((e) => ({ ...e, m })), () => [])));
    const ev = hs.flat().sort((a, b) => b.created_at - a.created_at || b.id - a.id).slice(0, 40);
    if (!ev.length) feed.append(note("no history rows for these memories (an older database has none)"));
    for (const e of ev) feed.append(h("div", { className: "card", dataset: { event: e.event }, style: `${TOUCH};margin-bottom:.3em;min-width:0;overflow-wrap:anywhere` },
      h("div", { style: "display:flex;flex-wrap:wrap;gap:.2em .6em;align-items:baseline" }, h("span", { className: "kv", textContent: stamp(e.created_at) }), pill(e.event, e.event === "ADD" ? "--ok" : e.event === "DELETE" ? "--bad" : "--busy"), pill(e.m.kind, KCOL[e.m.kind]), e.actor_id ? h("span", { className: "kv", textContent: "by " + T(e.actor_id) }) : null),
      h("div", { textContent: T(firstLine(e.new_memory || e.old_memory || e.m.text), 140) }),
      e.event === "UPDATE" ? h("div", { className: "kv", textContent: "was: " + T(firstLine(e.old_memory || ""), 100) }) : null));
  }).catch((e) => { info.textContent = ""; list.textContent = ""; list.append(note(e.message, 1)); });
}

if (typeof __test !== "undefined") __test.M0 = { go, mask, parseJson, norm, stamp, gather, items };
go(view);
