// Outlook (Microsoft Graph). The OAuth refresh happens on the host; nothing here sees a token.
// Reading runs at once. Draft and send are dry-run plans until `confirm: true`.
import { type Done, type Plan, OmniError, json, http, noNewline, plan } from "../core.ts";

export type Row = { id: string; date: string; from: string; subject: string };
export type Msg = Row & { to: string; body: string };
type Out = Plan | Done<{ id: string; to: string }>;


function check(to: string, subject: string) {
  noNewline("to", to); noNewline("subject", subject);
  if (!/^[^\s<>,;]+@[^\s<>,;]+(\s*,\s*[^\s<>,;]+@[^\s<>,;]+)*$/.test(to.trim())) throw new OmniError("", 0, `to is not a list of addresses: ${to.slice(0, 60)}`);
}

const who = (x: any) => { const e = x?.emailAddress ?? {}; return `${e.name ?? ""} <${e.address ?? ""}>`.trim(); };
const message = (to: string, subject: string, body: string) => ({ subject, body: { contentType: "Text", content: body }, toRecipients: to.split(",").map((s) => s.trim()).filter(Boolean).map((address) => ({ emailAddress: { address } })) });



export async function search(a: { query?: string; limit?: number }): Promise<Row[]> {
  const q: Record<string, string | number> = { $top: Math.max(1, Math.min(a.limit ?? 10, 50)), $select: "id,subject,from,receivedDateTime" };
  if (a.query) q.$search = `"${a.query.replaceAll('"', "")}"`;
  const j = await json<{ value?: any[] }>({ adapter: "outlook", path: "/messages", query: q });
  return (j.value ?? []).map((m) => ({ id: m.id, date: m.receivedDateTime ?? "", from: who(m.from), subject: m.subject ?? "" }));
}
export async function read(a: { id: string }): Promise<Msg> {
  const m = await json({ adapter: "outlook", path: `/messages/${encodeURIComponent(a.id)}`, query: { $select: "subject,from,toRecipients,receivedDateTime,body" } });
  return { id: a.id, date: m.receivedDateTime ?? "", from: who(m.from), to: (m.toRecipients ?? []).map(who).join(", "), subject: m.subject ?? "", body: m.body?.content ?? "" };
}
export async function draft(a: { to: string; subject: string; body: string; confirm?: boolean }): Promise<Out> {
  check(a.to, a.subject);
  if (!a.confirm) return plan("outlook draft", "outlook", { to: a.to, subject: a.subject, chars: a.body.length });
  const j = await json({ adapter: "outlook", method: "POST", path: "/messages", json: message(a.to, a.subject, a.body), confirm: true });
  return { id: j.id ?? "", to: a.to };
}
export async function send(a: { to: string; subject: string; body: string; confirm?: boolean }): Promise<Out> {
  check(a.to, a.subject);
  if (!a.confirm) return plan("outlook send", "outlook", { to: a.to, subject: a.subject, chars: a.body.length });
  const r = await http({ adapter: "outlook", method: "POST", path: "/sendMail", json: { message: message(a.to, a.subject, a.body), saveToSentItems: true }, confirm: true });
  if (!r.ok) throw new OmniError("outlook", r.status, `outlook: ${r.status} ${r.text.slice(0, 200)}`);
  return { id: "", to: a.to };
}

