// Tests for bestof. No network: a fake fetcher feeds the responses; each test gets its own temp folder.
import { clean, main, parseArgs, score, type Io, type Resp } from './bestof.ts';

const NOW = Date.UTC(2026, 11, 24, 12, 0, 0);
const DAY = 86400000;
const iso = (daysAgo: number) => new Date(NOW - daysAgo * DAY).toISOString();
function eq(a: unknown, b: unknown, m = '') { if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error(`${m} expected ${JSON.stringify(b)} got ${JSON.stringify(a)}`); }
function ok(c: unknown, m: string) { if (!c) throw new Error(m); }

// the fields of a GitHub repo object that the search API returns
function rep(name: string, o: Record<string, unknown> = {}) {
  return { full_name: name, html_url: 'https://github.com/' + name, stargazers_count: 100, forks_count: 10, open_issues_count: 2, size: 200,
    created_at: iso(10), pushed_at: iso(1), license: { spdx_id: 'MIT' }, description: 'a repo', topics: ['claude-skills'], ...o };
}
const ok200 = (items: unknown[], remaining = 9): Resp => ({ status: 200, remaining, reset: NOW / 1000 + 60, retryAfter: null, body: { total_count: items.length, items } });
const tmp = () => Deno.makeTempDir({ prefix: 'bestof-test-' });
function fake(handler: (u: string) => Resp) {
  const urls: string[] = [];
  return { urls, get: (u: string) => { urls.push(u); return Promise.resolve(handler(u)); } };
}
const io = (dir: string, get: Io['get']): Io => ({ get, now: () => NOW, dir });
const pad = (n: number) => String(n).padStart(2, '0');

Deno.test('rate limit: 403 with remaining 0 stops at once and says how long to wait', async () => {
  const f = fake(() => ({ status: 403, remaining: 0, reset: NOW / 1000 + 37, retryAfter: null, body: { message: 'API rate limit exceeded' } }));
  const r = await main(['--kind', 'skills'], io(await tmp(), f.get));
  eq(f.urls.length, 1, 'requests');
  eq(r.code, 3, 'exit');
  ok(r.out.length === 1 && /wait 37 s/.test(r.out[0]), r.out.join('|'));
});

Deno.test('rate limit: remaining 0 after a 200 keeps the rows and sends no further request', async () => {
  const f = fake(() => ok200([rep('o/a')], 0));
  const r = await main(['--kind', 'skills'], io(await tmp(), f.get));
  eq(f.urls.length, 1, 'requests');
  eq(r.code, 0, 'exit');
  const t = r.out.join('\n');
  ok(t.includes('o/a') && /wait 60 s/.test(t), t);
});

Deno.test('rate limit: 429 with retry-after is read', async () => {
  const f = fake(() => ({ status: 429, remaining: null, reset: null, retryAfter: 12, body: {} }));
  const r = await main([], io(await tmp(), f.get));
  ok(/wait 12 s/.test(r.out[0]), r.out.join('|'));
  eq(r.code, 3, 'exit');
});

