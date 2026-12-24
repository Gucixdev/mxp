// A fake HTTP server for the omniapi tests: one handler per provider name, every request logged.
// Never talks to the real services; listens on 127.0.0.1 with a free port.
export type Hit = { provider: string; method: string; path: string; query: URLSearchParams; headers: Headers; body: string };
export type Reply = { status?: number; json?: unknown; text?: string; bytes?: Uint8Array; headers?: Record<string, string> };
export type Handler = (h: Hit) => Reply | Promise<Reply>;

export function startFake(routes: Record<string, Handler>) {
  const log: Hit[] = [];
  const srv = Deno.serve({ port: 0, hostname: "127.0.0.1", onListen() {} }, async (req) => {
    const u = new URL(req.url);
    const [, provider, ...rest] = u.pathname.split("/");
    const hit: Hit = { provider, method: req.method, path: "/" + rest.join("/"), query: u.searchParams, headers: req.headers, body: await req.text() };
    log.push(hit);
    const h = routes[provider];
    if (!h) return new Response("no such provider", { status: 404 });
    const r = await h(hit);
    const headers = new Headers(r.headers);
    if (r.json !== undefined) { headers.set("content-type", "application/json"); return new Response(JSON.stringify(r.json), { status: r.status ?? 200, headers }); }
    if (r.bytes) return new Response(r.bytes as unknown as BodyInit, { status: r.status ?? 200, headers });
    const st = r.status ?? 200;
    return new Response(st === 204 || st === 205 || st === 304 ? null : (r.text ?? ""), { status: st, headers });
  });
  const url = `http://127.0.0.1:${(srv.addr as Deno.NetAddr).port}`;
  return { url, log, close: () => srv.shutdown(), sent: (p: string, m?: string) => log.filter((h) => h.provider === p && (!m || h.method === m)) };
}
