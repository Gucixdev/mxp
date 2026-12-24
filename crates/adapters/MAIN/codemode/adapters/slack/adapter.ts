// Slack Web API (https://slack.com/api). The token (SLACK_TOKEN) stays on the host. Reading runs at once; `post` is a dry-run
// plan until `confirm: true`. Slack answers HTTP 200 with {"ok": false, "error": "<code>"}; that is turned into a short message.
import { type Done, type Plan, plan } from "../core.ts";
import { type Hints, call, clean, fail, limitOf, line, maxOf, oneLine, table, textOf } from "../svc.ts";

const WHO = "slack";
const H: Hints = { key: "Set SLACK_TOKEN (environment or ~/.secrets): a bot token (xoxb) or, for search, a user token (xoxp)." };
export type Opt = { limit?: number; max?: number };

const CODES: Record<string, string> = {
  invalid_auth: "the token is not valid", not_authed: "no token was sent", token_revoked: "the token was revoked", token_expired: "the token expired",
  account_inactive: "the token belongs to a deactivated account", channel_not_found: "channel not found, or the token cannot see it",
  not_in_channel: "the app is not in that channel: invite it first", is_archived: "the channel is archived", msg_too_long: "the message is too long",
  no_text: "the message has no text", not_allowed_token_type: "this call needs a user token (xoxp, scope search:read), not a bot token",
  access_denied: "access denied", restricted_action: "a workspace rule forbids this", ratelimited: "rate limited: wait and try again",
};

/** One Web API call. Throws a short message for an HTTP error and for `ok: false`. */
async function api(method: string, o: { query?: Record<string, string | number | boolean>; json?: unknown; confirm?: boolean }): Promise<any> {
  const post = o.json !== undefined;
  const x = await call(WHO, post
    ? { method: "POST", path: `/${method}`, body: JSON.stringify(o.json), headers: { "content-type": "application/json; charset=utf-8" }, confirm: o.confirm }
    : { path: `/${method}`, query: o.query }, H);
  let j: any;
  try { j = JSON.parse(x.text); } catch { throw fail(WHO, x.status, "the reply is not JSON"); }
  if (j?.ok !== true) {
    const c = String(j?.error ?? "unknown");
    const extra = c === "missing_scope" ? `: the token needs scope ${String(j?.needed ?? "?")}` : CODES[c] ? `: ${CODES[c]}` : "";
    throw fail(WHO, 200, `Slack error ${c}${extra}${/auth|token/.test(c) ? `. ${H.key}` : ""}`);
  }
  return j;
}

const when = (ts: string) => { const n = Number(ts); return Number.isFinite(n) && n > 0 ? new Date(n * 1000).toISOString().slice(0, 16) + "Z" : ""; };
const chan = (c: string) => { if (!/^[CGD][A-Z0-9]{6,30}$/.test(c ?? "")) throw fail(WHO, 0, "channel is an id such as C0123ABCD (see channels())"); return c; };
const more = (j: any) => !!j?.response_metadata?.next_cursor;

/** Messages that match a query (legacy method `search.messages`; needs a user token with scope search:read): `channel ts time user text` per line. */
export async function search(query: string, o: Opt = {}): Promise<string> {
  const q = oneLine(WHO, "query", query, 500); clean(WHO, "query", q);
  const n = limitOf(WHO, o.limit, 20, 100), max = maxOf(WHO, o.max);
  const j = await api("search.messages", { query: { query: q, count: n, sort: "timestamp" } });
  const m: any[] = j.messages?.matches ?? [];
  return table("channel\tts\ttime\tuser\ttext", m.map((x) => line(x.channel?.id, x.ts, when(x.ts), x.username || x.user, x.text)), max, (j.messages?.total ?? 0) > m.length);
}
/** Channels the token can see: `id name flags topic`. `types` is public_channel (default), private_channel, mpim, im, comma separated. */
export async function channels(o: Opt & { types?: string } = {}): Promise<string> {
  const n = limitOf(WHO, o.limit, 100, 200), max = maxOf(WHO, o.max);
  if (o.types !== undefined && !/^(public_channel|private_channel|mpim|im)(,(public_channel|private_channel|mpim|im))*$/.test(o.types)) throw fail(WHO, 0, "types is public_channel, private_channel, mpim, im (comma separated)");
  const j = await api("conversations.list", { query: { limit: n, exclude_archived: true, types: o.types ?? "public_channel" } });
  return table("id\tname\tflags\ttopic", (j.channels ?? []).map((c: any) => line(c.id, c.name ?? c.user ?? "", [c.is_private ? "private" : "", c.is_member ? "member" : ""].filter(Boolean).join(","), c.topic?.value)), max, more(j));
}
/** The latest messages of a channel id: `ts time user text` per line, newest first. `oldest` and `latest` are Slack timestamps. */
export async function history(channel: string, o: Opt & { oldest?: string; latest?: string } = {}): Promise<string> {
  const n = limitOf(WHO, o.limit, 20, 200), max = maxOf(WHO, o.max);
  const q: Record<string, string | number> = { channel: chan(channel), limit: n };
  for (const k of ["oldest", "latest"] as const) if (o[k] !== undefined) { if (!/^\d{1,12}(\.\d{1,6})?$/.test(String(o[k]))) throw fail(WHO, 0, `${k} is a Slack timestamp such as 1512085950.000216`); q[k] = String(o[k]); }
  const j = await api("conversations.history", { query: q });
  return table("ts\ttime\tuser\ttext", (j.messages ?? []).map((x: any) => line(x.ts, when(x.ts), x.user ?? x.bot_id, x.text)), max, j.has_more === true);
}
/** People of the workspace: `id name real_name flags`. */
export async function users(o: Opt = {}): Promise<string> {
  const n = limitOf(WHO, o.limit, 50, 200), max = maxOf(WHO, o.max);
  const j = await api("users.list", { query: { limit: n } });
  return table("id\tname\treal_name\tflags", (j.members ?? []).map((u: any) => line(u.id, u.name, u.real_name ?? u.profile?.real_name, [u.is_bot ? "bot" : "", u.deleted ? "deleted" : ""].filter(Boolean).join(","))), max, more(j));
}
/** Post a message (`channel` is an id or #name; `thread` is the ts of the message to answer). A dry-run plan until `confirm: true`. */
export async function post(a: { channel: string; text: string; thread?: string; confirm?: boolean }): Promise<Plan | Done<{ channel: string; ts: string }>> {
  const ch = oneLine(WHO, "channel", a.channel, 80);
  if (!/^(#[\w.-]{1,80}|[CGD][A-Z0-9]{6,30})$/.test(ch)) throw fail(WHO, 0, "channel is an id such as C0123ABCD or #name");
  const text = textOf(WHO, "text", a.text, 4000); clean(WHO, "text", text);
  if (a.thread !== undefined && !/^\d{1,12}\.\d{1,6}$/.test(a.thread)) throw fail(WHO, 0, "thread is a Slack timestamp such as 1512085950.000216");
  if (!a.confirm) return plan("slack post", WHO, { call: "POST /chat.postMessage", channel: ch, thread: a.thread, chars: text.length, text: text.slice(0, 200) });
  const j = await api("chat.postMessage", { json: { channel: ch, text, ...(a.thread ? { thread_ts: a.thread } : {}) }, confirm: true });
  return { channel: String(j.channel ?? ch), ts: String(j.ts ?? "") };
}
