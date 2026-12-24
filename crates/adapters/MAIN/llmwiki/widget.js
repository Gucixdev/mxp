// llmwiki widget (read only): what is in a wiki (overview), its pages with a search box (pages) and what lint found (lint).
// Runs in the dashboard's sandboxed frame with `root` and `own`; own.call() reaches only this server's tools, no network, no libraries.
// Every text from the server goes through mask() before it is drawn: token-like strings, key=value pairs of secrets and key blocks are
// replaced by "[masked N chars]". Nothing is written: only read, search and lint are called, never write or ingest.
// Open a view with #w-llmwiki/overview or #w-llmwiki/overview|WIKI, #w-llmwiki/pages or #w-llmwiki/pages|SEARCH, #w-llmwiki/lint or #w-llmwiki/lint|WIKI.
// Gotchas that shape it: (1) the server has no tool that lists wikis, counts links or gives the size or date of a page, so the page asks for
// the wiki name (default `default`), reads index, log and lint once, then reads the newest READ_MAX pages one by one and counts links in and
// out and bytes itself; (2) "updated" is the date of the last log line that names the page (the log has dates, no times); (3) the gateway
// cuts one answer at 24 KiB, so a page or a lint list can end early and the widget says so.
const h = (t, a = {}, ...k) => { const e = document.createElement(t); for (const x in a) x === 'style' ? (e.style.cssText = a[x]) : x === 'dataset' ? Object.assign(e.dataset, a[x]) : (e[x] = a[x]); e.append(...k.flat().filter((y) => y != null && y !== false)); return e; };
const short = (s, n) => (s.length > n ? s.slice(0, n - 1) + '…' : s);
const call = async (tool, args) => { const r = await own.call(tool, args); if (r.isError) throw new Error(r.text); return r.text; };
const TOUCH = 'min-height:44px;min-width:44px', PAGE = 30, FIND = 30, READ_MAX = 60, BATCH = 6;
const kib = (n) => (n < 1024 ? n + ' B' : (n / 1024).toFixed(1) + ' KiB');
const byteLen = (s) => (typeof TextEncoder !== 'undefined' ? new TextEncoder().encode(s).length : s.length);
const noCut = (t) => { const s = String(t), i = s.indexOf('\n[cut:'); return i >= 0 ? { text: s.slice(0, i), cut: true } : { text: s, cut: false }; };
const readText = async (w, page) => noCut(await call('read', { page, wiki: w }));
const missing = (tool, e) => (/unknown tool|no such tool|not found|no tool/i.test(e.message) ? 'this llmwiki build has no ' + tool + ' tool: nothing to show here (' + short(e.message, 100) + ')' : e.message);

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

// ---- parsing the answers (plain text of the server) ----
const LINT = [
  { key: 'broken', head: 'broken links', label: 'broken link', hint: 'a page links to a page that does not exist' },
  { key: 'orphan', head: 'orphans, nothing links here', label: 'orphan', hint: 'no other page links to it' },
  { key: 'nosrc', head: 'pages without sources', label: 'no source', hint: 'the page cites no raw source' },
  { key: 'uncited', head: 'sources no page cites', label: 'uncited source', hint: 'a stored source that no page rests on' },
];
function parseLint(t) {
  const { text: s, cut } = noCut(t), m = /^clean: (\d+) pages, (\d+) sources/.exec(s);
  if (m) return { clean: true, pages: +m[1], sources: +m[2], kinds: [], cut };
  const kinds = []; let cur = null;
  for (const l of s.split('\n')) {
    const hd = /^(.+) \((\d+)\):$/.exec(l), k = hd && LINT.find((x) => x.head === hd[1]);
    if (k) { cur = { ...k, total: +hd[2], items: [] }; kinds.push(cur); } else if (cur && l.startsWith('  ') && l.trim()) cur.items.push(l.trim());
  }
  if (!kinds.length) throw new Error('this llmwiki build answered something the widget does not read: ' + short(s, 120));
  return { clean: false, kinds, cut };
}
const parseIndex = (t) => t.split('\n').map((l) => /^- \[\[([^\]]+)\]\] ?(.*)$/.exec(l)).filter(Boolean).map((m) => ({ name: m[1], line: m[2] }));
const parseLog = (t) => String(t).split('\n').map((l) => /^- (\d{4}-\d\d-\d\d) (page|update|ingest) (\S+)\s*(.*)$/.exec(l)).filter(Boolean).map((m) => ({ date: m[1], verb: m[2], name: m[3], rest: m[4] }));
const parseHits = (t) => (t.trim() === 'no page matches' ? [] : t.split('\n').filter(Boolean).map((l) => { const [n, s, ...r] = l.split('\t'); return { name: n, score: +s || 0, line: r.join('\t') }; }));
function splitPage(raw) {
  if (raw.startsWith('---\n')) { const rest = raw.slice(4), e = rest.indexOf('\n---\n'); if (e >= 0) { const l = rest.slice(0, e).split('\n').find((x) => x.startsWith('sources:')) || ''; return { sources: l.slice(8).split(',').map((x) => x.trim()).filter(Boolean), body: rest.slice(e + 5) }; } }
  return { sources: [], body: raw };
}
const linksOf = (body) => { const o = []; for (const m of body.matchAll(/\[\[([^\]\n|]+)(?:\|[^\]\n]*)?\]\]/g)) { const t = m[1].trim().replace(/\.md$/, ''); if (t) o.push(t); } return o; };
const bare = (name) => ({ name, line: '', title: '', size: null, out: [], inn: [], sources: [], text: null, body: null, cut: false, read: false, updated: '', at: -1 });
function fill(p, r) {
  const { sources, body } = splitPage(r.text), t = /^# (.+)$/m.exec(body);
  Object.assign(p, { text: r.text, body, sources, cut: r.cut, read: true, size: byteLen(r.text), title: t ? t[1].trim() : p.name, out: [...new Set(linksOf(body))].filter((x) => x !== p.name) });
}

