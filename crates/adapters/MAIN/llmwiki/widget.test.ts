// Tests of widget.js without a browser: the overview, pages and lint tabs of the llmwiki widget, rendered against a fake DOM and a small
// fake llmwiki server that answers read, search and lint in the text formats of the real one (index lines, log lines, lint sections).
// Run: deno test --no-check --allow-all crates/adapters/MAIN/llmwiki/widget.test.ts
// The fake DOM throws on innerHTML, outerHTML, insertAdjacentHTML and srcdoc, so a widget that used them would fail here.

// No imports: the sandbox has no network, so the asserts are written here.
function assert(c: unknown, m = 'assertion failed'): asserts c { if (!c) throw new Error(m); }
function assertEquals(a: unknown, b: unknown) { const x = JSON.stringify(a), y = JSON.stringify(b); if (x !== y) throw new Error(`expected ${y}, got ${x}`); }
function assertStringIncludes(s: string, t: string) { if (!s.includes(t)) throw new Error(`${JSON.stringify(s.slice(0, 400))} does not include ${JSON.stringify(t)}`); }

const SRC = Deno.readTextFileSync(new URL('./widget.js', import.meta.url));

class Txt { nodeType = 3; parent: El | null = null; constructor(public data: string) {} get textContent() { return this.data; } }
class El {
  nodeType = 1; children: (El | Txt)[] = []; style: Record<string, string> = {}; className = ''; dataset: Record<string, string> = {}; parent: El | null = null;
  constructor(public tag: string) {}
  append(...k: (El | Txt | string)[]) { for (const x of k) { const n = typeof x === 'string' ? new Txt(x) : x; (n as { parent: El | null }).parent = this; this.children.push(n); } }
  get textContent(): string { return this.children.map((c) => c.textContent).join(''); }
  set textContent(v: string) { this.children = v === '' ? [] : [new Txt(String(v))]; }
  set innerHTML(_v: string) { throw new Error('innerHTML used'); }
  set outerHTML(_v: string) { throw new Error('outerHTML used'); }
  set srcdoc(_v: string) { throw new Error('srcdoc used'); }
  insertAdjacentHTML() { throw new Error('insertAdjacentHTML used'); }
  remove() { const p = this.parent; if (p) p.children = p.children.filter((c) => c !== this); }
  all(): El[] { const o: El[] = [this]; for (const c of this.children) if (c instanceof El) o.push(...c.all()); return o; }
}
function makeEl(tag: string) { return new Proxy(new El(tag), { set(t, k, v) { (t as unknown as Record<string, unknown>)[k as string] = v; return true; } }); }

type Call = { tool: string; args: Record<string, any> };
const HOSTILE = '<img src=x onerror=alert(1)>';
// secrets built at run time, so that no secret-shaped literal is in the source
const TOKEN = ['glpat-', 'x7Q2', 'k9Zp', 'A1b2C3d4'].join('');
const LONGKEY = ['Zx9', 'Qm4', 'Lp7', 'Tr2', 'Vb8', 'Nc5', 'Hd3', 'Jf6', 'Ks1', 'Wg0', 'Ye'].join('');   // 35 characters, letters and digits
const PW = ['pass', 'word'].join('');

