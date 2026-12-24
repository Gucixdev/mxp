// bestof - rank rising GitHub repos and skill repos of a time window.
//   bestof [--window day|week|month|year] [--kind repos|skills] [--topic T] [--n 10] [--json] [--snapshot]
// The score is a proxy: the GitHub API has no star history, so it is stars per day of age (rising) times small
// factors. --snapshot saves the stars of each day to target-dev/bestof-snapshots; a later run shows the real delta.
// Needs no account: anonymous search allows 10 requests a minute, so a run sends at most 8 and caches answers 10 minutes.
// Standalone: deno run --allow-net=api.github.com --allow-read=. --allow-write=target-dev tools/bestof/bestof.ts --kind skills
// As a codemode snippet: `bestof` loads this file (net=true, args = the flags).

export type Resp = { status: number; remaining: number | null; reset: number | null; retryAfter: number | null; body: unknown };
export type Io = { get: (url: string) => Promise<Resp>; now: () => number; dir: string };
type Repo = { full_name?: string; html_url?: string; stargazers_count?: number; forks_count?: number; size?: number; created_at?: string; pushed_at?: string; license?: { spdx_id?: string } | null; description?: string | null; topics?: string[] | null };
type Opts = { window: string; kind: string; topic?: string; n: number; json: boolean; snapshot: boolean; error?: string };
type Ctx = { io: Io; used: number; hits: number; remaining: number | null; wait: number | null; errors: number };
type Snap = { stars: Record<string, number>; kind: Record<string, string> };

const DAY = 86400000;
const DAYS: Record<string, number> = { day: 1, week: 7, month: 30, year: 365 };
const MIN_STARS: Record<string, number> = { day: 20, week: 50, month: 100, year: 500 };
const SKILL_TOPICS = ['claude-skills', 'claude-code-skills', 'agent-skills', 'mcp-server'];
const MAX_REQ = 8, TTL = 600000, ROW_MAX = 150;
const NAME = /^[\w.-]+\/[\w.-]+$/;

/** Text from outside made safe for a terminal: no escape sequences, no control or bidi characters, one line, at most `max` chars. */
export function clean(s: unknown, max: number): string {
  if (typeof s !== 'string') return '-';
  const t = s.slice(0, 2000)
    // deno-lint-ignore no-control-regex
    .replace(/\x1b\][^\x07\x1b]*(\x07|\x1b\\)?/g, ' ')
    // deno-lint-ignore no-control-regex
    .replace(/\x1b\[[0-9;?]*[ -\/]*[@-~]?/g, '')
    // deno-lint-ignore no-control-regex
    .replace(/[\x00-\x1f\x7f-\x9f\u200b-\u200f\u2028\u2029\u202a-\u202e\u2066-\u2069\ufeff]/g, ' ')
    .replace(/\s+/g, ' ').trim();
  if (!t) return '-';
  return t.length > max ? t.slice(0, Math.max(max - 2, 0)) + '..' : t;
}

export function parseArgs(a: string[]): Opts {
  const o: Opts = { window: 'week', kind: 'repos', n: 10, json: false, snapshot: false };
  const bad = (m: string): Opts => ({ ...o, error: 'bestof: ' + m });
  for (let i = 0; i < a.length; i++) {
    const k = a[i];
    if (k === '--json') o.json = true;
    else if (k === '--snapshot') o.snapshot = true;
    else if (k === '--window' || k === '--kind' || k === '--topic' || k === '--n') {
      const v = a[++i];
      if (v === undefined) return bad(k + ' needs a value');
      if (k === '--window') {
        if (!Object.hasOwn(DAYS, v)) return bad('bad --window ' + JSON.stringify(clean(v, 20)) + ', use day|week|month|year');
        o.window = v;
      } else if (k === '--kind') {
        if (v !== 'repos' && v !== 'skills') return bad('bad --kind ' + JSON.stringify(clean(v, 20)) + ', use repos|skills');
        o.kind = v;
      } else if (k === '--topic') {
        if (!/^[a-z0-9][a-z0-9-]{0,49}$/i.test(v)) return bad('bad --topic, use letters, digits and dashes');
        o.topic = v;
      } else {
        if (!/^\d{1,2}$/.test(v) || +v < 1 || +v > 20) return bad('bad --n ' + JSON.stringify(clean(v, 20)) + ', use 1 to 20');
        o.n = +v;
      }
    } else return bad('unknown argument ' + JSON.stringify(clean(k, 30)) + '; usage: bestof [--window day|week|month|year] [--kind repos|skills] [--topic T] [--n N] [--json] [--snapshot]');
  }
  return o;
}