// ---- state shared by the tabs ----
const VIEWS = { overview: 'what is in the wiki: pages, links, orphans, lint findings by kind, the 5 newest edits', pages: 'every page with size, links in and out and date, a search box, the text and backlinks of one page on click', lint: 'what lint found, with the page each finding refers to' };
const arg = own.arg || '', cut0 = arg.indexOf('|'), arg00 = cut0 < 0 ? arg : arg.slice(0, cut0), arg1 = cut0 < 0 ? '' : arg.slice(cut0 + 1).trim();
let view = Object.keys(VIEWS).includes(arg00) ? arg00 : 'overview', wiki = (arg00 !== 'pages' && arg1) || 'default', pq = arg00 === 'pages' ? arg1 : '', bn = PAGE, bopen = '', cache = null, gen = 0;

const navEl = h('div', { id: 'nav', style: 'display:flex;flex-wrap:wrap;gap:.4em;margin-bottom:.6em;align-items:center' }), scopeEl = h('div', { id: 'scope', style: 'display:flex;flex-wrap:wrap;gap:.4em;margin-bottom:.4em' }), hintEl = h('div', { className: 'kv', style: 'margin-bottom:.8em' }), viewEl = h('div', { id: 'view' });
root.append(navEl, scopeEl, hintEl, viewEl);
const note = (t, bad) => h('div', { className: 'kv', style: (bad ? 'color:var(--bad);' : '') + 'overflow-wrap:anywhere;margin:.3em 0', textContent: t });
const pill = (t, col, title) => h('span', { className: 'pill', title: title || '', style: col ? `color:var(${col})` : '', textContent: t });
const line = (...k) => h('div', { style: `${TOUCH};display:flex;flex-wrap:wrap;gap:.2em .6em;align-items:center;overflow-wrap:anywhere;min-width:0` }, ...k);
const BTN = `${TOUCH};width:100%;display:flex;flex-wrap:wrap;gap:.2em .6em;align-items:center;text-align:left;padding:.4em .6em;margin:0 0 .3em;color:inherit;cursor:pointer;min-width:0;overflow-wrap:anywhere`;
function bar(pct, name, label2, title) {
  return h('div', { title, style: 'display:flex;align-items:center;gap:.5em;min-width:0' },
    h('div', { style: 'flex:1;height:9px;border-radius:3px;background:var(--line);overflow:hidden' }, h('div', { style: `width:${Math.max(0, Math.min(100, pct))}%;height:100%;background:var(${name})` })),
    h('span', { style: 'min-width:2.4em;text-align:right', textContent: label2 }));
}
const emptyNote = (w) => note('no pages in the wiki ' + JSON.stringify(T(w, 60)) + ': it does not exist yet, or nothing was written to it. Type another wiki name above.');