// ---- a fake llmwiki: the same text formats as the real server ----
type Pg = { name: string; sources: string[]; body: string };
type Store = { pages: Pg[]; raws: string[]; log: string };
const PAGES: Pg[] = [
  { name: 'bubblewrap', sources: ['aa11'], body: '# Bubblewrap\nThe sandbox that [[codemode]] runs code in. See also [[ghost]].' },
  { name: 'codemode', sources: ['aa11'], body: '# Codemode\nRuns in [[bubblewrap]] and reads [[graphify|the graph]].' },
  { name: 'graphify', sources: [], body: '# Graphify\nCode graph of a project.' },
  { name: 'lonely', sources: [], body: '# Lonely\nNobody links here. deploy token=' + TOKEN + ' and the key ' + LONGKEY + ' and ' + PW + ': hunter22-secret' },
  { name: 'hostile', sources: [], body: '# ' + HOSTILE + '\nPlain line about a sandbox.' },
];
const LOG = '# Log\n\n- 2026-12-20 ingest aa11 Sandbox notes\n- 2026-12-21 page bubblewrap\n- 2026-12-21 page codemode\n- 2026-12-22 page graphify\n- 2026-12-23 update bubblewrap\n- 2026-12-23 page lonely\n- 2026-12-24 page hostile\n- 2026-12-24 update codemode\n';
const STORE: Store = { pages: PAGES, raws: ['aa11', 'bb22'], log: LOG };
const fileText = (p: Pg) => (p.sources.length ? `---\nsources: ${p.sources.join(', ')}\n---\n${p.body}` : p.body);
const bytes = (s: string) => new TextEncoder().encode(s).length;
const linksOf = (b: string) => [...b.matchAll(/\[\[([^\]|]+)(?:\|[^\]]*)?\]\]/g)].map((m) => m[1].trim());
const titleOf = (p: Pg) => p.body.split('\n').find((l) => l.startsWith('# '))!.slice(2);
function lintText(s: Store): string {
  const names = s.pages.map((p) => p.name).sort(), inbound = new Set<string>(), broken: string[] = [], nosrc: string[] = [], cited = new Set<string>();
  for (const p of s.pages.slice().sort((a, b) => a.name.localeCompare(b.name))) { if (!p.sources.length) nosrc.push(p.name); p.sources.forEach((x) => cited.add(x)); for (const l of linksOf(p.body)) { if (names.includes(l)) { if (l !== p.name) inbound.add(l); } else broken.push(`${p.name} -> ${l}`); } }
  const sect = (t: string, v: string[]) => (v.length ? `${t} (${v.length}):\n  ${v.join('\n  ')}\n` : '');
  const out = sect('broken links', broken) + sect('orphans, nothing links here', names.filter((n) => !inbound.has(n))) + sect('pages without sources', nosrc) + sect('sources no page cites', s.raws.filter((r) => !cited.has(r)));
  return out || `clean: ${s.pages.length} pages, ${s.raws.length} sources`;
}
function wikiServer(stores: Record<string, Store> = { default: STORE }) {
  return (c: Call): string | Error => {
    const s = stores[c.args.wiki ?? 'default'], sorted = s ? s.pages.slice().sort((a, b) => a.name.localeCompare(b.name)) : [];
    if (c.tool === 'lint') return s ? lintText(s) : 'clean: 0 pages, 0 sources';
    if (c.tool === 'search') {
      const terms = String(c.args.query).toLowerCase().split(/\s+/).filter(Boolean), hits: [number, string, string][] = [];
      for (const p of sorted) { const low = p.body.toLowerCase(), score = terms.reduce((a, w) => a + low.split(w).length - 1 + 5 * (`${p.name} ${titleOf(p)}`.toLowerCase().split(w).length - 1), 0); if (score) hits.push([score, p.name, p.body.split('\n').find((l) => terms.some((w) => l.toLowerCase().includes(w))) || '']); }
      hits.sort((a, b) => b[0] - a[0] || a[1].localeCompare(b[1]));
      return hits.length ? hits.slice(0, c.args.limit ?? 8).map((h) => [h[1], h[0], h[2]].join('\t')).join('\n') : 'no page matches';
    }
    if (c.tool !== 'read') return new Error('unexpected tool ' + c.tool);
    const no = new Error(`no page ${JSON.stringify(c.args.page)} (see \`index\`)`);
    if (!s) return no;
    if (c.args.page === 'index') return '# Index\n\n' + sorted.map((p) => `- [[${p.name}]] ${titleOf(p)}: ${p.body.split('\n').find((l) => l.trim() && !l.startsWith('#'))!.slice(0, 110)}\n`).join('');
    if (c.args.page === 'log') return s.log;
    const p = s.pages.find((x) => x.name === c.args.page);
    return p ? fileText(p) : no;
  };
}