const fin = (n: unknown) => (typeof n === 'number' && Number.isFinite(n) ? n : 0);

/** The parts of the proxy score; total = rise x fork x fresh x lic x topic x size. */
export function score(r: Repo, now: number, wanted: string[]) {
  const created = Date.parse(r.created_at ?? ''), pushed = Date.parse(r.pushed_at ?? '');
  const age = Math.max(Number.isFinite(created) ? (now - created) / DAY : 365, 1);
  const push = Math.max(Number.isFinite(pushed) ? (now - pushed) / DAY : 365, 0);
  const stars = Math.max(fin(r.stargazers_count), 0), forks = Math.max(fin(r.forks_count), 0);
  const rise = stars / age;
  const forkRatio = forks / Math.max(stars, 1);
  const fork = 1 + Math.min(forkRatio, 0.5);
  const fresh = 1 / (1 + push / 30);
  const lic = r.license ? 1.1 : 1;
  const hits = (Array.isArray(r.topics) ? r.topics : []).filter((t) => wanted.includes(t)).length;
  const topic = 1 + 0.1 * Math.min(hits, 3);
  const size = typeof r.size !== 'number' ? 1 : r.size < 5 ? 0.8 : r.size >= 10 ? 1.05 : 1;
  return { age, push, rise, forkRatio, fork, fresh, lic, hits, topic, size, total: rise * fork * fresh * lic * topic * size };
}

async function realGet(url: string): Promise<Resp> {
  const r = await fetch(url, { headers: { accept: 'application/vnd.github+json', 'user-agent': 'bestof-cli', 'x-github-api-version': '2022-11-28' }, signal: AbortSignal.timeout(20000) });
  const num = (h: string) => { const v = r.headers.get(h); return v === null || v === '' || isNaN(+v) ? null : +v; };
  let body: unknown = null;
  try { body = await r.json(); } catch { /* not json */ }
  return { status: r.status, remaining: num('x-ratelimit-remaining'), reset: num('x-ratelimit-reset'), retryAfter: num('retry-after'), body };
}