for (const k in VIEWS) navEl.append(h('button', { className: 'a', textContent: k, title: VIEWS[k], style: `${TOUCH};padding:0 .9em`, onclick: () => go(k) }));
const wikiIn = h('input', { type: 'text', placeholder: 'wiki name', value: wiki, title: 'Wiki to read (the server cannot list wikis)', style: `margin:0;flex:1 1 200px;min-width:0;${TOUCH}` });
const reread = () => { wiki = wikiIn.value.trim() || 'default'; cache = null; bn = PAGE; go(view); };
wikiIn.onchange = reread; wikiIn.onkeydown = (e) => { if (e && e.key === 'Enter') reread(); };
scopeEl.append(wikiIn, h('button', { className: 'a', textContent: 'load', title: 'Read this wiki again', style: `${TOUCH};padding:0 .9em`, onclick: reread }));
hintEl.textContent = 'read only. The server has no tool that lists wikis, counts links or gives sizes and dates: type the wiki name; links, sizes and backlinks are counted by reading the newest ' + READ_MAX + ' pages, dates come from the log.';
function go(k) { view = k; gen++; for (const b of navEl.children) b.style.opacity = b.textContent === k ? 1 : 0.55; viewEl.textContent = ''; ({ overview, pages: pagesTab, lint: lintTab })[k](viewEl); }
const open = (name) => { bopen = name; pq = ''; go('pages'); };
own.on('show', () => { cache = null; go(view); });

// ---- reading ----
// index, log and lint once, then the newest READ_MAX pages in batches; every tab shares the result until "load" or a new "show".
const ensure = () => (cache && cache.wiki === wiki ? cache.p : (cache = { wiki, p: load(wiki) }).p);
async function load(w) {
  let idx;
  try { idx = await readText(w, 'index'); } catch (e) { if (/\bno page\b/.test(e.message)) return { wiki: w, empty: true }; throw e; }
  const [log, lint] = await Promise.all([readText(w, 'log').then((r) => r.text, () => ''), call('lint', { wiki: w }).then(parseLint, (e) => ({ err: e.message }))]);
  const events = parseLog(log), last = {};
  events.forEach((e, i) => { if (e.verb !== 'ingest') last[e.name] = { date: e.date, i }; });
  const pages = parseIndex(idx.text).map((e) => Object.assign(bare(e.name), { line: e.line, updated: last[e.name] ? last[e.name].date : '', at: last[e.name] ? last[e.name].i : -1 }));
  if (!pages.length) return { wiki: w, empty: true };
  pages.sort((a, b) => b.at - a.at || a.name.localeCompare(b.name));
  const todo = pages.slice(0, READ_MAX);
  for (let i = 0; i < todo.length; i += BATCH) await Promise.all(todo.slice(i, i + BATCH).map((p) => readText(w, p.name).then((r) => fill(p, r), () => {})));
  const byName = Object.fromEntries(pages.map((p) => [p.name, p]));
  let links = 0, brokenSeen = 0;
  for (const p of todo) for (const t of p.out) { links++; if (byName[t]) byName[t].inn.push(p.name); else brokenSeen++; }
  return { wiki: w, pages, byName, events, lint, links, brokenSeen, partial: pages.length > READ_MAX };
}

const fail = (body, mine, e) => { if (mine !== gen) return; body.textContent = ''; body.append(note(e.message, 1)); };
const partialNote = (d) => note('Links, sizes and backlinks are counted over the newest ' + READ_MAX + ' of ' + d.pages.length + ' pages: the server has no tool that counts them.');

// ---- overview ----
const tile = (key, label, value, title) => h('div', { className: 'card', dataset: { stat: key }, title: title || '', style: 'min-width:0' }, h('div', { className: 'kv', textContent: label }), h('div', { style: 'font-size:1.6em', textContent: String(value) }));
function overview(v) {
  const mine = gen, body = h('div');
  v.append(body); body.append(note('…'));
  ensure().then((d) => {
    if (mine !== gen) return;
    body.textContent = '';
    if (d.empty) { body.append(emptyNote(d.wiki)); return; }
    const L = d.lint, total = (k) => (L.kinds.find((x) => x.key === k) || { total: 0 }).total;
    const orphans = L.err ? (d.partial ? '?' : d.pages.filter((p) => !p.inn.length).length) : total('orphan');
    const found = L.err ? '?' : L.kinds.reduce((s, k) => s + k.total, 0);
    body.append(h('div', { style: 'display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,140px),1fr));gap:.6em;margin-bottom:.6em' },
      tile('pages', 'pages', d.pages.length), tile('links', 'links', d.links + (d.partial ? '+' : ''), 'distinct [[links]] per page, summed; ' + d.brokenSeen + ' point to a page that does not exist'),
      tile('orphans', 'orphan pages', orphans, 'pages that no other page links to'), tile('findings', 'lint findings', found, 'all kinds below added up')));
    body.append(h('div', { className: 'kv', textContent: 'lint findings by kind' }));
    if (L.err) body.append(note(missing('lint', { message: L.err }), 1));
    else for (const k of LINT) { const n = total(k.key); body.append(h('div', { dataset: { kind: k.key }, style: 'display:grid;grid-template-columns:8.5em 1fr;gap:.5em;align-items:center;min-height:28px' }, h('span', { textContent: k.label }), bar((n / Math.max(1, d.pages.length)) * 100, n ? '--busy' : '--ok', n, n + ' ' + k.label + ': ' + k.hint))); }
    if (!L.err && L.clean) body.append(note('lint is clean: ' + L.pages + ' pages, ' + L.sources + ' sources'));
    body.append(h('div', { className: 'kv', style: 'margin-top:.6em', textContent: 'newest edits (the log has dates, no times)' }));
    const edits = d.events.filter((e) => e.verb !== 'ingest').slice(-5).reverse();
    if (!edits.length) body.append(note('the log has no page edits yet'));
    for (const e of edits) body.append(h('button', { className: 'a', dataset: { edit: e.name }, title: 'Open this page', style: BTN, onclick: () => open(e.name) }, h('span', { className: 'kv', textContent: e.date }), pill(e.verb === 'page' ? 'new' : 'update', e.verb === 'page' ? '--ok' : '--busy'), h('span', { textContent: T(e.name, 80) })));
    if (d.partial) body.append(partialNote(d));
  }).catch((e) => fail(body, mine, e));
}