function mount(arg: string, handler: (c: Call) => string | Error = wikiServer()) {
  const calls: Call[] = [];
  const root = makeEl('div');
  const doc = {
    createElement: (t: string) => { const e = makeEl(t); if (t === 'input') (e as unknown as Record<string, unknown>).value = ''; return e; },
    documentElement: {},
  };
  const own = {
    arg,
    call: (tool: string, args: Record<string, unknown>) => {
      calls.push({ tool, args });
      const a = handler({ tool, args });
      return Promise.resolve(a instanceof Error ? { text: a.message, isError: true } : { text: a, isError: false });
    },
    on: () => {},
  };
  const test: { LW?: Record<string, any> } = {};
  new Function('root', 'own', 'document', '__test', 'getComputedStyle', SRC)(root, own, doc, test, () => ({ getPropertyValue: () => '#888' }));
  return { root: root as unknown as El, calls, test: test.LW! };
}
const tick = (ms = 60) => new Promise((r) => setTimeout(r, ms));
const click = (e: El) => (e as unknown as { onclick: (ev: unknown) => void }).onclick({ stopPropagation() {} });
const byText = (m: { root: El }, t: string, tag?: string) => m.root.all().find((e) => (!tag || e.tag === tag) && e.textContent === t);
const rows = (m: { root: El }) => m.root.all().filter((e) => e.tag === 'button' && e.dataset.id && !e.dataset.kind);
const cssOf = (e: El) => String((e.style as unknown as { cssText?: string }).cssText ?? '');
const stat = (m: { root: El }, k: string) => m.root.all().find((e) => e.dataset.stat === k)!.children[1].textContent;

// a touch target is at least 44 px high, and nothing has a fixed width that does not fit a 360 px screen
function assertPhone(root: El) {
  for (const e of root.all()) {
    const css = cssOf(e);
    if (['button', 'input', 'select'].includes(e.tag)) assert(css.includes('min-height:44px'), `${e.tag} "${e.textContent.slice(0, 20)}" has no 44 px touch target: ${css}`);
    for (const m of css.matchAll(/(?:^|;)\s*(min-)?width:(\d+)px/g)) assert(+m[2] <= (m[1] ? 300 : 360), `fixed width ${m[0]} on ${e.tag}`);
  }
}
function assertNoMarkupElements(root: El) { for (const e of root.all()) assert(!['script', 'img', 'iframe', 'a', 'svg', 'object'].includes(e.tag), 'element ' + e.tag); }
// every string an element holds anywhere (text, value, title, placeholder, class, style, data-*): where a secret must not be
function everything(root: El): string {
  const o: string[] = [];
  for (const e of root.all()) {
    o.push(e.textContent);
    for (const [k, v] of Object.entries(e)) if (typeof v === 'string') o.push(k + '=' + v);
    o.push(cssOf(e), ...Object.values(e.dataset));
  }
  return o.join('\n');
}
function assertReadOnly(calls: Call[]) { for (const c of calls) assert(['read', 'search', 'lint'].includes(c.tool), 'a write or unknown tool was called: ' + c.tool); }
const inputs = (m: { root: El }) => m.root.all().filter((e) => e.tag === 'input') as unknown as (El & { value: string; type: string; oninput: () => void; onchange: () => void; onkeydown: (e: unknown) => void })[];
const searchBox = (m: { root: El }) => inputs(m).find((e) => e.type === 'search')!;
const nav = (m: { root: El }) => m.root.all().find((e) => (e as unknown as { id?: string }).id === 'nav')!;

Deno.test('overview: pages, links, orphans, findings, lint by kind and the 5 newest edits; read only, text only', async () => {
  const m = mount('overview');
  await tick();
  assertEquals(stat(m, 'pages'), '5');
  assertEquals(stat(m, 'links'), '4');            // bubblewrap 2 (one broken), codemode 2
  assertEquals(stat(m, 'orphans'), '2');          // lonely, hostile
  assertEquals(stat(m, 'findings'), '7');         // 1 broken + 2 orphans + 3 without sources + 1 uncited
  const kinds = m.root.all().filter((e) => e.dataset.kind).map((e) => e.dataset.kind + ':' + e.textContent);
  assertEquals(kinds, ['broken:broken link1', 'orphan:orphan2', 'nosrc:no source3', 'uncited:uncited source1']);
  assertEquals(m.root.all().filter((e) => e.dataset.edit).map((e) => e.dataset.edit), ['codemode', 'hostile', 'lonely', 'bubblewrap', 'graphify']);
  const first = m.root.all().find((e) => e.dataset.edit === 'codemode')!.textContent;
  assertStringIncludes(first, '2026-12-24'); assertStringIncludes(first, 'update');
  assertStringIncludes(m.root.textContent, 'newest edits (the log has dates, no times)');
  assert(!m.root.textContent.includes('Counted over'), 'a small wiki is counted whole');
  // index, log and lint once, then one read per page
  assertEquals(m.calls.filter((c) => c.tool === 'lint').length, 1);
  assertEquals(m.calls.filter((c) => c.tool === 'read').map((c) => c.args.page).sort(), ['bubblewrap', 'codemode', 'graphify', 'hostile', 'index', 'log', 'lonely']);
  assert(m.calls.every((c) => c.args.wiki === 'default'), 'the wiki name is passed');
  assertReadOnly(m.calls); assertNoMarkupElements(m.root); assertPhone(m.root);
});

