// Tiny assert helpers (no network imports: the tests run offline).
export function eq(a: unknown, b: unknown, msg = "") {
  const x = JSON.stringify(a), y = JSON.stringify(b);
  if (x !== y) throw new Error(`${msg} expected ${y}, got ${x}`);
}
export function ok(c: unknown, msg = "assertion failed") { if (!c) throw new Error(msg); }
export async function throws(f: () => Promise<unknown>, re: RegExp, msg = "") {
  try { await f(); } catch (e) { if (!re.test(String((e as Error).message))) throw new Error(`${msg} error ${(e as Error).message} does not match ${re}`); return; }
  throw new Error(`${msg} did not throw`);
}
export const KEY = (n: string) => ["FAKE", "KEY-", n, "-0123456789"].join(""); // built at run time: no secret-shaped literal