// ---- pages ----
const meta = (p) => (p.read ? (p.cut ? 'over ' : '') + kib(p.size) + ', links in ' + p.inn.length + ', links out ' + p.out.length + ', updated ' + (p.updated || 'unknown') : 'size and links not read (only the newest ' + READ_MAX + ' pages are), updated ' + (p.updated || 'unknown'));
function pageRow(p, hit, opened, onclick) {
  return h('button', { className: 'a', dataset: { id: p.name }, 'aria-expanded': opened ? 'true' : 'false', title: 'Click to read the page', style: `${TOUCH};width:100%;display:block;text-align:left;padding:.4em .6em;margin:0;color:inherit;cursor:pointer;min-width:0`, onclick },
    h('div', { style: 'display:flex;flex-wrap:wrap;gap:.2em .6em;align-items:baseline' }, h('b', { style: 'overflow-wrap:anywhere', textContent: T(p.title || p.name, 70) }), p.title && p.title !== p.name ? h('span', { className: 'kv', textContent: T(p.name, 60) }) : null, hit ? pill('score ' + hit.score, '--busy') : null),
    h('div', { className: 'kv', dataset: { part: 'meta' }, style: 'overflow-wrap:anywhere', textContent: meta(p) }),
    hit ? h('div', { style: 'overflow-wrap:anywhere', textContent: T(hit.line, 140) }) : p.line && !p.read ? h('div', { style: 'overflow-wrap:anywhere', textContent: T(p.line, 140) }) : null);
}
function detail(p, d) {
  const PRE = 'white-space:pre-wrap!important;overflow-wrap:anywhere;margin:.3em 0';
  const box = h('div', { dataset: { detail: p.name }, style: 'padding:0 .6em .6em;min-width:0' }), txt = h('pre', { dataset: { part: 'text' }, style: PRE + ';max-height:none!important', textContent: '…' }), info = h('pre', { dataset: { part: 'links' }, style: PRE + ';max-height:200px!important', textContent: '' });
  box.append(txt, info);
  const draw = (r) => {
    if (!p.read) fill(p, r);
    txt.textContent = T(p.body) + (r.cut ? '\n[the answer was cut at 24 KiB]' : '');
    info.textContent = ['sources: ' + (p.sources.length ? p.sources.map((s) => T(s)).join(', ') : 'none'), 'links to: ' + (p.out.length ? p.out.map((s) => T(s)).join(', ') : 'nothing'), 'linked from: ' + (p.inn.length ? p.inn.map((s) => T(s)).join(', ') : 'nothing links here') + (d.partial ? ' (among the newest ' + READ_MAX + ' pages)' : '')].join('\n');
  };
  (p.text != null ? Promise.resolve({ text: p.text, cut: p.cut }) : readText(wiki, p.name)).then(draw, (e) => { txt.textContent = e.message; });
  return box;
}
function pagesTab(v) {
  const mine = gen, want = bopen; bopen = '';
  const q = h('input', { type: 'search', placeholder: 'search the pages (empty: newest edit first)', value: pq, style: `margin:0;flex:1 1 200px;min-width:0;${TOUCH}` });
  const info = h('div', { className: 'kv', style: 'margin:.4em 0', textContent: '…' }), list = h('div'), more = h('div', { style: 'margin-top:.6em' });
  v.append(h('div', { style: 'display:flex;gap:.5em;flex-wrap:wrap' }, q), info, list, more);
  const opened = new Set(want ? [want] : []); let lseq = 0;
  const load2 = () => {
    const my = ++lseq; info.textContent = '…';
    Promise.all([ensure(), pq ? call('search', { query: pq, limit: FIND, wiki }).then((t) => ({ t }), (e) => ({ e })) : null]).then(([d, s]) => {
      if (mine !== gen || my !== lseq) return;
      list.textContent = ''; more.textContent = ''; info.textContent = '';
      if (d.empty) { list.append(emptyNote(d.wiki)); return; }
      let rows;
      if (pq) {
        if (s.e) { list.append(note(missing('search', s.e), 1)); return; }
        rows = parseHits(s.t).map((x) => ({ p: d.byName[x.name] || bare(x.name), hit: x }));
        if (!rows.length) list.append(note('no page matches ' + JSON.stringify(pq)));
        else info.textContent = rows.length + ' found for ' + JSON.stringify(pq) + ', best score first. Click a row for the page.';
      } else {
        const all = d.pages.slice(), i = want ? all.findIndex((p) => p.name === want) : -1;
        if (i > 0) all.unshift(...all.splice(i, 1));
        rows = all.slice(0, bn).map((p) => ({ p }));
        info.textContent = rows.length + ' of ' + all.length + ' pages, newest edit first. Click a row for the page and its backlinks.';
        if (all.length > bn) more.append(h('button', { className: 'a', textContent: 'show more', title: 'Show ' + Math.min(PAGE, all.length - bn) + ' more pages', style: `${TOUCH};padding:0 .9em`, onclick: () => { bn += PAGE; load2(); } }));
      }
      for (const { p, hit } of rows) {
        const card = h('div', { className: 'card', style: 'padding:0;margin-bottom:.4em;min-width:0' });
        const toggle = () => { opened.has(p.name) ? opened.delete(p.name) : opened.add(p.name); draw(); };
        const draw = () => { card.textContent = ''; card.append(pageRow(p, hit, opened.has(p.name), toggle)); if (opened.has(p.name)) card.append(detail(p, d)); };
        draw(); list.append(card);
      }
      if (d.partial && !pq) list.append(partialNote(d));
    }).catch((e) => { if (mine !== gen || my !== lseq) return; info.textContent = ''; list.textContent = ''; list.append(note(e.message, 1)); });
  };
  let tm; q.oninput = () => { clearTimeout(tm); tm = setTimeout(() => { pq = q.value.trim(); bn = PAGE; load2(); }, 300); };
  load2();
}