Deno.test('overview: an empty store, an unknown wiki, an old server and a server without lint are said in a sentence', async () => {
  const empty = mount('overview', wikiServer({ default: { pages: [], raws: [], log: '' } }));
  await tick();
  assertStringIncludes(empty.root.textContent, 'no pages in the wiki "default": it does not exist yet, or nothing was written to it');
  assert(!empty.root.all().some((e) => e.dataset.stat), 'no tiles for an empty wiki');
  const other = mount('overview|nowhere'); await tick();
  assertStringIncludes(other.root.textContent, 'no pages in the wiki "nowhere"');
  assertEquals(other.calls[0].args.wiki, 'nowhere');
  const old = mount('overview', () => new Error('unknown tool read')); await tick();
  assertStringIncludes(old.root.textContent, 'unknown tool read');
  const odd = mount('overview', (c) => (c.tool === 'lint' ? 'something else entirely' : wikiServer()(c))); await tick();
  assertStringIncludes(odd.root.textContent, 'answered something the widget does not read');
  const nolint = mount('overview', (c) => (c.tool === 'lint' ? new Error('unknown tool lint') : wikiServer()(c))); await tick();
  assertStringIncludes(nolint.root.textContent, 'this llmwiki build has no lint tool');
  assertEquals(stat(nolint, 'pages'), '5'); assertEquals(stat(nolint, 'orphans'), '2'); assertEquals(stat(nolint, 'findings'), '?');   // orphans counted by the widget
  const lintTabNo = mount('lint', (c) => (c.tool === 'lint' ? new Error('unknown tool lint') : wikiServer()(c))); await tick();
  assertStringIncludes(lintTabNo.root.textContent, 'has no lint tool: nothing to show here');
  const noLog = mount('overview', (c) => (c.tool === 'read' && c.args.page === 'log' ? new Error('no page "log"') : wikiServer()(c))); await tick();
  assertStringIncludes(noLog.root.textContent, 'the log has no page edits yet');
  assertEquals(stat(noLog, 'pages'), '5');
  for (const x of [empty, other, old, odd, nolint, noLog]) { assertPhone(x.root); assertNoMarkupElements(x.root); }
});

Deno.test('pages: a row has title, size, links in and out and date; newest edit first; a click shows the text and the backlinks as text', async () => {
  const m = mount('pages');
  await tick();
  assertEquals(rows(m).map((e) => e.dataset.id), ['codemode', 'hostile', 'lonely', 'bubblewrap', 'graphify']);
  const bw = rows(m).find((e) => e.dataset.id === 'bubblewrap')!.textContent;
  assertStringIncludes(bw, 'Bubblewrap');
  assertStringIncludes(bw, `${bytes(fileText(PAGES[0])) < 1024 ? bytes(fileText(PAGES[0])) + ' B' : ''}, links in 1, links out 2, updated 2026-12-23`);
  assertStringIncludes(rows(m).find((e) => e.dataset.id === 'graphify')!.textContent, 'links in 1, links out 0, updated 2026-12-22');
  assertStringIncludes(rows(m).find((e) => e.dataset.id === 'lonely')!.textContent, 'links in 0');
  assertStringIncludes(m.root.textContent, '5 of 5 pages, newest edit first');
  assertPhone(m.root);
  const readsBefore = m.calls.length;
  click(rows(m).find((e) => e.dataset.id === 'bubblewrap')!); await tick();
  const det = m.root.all().find((e) => e.dataset.detail === 'bubblewrap')!;
  assertEquals(det.all().find((e) => e.dataset.part === 'text')!.textContent, '# Bubblewrap\nThe sandbox that [[codemode]] runs code in. See also [[ghost]].');
  assertEquals(det.all().find((e) => e.dataset.part === 'links')!.textContent, 'sources: aa11\nlinks to: codemode, ghost\nlinked from: codemode');
  assertEquals(m.calls.length, readsBefore);                   // the text was already read: no new call
  click(rows(m).find((e) => e.dataset.id === 'lonely')!); await tick();
  assertStringIncludes(m.root.all().find((e) => e.dataset.detail === 'lonely')!.all().find((e) => e.dataset.part === 'links')!.textContent, 'sources: none\nlinks to: nothing\nlinked from: nothing links here');
  click(rows(m).find((e) => e.dataset.id === 'bubblewrap')!);   // second click folds it
  assert(!m.root.all().some((e) => e.dataset.detail === 'bubblewrap'), 'folded');
  assertReadOnly(m.calls); assertNoMarkupElements(m.root); assertPhone(m.root);
});