async function sha1(s: string) {
  const h = await crypto.subtle.digest('SHA-1', new TextEncoder().encode(s));
  return [...new Uint8Array(h)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

/** A cached answer costs nothing; a live one costs one of the 8 requests. Returns null when no request may be sent. */
async function fetchCached(c: Ctx, url: string): Promise<Resp | null> {
  const file = `${c.io.dir}/bestof-cache/${await sha1(url)}.json`;
  try {
    const j = JSON.parse(await Deno.readTextFile(file));
    if (c.io.now() - j.ts < TTL) { c.hits++; return j.resp as Resp; }
  } catch { /* a miss */ }
  if (c.wait !== null || c.used >= MAX_REQ) return null;
  c.used++;
  let r: Resp;
  try { r = await c.io.get(url); } catch { c.errors++; return { status: 0, remaining: null, reset: null, retryAfter: null, body: null }; }
  c.remaining = r.remaining ?? c.remaining;
  if (r.status === 403 || r.status === 429 || r.remaining === 0) {
    c.wait = r.retryAfter ?? (r.reset !== null ? Math.max(Math.ceil(r.reset - c.io.now() / 1000), 1) : 60);
  }
  if (r.status === 200 || r.status === 404) {
    try {
      await Deno.mkdir(`${c.io.dir}/bestof-cache`, { recursive: true });
      await Deno.writeTextFile(file, JSON.stringify({ ts: c.io.now(), resp: r }));
    } catch { /* no cache folder: the run still works */ }
  }
  return r;
}

function queries(o: Opts, now: number): string[] {
  const since = new Date(now - DAYS[o.window] * DAY).toISOString().slice(0, 10);
  const min = MIN_STARS[o.window], t = o.topic ? ` topic:${o.topic}` : '';
  const qs = o.kind === 'repos'
    ? [`created:>${since} stars:>${min}${t}`, `pushed:>${since} stars:>${min * 20}${t}`]
    : [...new Set([...SKILL_TOPICS, ...(o.topic ? [o.topic] : [])])].map((x) => `topic:${x} created:>${since}`);
  return qs.map((q) => `https://api.github.com/search/repositories?q=${encodeURIComponent(q)}&sort=stars&order=desc&per_page=${o.kind === 'repos' ? 50 : 30}`);
}

async function snapDates(dir: string): Promise<string[]> {
  const out: string[] = [];
  try { for await (const e of Deno.readDir(dir + '/bestof-snapshots')) { const m = /^(\d{4}-\d{2}-\d{2})\.json$/.exec(e.name); if (m) out.push(m[1]); } } catch { /* no folder yet */ }
  return out.sort();
}

async function readSnap(dir: string, date: string): Promise<Snap> {
  const s: Snap = { stars: {}, kind: {} };
  try {
    const j = JSON.parse(await Deno.readTextFile(`${dir}/bestof-snapshots/${date}.json`));
    for (const [k, v] of Object.entries(j.stars ?? {})) if (NAME.test(k) && typeof v === 'number' && Number.isFinite(v)) s.stars[k] = v;
    for (const [k, v] of Object.entries(j.kind ?? {})) if (k in s.stars && (v === 'repos' || v === 'skills')) s.kind[k] = v;
  } catch { /* unreadable: no baseline */ }
  return s;
}

const add = (pool: Map<string, Repo>, it: unknown) => {
  const r = it as Repo;
  if (r && typeof r === 'object' && typeof r.full_name === 'string' && !pool.has(r.full_name)) pool.set(r.full_name, r);
};

export async function main(argv: string[], io?: Io): Promise<{ code: number; out: string[] }> {
  const o = parseArgs(argv);
  if (o.error) return { code: 2, out: [o.error] };
  const x: Io = io ?? { get: realGet, now: () => Date.now(), dir: 'target-dev' };
  const now = x.now(), today = new Date(now).toISOString().slice(0, 10);
  const c: Ctx = { io: x, used: 0, hits: 0, remaining: null, wait: null, errors: 0 };
  const wanted = o.kind === 'skills' ? [...new Set([...SKILL_TOPICS, ...(o.topic ? [o.topic] : [])])] : o.topic ? [o.topic] : [];
  const pool = new Map<string, Repo>();
  for (const u of queries(o, now)) {
    const r = await fetchCached(c, u);
    if (!r) break;
    const items = (r.body as { items?: unknown } | null)?.items;
    if (r.status === 200 && Array.isArray(items)) for (const it of items) add(pool, it);
    else if (r.status !== 403 && r.status !== 429) c.errors++;
  }
  if (pool.size === 0 && c.wait !== null) {
    const at = new Date(now + c.wait * 1000).toISOString().slice(11, 19);
    return { code: 3, out: [`bestof: rate limited, wait ${c.wait} s (until ${at} UTC); ${c.used} requests used`] };
  }
  const dates = await snapDates(x.dir);
  const baseDate = dates.filter((d) => d < today).pop();
  const base = baseDate ? await readSnap(x.dir, baseDate) : null;
  let gone = 0;
  if (base) {
    // repos of the last snapshot that the search did not return again: ask for them by name, a 404 means renamed or deleted
    const miss = Object.keys(base.stars).filter((n) => !pool.has(n) && (base.kind[n] ?? o.kind) === o.kind).sort((a, b) => base.stars[b] - base.stars[a]).slice(0, 3);
    for (const n of miss) {
      const r = await fetchCached(c, `https://api.github.com/repos/${n}`);
      if (!r) break;
      if (r.status === 200) add(pool, r.body);
      else if (r.status !== 403 && r.status !== 429) gone++;
    }
  }
  const rows = [...pool.values()].map((repo) => ({ repo, parts: score(repo, now, wanted) })).sort((a, b) => b.parts.total - a.parts.total);
  if (o.snapshot) {
    const cur = await readSnap(x.dir, today);
    for (const { repo } of rows) if (NAME.test(repo.full_name!)) { cur.stars[repo.full_name!] = fin(repo.stargazers_count); cur.kind[repo.full_name!] = o.kind; }
    await Deno.mkdir(x.dir + '/bestof-snapshots', { recursive: true });
    await Deno.writeTextFile(`${x.dir}/bestof-snapshots/${today}.json`, JSON.stringify({ date: today, stars: cur.stars, kind: cur.kind }));
    if (!dates.includes(today)) dates.push(today);
  }
  const delta = (r: Repo) => (base && r.full_name! in base.stars ? fin(r.stargazers_count) - base.stars[r.full_name!] : null);
  const head = `bestof ${o.window} ${o.kind}${o.topic ? ' topic:' + o.topic : ''}: ${c.used} requests, ${c.hits} cached, remaining ${c.remaining ?? '?'}; ${pool.size} repos${gone ? ', gone ' + gone : ''}; proxy score, no star history`;
  const out = [head];
  if (rows.length === 0) {
    out.push(c.errors ? `no repos: ${c.errors} request(s) failed` : 'no repos found for this window');
    return { code: c.errors ? 4 : 0, out };
  }
  const W = [2, 7, 6, 5, 6, 4, 5, 7, 2, 6], H = ['#', 'score', 'stars', 'age', 'rise', 'fk%', 'push', 'lic', 'tp', 'kb'];
  const line = (cells: string[], tail: string) => cells.map((v, i) => v.padStart(W[i])).join(' ') + tail;
  out.push(line(H, (base ? ' d-stars' : '') + ' repo, description'));
  const sign = (d: number) => (d > 0 ? '+' : '') + d;
  rows.slice(0, o.n).forEach(({ repo, parts: p }, i) => {
    const cells = [String(i + 1), p.total.toFixed(1), String(fin(repo.stargazers_count)), Math.round(p.age) + 'd', p.rise.toFixed(1), Math.round(100 * p.forkRatio) + '%', Math.round(p.push) + 'd', clean(repo.license ? (repo.license.spdx_id === 'NOASSERTION' ? 'other' : repo.license.spdx_id) : '', 7).replace(/^-$/, 'none'), String(p.hits), String(typeof repo.size === 'number' ? Math.round(repo.size) : '-')];
    const d = delta(repo);
    const left = line(cells, (base ? ' ' + (d === null ? '-' : sign(d)).padStart(7) : '') + ' ' + clean(repo.full_name, 50)).slice(0, ROW_MAX);
    out.push(left + (left.length < ROW_MAX - 8 ? ' ' + clean(repo.description, ROW_MAX - left.length - 1) : ''));
  });
  out.push('score = stars/age_d x (1+min(forks/stars,.5)) x 1/(1+push_d/30) x lic 1.1 x (1+.1*topic hits, max 3) x size (.8 <5 KB, 1.05 >=10 KB)');
  const notes = [base ? `d-stars against ${baseDate} (snapshots ${dates.length})` : `snapshots ${dates.length}: no baseline older than today for the delta column (use --snapshot daily)`];
  if (c.wait !== null) notes.push(`stopped by the rate limit, wait ${c.wait} s for more`);
  if (c.errors) notes.push(`${c.errors} request(s) failed`);
  out.push(notes.join('; '));
  if (o.json) {
    const file = `${x.dir}/bestof-out/${today}-${o.kind}-${o.window}.json`;
    await Deno.mkdir(x.dir + '/bestof-out', { recursive: true });
    await Deno.writeTextFile(file, JSON.stringify({ date: today, window: o.window, kind: o.kind, topic: o.topic ?? null, requests: c.used, cached: c.hits, remaining: c.remaining, baseline: baseDate ?? null, rows: rows.map(({ repo, parts }, i) => ({ rank: i + 1, full_name: clean(repo.full_name, 100), url: repo.html_url, stars: fin(repo.stargazers_count), forks: fin(repo.forks_count), created_at: repo.created_at, pushed_at: repo.pushed_at, license: repo.license?.spdx_id ?? null, description: clean(repo.description, 300), topics: repo.topics ?? [], size_kb: repo.size ?? null, d_stars: delta(repo), parts })) }, null, 1));
    out.push('json: ' + file);
  }
  return { code: 0, out };
}

if (import.meta.main) {
  const r = await main(Deno.args);
  console.log(r.out.join('\n'));
  Deno.exit(r.code);
}