Deno.test('hostile description and name: control characters, escape codes, 10 KB', async () => {
  const evil = '\x1b[31mred\x1b[0m\x1b]0;title\x07\x00\x07\r\n\t' + 'A'.repeat(10240) + '\u202e\x9b';
  const f = fake(() => ok200([rep('o/evil\x1b[2J', { description: evil }), rep('o/ok')]));
  const r = await main(['--kind', 'skills'], io(await tmp(), f.get));
  ok(r.out.length <= 25, 'lines ' + r.out.length);
  for (const l of r.out) {
    // deno-lint-ignore no-control-regex
    ok(!/[\x00-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/.test(l), 'control char in: ' + JSON.stringify(l));
    ok(l.length <= 150, 'row too long: ' + l.length);
  }
  ok(r.out.join('\n').includes('red'), 'text kept');
});

Deno.test('clean: strips escapes and controls, caps with two dots', () => {
  eq(clean('\x1b[31mhi\x1b[0m\x00\x07 there\n', 50), 'hi there');
  eq(clean('abcdefghij', 6), 'abcd..');
  eq(clean(null, 5), '-');
  eq(clean('\u202eabc', 9), 'abc');
});

Deno.test('zero stars and age 0 days: no division by zero, no NaN', async () => {
  const z = rep('o/z', { stargazers_count: 0, forks_count: 0, created_at: iso(0), pushed_at: iso(0) });
  const future = rep('o/f', { created_at: new Date(NOW + 5 * DAY).toISOString(), pushed_at: new Date(NOW + DAY).toISOString() });
  for (const x of [z, future]) {
    const p = score(x as never, NOW, []);
    ok(Number.isFinite(p.total), 'total ' + p.total);
  }
  eq(score(z as never, NOW, []).total, 0);
  const r = await main(['--kind', 'skills'], io(await tmp(), fake(() => ok200([z, future])).get));
  const t = r.out.join('\n');
  ok(!/NaN|Infinity|undefined|null/.test(t), t);
});

Deno.test('null licence, null description, no topics, no size', async () => {
  const n = rep('o/n', { license: null, description: null, size: undefined });
  delete (n as Record<string, unknown>).topics;
  const r = await main(['--kind', 'skills'], io(await tmp(), fake(() => ok200([n])).get));
  eq(r.code, 0, 'exit');
  const t = r.out.join('\n');
  ok(t.includes('o/n') && !/undefined|null/.test(t), t);
});

Deno.test('renamed or deleted repo: 404 in the detail fetch is skipped and counted', async () => {
  const dir = await tmp();
  await Deno.mkdir(dir + '/bestof-snapshots');
  await Deno.writeTextFile(dir + '/bestof-snapshots/2026-12-20.json', JSON.stringify({ date: '2026-12-20', stars: { 'o/gone': 50, 'o/a': 90 } }));
  const f = fake((u) => u.includes('/repos/o/gone') ? { status: 404, remaining: 50, reset: null, retryAfter: null, body: { message: 'Not Found' } } : ok200([rep('o/a', { stargazers_count: 100 })]));
  const r = await main(['--kind', 'skills'], io(dir, f.get));
  eq(r.code, 0, 'exit');
  const t = r.out.join('\n');
  ok(/gone 1/.test(t), t);
  ok(t.includes('o/a') && t.includes('+10'), t);
  ok(f.urls.some((u) => u.includes('/repos/o/gone')), 'detail fetch made');
});

Deno.test('empty result set', async () => {
  const r = await main(['--kind', 'repos'], io(await tmp(), fake(() => ok200([])).get));
  eq(r.code, 0, 'exit');
  ok(r.out.length <= 3 && /no repos/.test(r.out.join('\n')), r.out.join('|'));
});

Deno.test('snapshot: one snapshot gives no delta column, two give the real delta', async () => {
  const dir = await tmp();
  const get = fake(() => ok200([rep('o/a', { stargazers_count: 130 })])).get;
  const one = await main(['--kind', 'skills', '--snapshot'], io(dir, get));
  const file = dir + '/bestof-snapshots/2026-12-24.json';
  eq(JSON.parse(await Deno.readTextFile(file)).stars['o/a'], 130, 'snapshot content');
  ok(!one.out.join('\n').includes('d-stars'), 'no delta with one snapshot');
  ok(/snapshots 1/.test(one.out.join('\n')), one.out.join('|'));
  await Deno.writeTextFile(dir + '/bestof-snapshots/2026-12-23.json', JSON.stringify({ date: '2026-12-23', stars: { 'o/a': 100 } }));
  const two = await main(['--kind', 'skills'], io(dir, get));
  const t = two.out.join('\n');
  ok(t.includes('d-stars') && t.includes('+30'), t);
});

Deno.test('bad --window or --kind or --n is refused with one line and no request', async () => {
  for (const a of [['--window', 'decade'], ['--kind', 'pizza'], ['--n', 'x'], ['--nope']]) {
    const f = fake(() => ok200([]));
    const r = await main(a, io(await tmp(), f.get));
    eq(r.code, 2, a.join(' '));
    eq(r.out.length, 1, a.join(' '));
    eq(f.urls.length, 0, 'requests');
  }
  ok(/day\|week\|month\|year/.test((await main(['--window', 'x'], io(await tmp(), fake(() => ok200([])).get))).out[0]), 'names the choices');
});

Deno.test('parseArgs defaults and values', () => {
  const a = parseArgs([]);
  eq([a.error, a.window, a.kind, a.n, a.json, a.snapshot], [undefined, 'week', 'repos', 10, false, false]);
  const b = parseArgs(['--window', 'month', '--kind', 'skills', '--topic', 'x', '--n', '5', '--json', '--snapshot']);
  eq([b.window, b.kind, b.topic, b.n, b.json, b.snapshot], ['month', 'skills', 'x', 5, true, true]);
});

Deno.test('cache: a repeated run makes no request; budget is at most 8 requests', async () => {
  const dir = await tmp();
  const f = fake(() => ok200([rep('o/a')]));
  await main(['--kind', 'skills', '--topic', 'extra'], io(dir, f.get));
  eq(f.urls.length, 5, 'default 4 topics + 1');
  const again = await main(['--kind', 'skills', '--topic', 'extra'], io(dir, f.get));
  eq(f.urls.length, 5, 'cache hit costs nothing');
  ok(/0 requests/.test(again.out[0]), again.out[0]);
  const g = fake(() => ok200([rep('o/a')]));
  await main(['--kind', 'repos', '--window', 'day'], io(await tmp(), g.get));
  ok(g.urls.length <= 8, 'budget');
});

Deno.test('output: n rows, under 25 lines, --json writes a file and prints its path', async () => {
  const items = Array.from({ length: 30 }, (_, i) => rep('o/r' + pad(i), { stargazers_count: 100 + i }));
  const dir = await tmp();
  const r = await main(['--kind', 'skills', '--n', '10', '--json'], io(dir, fake(() => ok200(items)).get));
  ok(r.out.length <= 25, 'lines ' + r.out.length);
  eq(r.out.filter((l) => /^ *\d+ /.test(l)).length, 10, 'rows');
  const path = r.out.find((l) => l.includes('bestof-out'))!.trim();
  const data = JSON.parse(await Deno.readTextFile(path.replace(/^json: /, '')));
  ok(data.rows.length >= 10 && data.rows[0].parts && 'total' in data.rows[0].parts, 'full data in the file');
});

Deno.test('recorded fixture: a real search answer of 2026-12-24 renders five ranked rows', async () => {
  const resp = JSON.parse(await Deno.readTextFile(new URL('./fixture-search.json', import.meta.url)));
  const r = await main(['--kind', 'skills', '--n', '5'], io(await tmp(), fake(() => resp).get));
  const rows = r.out.filter((l) => /^ *\d+ /.test(l));
  eq(rows.length, 5, r.out.join('|'));
  ok(/5 repos/.test(r.out[0]), r.out[0]);
  for (const l of rows) ok(l.length <= 150, 'row length');
});