Deno.test('pages: the search box calls the search tool once per pause, best score first; no match and a missing tool are sentences', async () => {
  const m = mount('pages');
  await tick();
  const q = searchBox(m);
  q.value = 'sandbox'; q.oninput(); q.oninput(); await tick(380);
  const s = m.calls.filter((c) => c.tool === 'search');
  assertEquals(s.length, 1);
  assertEquals(s[0].args, { query: 'sandbox', limit: 30, wiki: 'default' });
  assertEquals(rows(m).map((e) => e.dataset.id), ['bubblewrap', 'hostile']);                // 6 for the first (title + body), 1 for the second
  assertStringIncludes(rows(m)[0].textContent, 'score ');
  assertStringIncludes(rows(m)[0].textContent, 'The sandbox that [[codemode]] runs code in.');
  assertStringIncludes(m.root.textContent, '2 found for "sandbox"');
  q.value = 'zzzz'; q.oninput(); await tick(380);
  assertStringIncludes(m.root.textContent, 'no page matches "zzzz"');
  q.value = ''; q.oninput(); await tick(380);
  assertEquals(rows(m).length, 5);
  const nosearch = mount('pages|sandbox', (c) => (c.tool === 'search' ? new Error('unknown tool search') : wikiServer()(c))); await tick();
  assertStringIncludes(nosearch.root.textContent, 'this llmwiki build has no search tool');
  const routed = mount('pages|sandbox'); await tick();
  assertEquals(searchBox(routed).value, 'sandbox'); assertEquals(rows(routed).length, 2);
  assertReadOnly(m.calls); assertPhone(m.root); assertPhone(nosearch.root);
});

Deno.test('pages: a wiki over 60 pages reads the newest 60, says so, pages 30 at a time', async () => {
  const many: Pg[] = Array.from({ length: 70 }, (_, i) => ({ name: 'p' + String(i).padStart(2, '0'), sources: ['aa11'], body: `# Page ${i}\nSee [[p${String((i + 1) % 70).padStart(2, '0')}]].` }));
  const log = many.map((p) => `- 2026-12-${String(1 + (+p.name.slice(1) % 20)).padStart(2, '0')} page ${p.name}\n`).join('');
  const m = mount('pages', wikiServer({ default: { pages: many, raws: ['aa11'], log } }));
  await tick(200);
  assertEquals(m.calls.filter((c) => c.tool === 'read' && c.args.page.startsWith('p')).length, 60);
  assertEquals(rows(m).length, 30);
  assertStringIncludes(m.root.textContent, '30 of 70 pages');
  assertStringIncludes(m.root.textContent, 'counted over the newest 60 of 70 pages');
  click(byText(m, 'show more', 'button')!); await tick(200);
  assertEquals(rows(m).length, 60);
  click(byText(m, 'show more', 'button')!); await tick(200);
  assertEquals(rows(m).length, 70); assert(!byText(m, 'show more', 'button'), 'complete: no button');
  const unread = rows(m).find((e) => e.dataset.id === 'p00')!;                                // the oldest edit is not read
  assertStringIncludes(unread.textContent, 'size and links not read');
  click(unread); await tick();                                                              // a click reads it
  assertStringIncludes(m.root.all().find((e) => e.dataset.detail === 'p00')!.textContent, 'See [[p01]].');
  assertStringIncludes(m.root.all().find((e) => e.dataset.detail === 'p00')!.textContent, '(among the newest 60 pages)');
  const ov = mount('overview', wikiServer({ default: { pages: many, raws: ['aa11'], log } })); await tick(200);
  assertEquals(stat(ov, 'pages'), '70'); assert(stat(ov, 'links').endsWith('+'), 'links are a lower bound: ' + stat(ov, 'links'));
  assertPhone(m.root); assertPhone(ov.root);
});