// ---- lint ----
function finding(k, it) {
  if (k.key === 'uncited') return line(pill(k.label, '--busy'), h('span', { textContent: 'raw/' + T(it, 60) }));
  const [pg, target] = k.key === 'broken' ? it.split(' -> ') : [it];
  return h('button', { className: 'a', dataset: { id: pg, kind: k.key }, title: 'Open this page', style: BTN, onclick: () => open(pg) }, pill(k.label, '--busy'), h('span', { textContent: k.key === 'broken' ? T(pg, 60) + ' links to ' + T(target || '', 60) + ', which does not exist' : T(pg, 80) }));
}
function lintTab(v) {
  const mine = gen, body = h('div');
  v.append(body); body.append(note('…'));
  ensure().then((d) => {
    if (mine !== gen) return;
    body.textContent = '';
    if (d.empty) { body.append(emptyNote(d.wiki)); return; }
    const L = d.lint;
    if (L.err) { body.append(note(missing('lint', { message: L.err }), 1)); return; }
    if (L.clean) { body.append(note('clean: ' + L.pages + ' pages, ' + L.sources + ' sources, nothing to fix')); return; }
    body.append(note(L.kinds.reduce((s, k) => s + k.total, 0) + ' findings. Click a finding to open its page.' + (L.cut ? ' The answer was cut at 24 KiB: the lists end early.' : '')));
    for (const k of L.kinds) {
      body.append(h('div', { className: 'kv', dataset: { head: k.key }, style: 'margin-top:.6em', textContent: k.label + ' (' + k.total + '): ' + k.hint }));
      for (const it of k.items) body.append(finding(k, it));
      if (k.items.length < k.total) body.append(note('showing ' + k.items.length + ' of ' + k.total));
    }
  }).catch((e) => fail(body, mine, e));
}

if (typeof __test !== 'undefined') __test.LW = { go, mask, parseLint, parseLog, parseIndex, parseHits, splitPage, linksOf };
go(view);