Deno.test('lint: findings by kind with the page each refers to; a click opens that page; clean and cut answers', async () => {
  const m = mount('lint');
  await tick();
  assertEquals(m.root.all().filter((e) => e.dataset.head).map((e) => e.dataset.head), ['broken', 'orphan', 'nosrc', 'uncited']);
  assertStringIncludes(m.root.textContent, '7 findings. Click a finding to open its page.');
  const items = m.root.all().filter((e) => e.tag === 'button' && e.dataset.kind).map((e) => e.dataset.kind + ':' + e.dataset.id);
  assertEquals(items, ['broken:bubblewrap', 'orphan:hostile', 'orphan:lonely', 'nosrc:graphify', 'nosrc:hostile', 'nosrc:lonely']);
  assertStringIncludes(m.root.all().find((e) => e.dataset.kind === 'broken')!.textContent, 'bubblewrap links to ghost, which does not exist');
  assertStringIncludes(m.root.textContent, 'raw/bb22');                                         // an uncited source has no page to open
  assert(!m.root.all().some((e) => e.tag === 'button' && e.textContent.includes('bb22')), 'no button for a source');
  click(m.root.all().find((e) => e.dataset.kind === 'orphan' && e.dataset.id === 'lonely')!); await tick();
  assert(m.root.all().some((e) => e.dataset.detail === 'lonely'), 'the pages tab opened the page');
  assertEquals(rows(m)[0].dataset.id, 'lonely');                                                   // it is listed first
  const clean = mount('lint', wikiServer({ default: { pages: PAGES.slice(1, 2), raws: ['aa11'], log: LOG } })); await tick();
  const ok = mount('lint', (c) => (c.tool === 'lint' ? 'clean: 12 pages, 3 sources' : wikiServer()(c))); await tick();
  assertStringIncludes(ok.root.textContent, 'clean: 12 pages, 3 sources, nothing to fix');
  const cutText = lintText(STORE).slice(0, 80) + '\n[cut: 80 of 900 bytes shown; full text in /state/blobs/x.txt]';
  const cut = mount('lint', (c) => (c.tool === 'lint' ? cutText : wikiServer()(c))); await tick();
  assertStringIncludes(cut.root.textContent, 'The answer was cut at 24 KiB');
  assertStringIncludes(cut.root.textContent, 'showing ');
  assert(!cut.root.textContent.includes('/state/blobs'), 'the path of the cut file is not drawn');
  assertStringIncludes(clean.root.textContent, 'findings');   // one page, one source: still has findings
  for (const x of [m, ok, cut]) { assertPhone(x.root); assertNoMarkupElements(x.root); assertReadOnly(x.calls); }
});

Deno.test('mask: tokens, key=value secrets and long random strings are replaced, ordinary text and paths are not', () => {
  const { mask } = mount('overview').test;
  assertEquals(mask('plain words and /opt/demo/crates/adapters/llmwiki/widget.js'), 'plain words and /opt/demo/crates/adapters/llmwiki/widget.js');
  assertEquals(mask('[[rust/ownership]] and a-long-snake-case_page-name-without-digits-at-all'), '[[rust/ownership]] and a-long-snake-case_page-name-without-digits-at-all');
  assert(!mask('use ' + TOKEN + ' now').includes('x7Q2'), 'glpat token');
  assert(!mask('key ' + LONGKEY).includes('Qm4'), 'long mixed string');
  assert(!mask(PW + ': hunter22-secret').includes('hunter22'), 'password value');
  assertEquals(mask(null), '');
});

Deno.test('secrets and hostile text: never drawn as a secret, never as an element', async () => {
  const m = mount('pages');
  await tick();
  click(rows(m).find((e) => e.dataset.id === 'lonely')!); click(rows(m).find((e) => e.dataset.id === 'hostile')!); await tick();
  const t = m.root.all().find((e) => e.dataset.detail === 'lonely')!.all().find((e) => e.dataset.part === 'text')!.textContent;
  assertStringIncludes(t, 'token=[masked'); assertStringIncludes(t, PW + ': [masked');
  assertStringIncludes(m.root.textContent, HOSTILE);                                           // as text
  const q = searchBox(m); q.value = 'token'; q.oninput(); await tick(380);
  for (const arg of ['overview', 'pages', 'lint']) {
    const x = mount(arg); await tick(); for (const r of rows(x)) click(r); await tick();
    const p = everything(x.root);
    for (const s of [TOKEN, 'x7Q2', LONGKEY, 'Qm4', 'hunter22']) assert(!p.includes(s), arg + ' shows ' + s);
  }
  const p = everything(m.root);
  for (const s of [TOKEN, 'x7Q2', LONGKEY, 'Qm4', 'hunter22']) assert(!p.includes(s), 'secret part on the page: ' + s);
  assertNoMarkupElements(m.root); assertPhone(m.root);
  // a secret in the search line and in the index summary of an unread page
  const s2 = mount('pages|deploy'); await tick();
  assertStringIncludes(s2.root.textContent, 'token=[masked');
  assert(!everything(s2.root).includes(TOKEN), 'search line masked');
});

Deno.test('tabs: three views, routes pick the wiki, the wiki box re-reads, parsers read the text formats', async () => {
  const m = mount('pages');
  await tick();
  assertEquals(nav(m).children.map((b) => b.textContent), ['overview', 'pages', 'lint']);
  click(nav(m).children[0] as El); await tick();
  assertStringIncludes(m.root.textContent, 'lint findings by kind');
  click(nav(m).children[2] as El); await tick();
  assertStringIncludes(m.root.textContent, 'findings. Click a finding');
  const before = m.calls.length;
  click(nav(m).children[1] as El); await tick();
  assertEquals(m.calls.length, before);                                                       // switching tabs reuses what was read
  const [w] = inputs(m); assertEquals(w.value, 'default'); w.value = 'notes'; w.onchange(); await tick();
  assert(m.calls.some((c) => c.args.wiki === 'notes'), 'the new wiki is read');
  assertStringIncludes(m.root.textContent, 'no pages in the wiki "notes"');
  assertStringIncludes(m.root.textContent, 'read only');
  const routed = mount('lint|team'); await tick();
  assertEquals(routed.calls[0].args.wiki, 'team'); assertEquals(inputs(routed)[0].value, 'team');
  const { parseLint, parseLog, parseIndex, parseHits, splitPage, linksOf: lo } = m.test;
  assertEquals(parseLint('clean: 3 pages, 1 sources'), { clean: true, pages: 3, sources: 1, kinds: [], cut: false });
  assertEquals(parseLint('orphans, nothing links here (2):\n  a\n  b/c\n').kinds[0].items, ['a', 'b/c']);
  assertEquals(parseLog('# Log\n\n- 2026-01-02 ingest ab12 A title\n- 2026-01-03 update x/y\n').map((e: any) => e.verb + ':' + e.name), ['ingest:ab12', 'update:x/y']);
  assertEquals(parseIndex('# Index\n\n- [[a/b]] T: first line\n'), [{ name: 'a/b', line: 'T: first line' }]);
  assertEquals(parseHits('a\t7\tfirst: line\nb\t2\tother'), [{ name: 'a', score: 7, line: 'first: line' }, { name: 'b', score: 2, line: 'other' }]);
  assertEquals(parseHits('no page matches'), []);
  assertEquals(splitPage('---\nsources: a1, b2\n---\n# T'), { sources: ['a1', 'b2'], body: '# T' });
  assertEquals(lo('[[x/y|why]] and [[z.md]] and [[ q ]]'), ['x/y', 'z', 'q']);
  assertPhone(m.root); assertReadOnly(m.calls);
});
