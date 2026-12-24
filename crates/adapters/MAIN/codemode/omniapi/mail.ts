// Gmail and Outlook (Microsoft Graph). The OAuth refresh happens on the host; nothing here sees a token.
// Reading runs at once. Draft and send are dry-run plans until `confirm: true`.
import { type Done, type Plan, OmniError, b64encode, json, http, noNewline, plan } from "./core.ts";

export type Row = { id: string; date: string; from: string; subject: string };
export type Msg = Row & { to: string; body: string };
type Out = Plan | Done<{ id: string; to: string }>;

const b64url = (s: string) => b64encode(new TextEncoder().encode(s)).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
const unb64url = (s: string) => new TextDecoder().decode(Uint8Array.from(atob(s.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0)));

function check(to: string, subject: string) {
  noNewline("to", to); noNewline("subject", subject);
  if (!/^[^\s<>,;]+@[^\s<>,;]+(\s*,\s*[^\s<>,;]+@[^\s<>,;]+)*$/.test(to.trim())) throw new OmniError("", 0, `to is not a list of addresses: ${to.slice(0, 60)}`);
}

function mime(to: string, subject: string, body: string): string {
  const enc = /[^\x20-\x7e]/.test(subject) ? `=?UTF-8?B?${b64encode(new TextEncoder().encode(subject))}?=` : subject;
  return `To: ${to}\r\nSubject: ${enc}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset="UTF-8"\r\nContent-Transfer-Encoding: base64\r\n\r\n${b64encode(new TextEncoder().encode(body)).replace(/(.{76})/g, "$1\r\n")}`;
}

const hdr = (m: any, n: string): string => (m.payload?.headers ?? []).find((h: any) => h.name.toLowerCase() === n.toLowerCase())?.value ?? "";
function text(part: any): string {
  if (part?.mimeType === "text/plain" && part.body?.data) return unb64url(part.body.data);
  for (const p of part?.parts ?? []) { const t = text(p); if (t) return t; }
  return part?.mimeType === "text/html" && part.body?.data ? unb64url(part.body.data) : "";
}

export const gmail = {
  async search(a: { query?: string; limit?: number }): Promise<Row[]> {
    const l = await json<{ messages?: { id: string }[] }>({ provider: "gmail", path: "/messages", query: { q: a.query ?? "", maxResults: Math.max(1, Math.min(a.limit ?? 10, 50)) } });
    return await Promise.all((l.messages ?? []).map(async (m) => {
      const j = await json({ provider: "gmail", path: `/messages/${encodeURIComponent(m.id)}`, query: { format: "metadata", metadataHeaders: ["From", "Subject", "Date"] } });
      return { id: m.id, date: hdr(j, "Date"), from: hdr(j, "From"), subject: hdr(j, "Subject") };
    }));
  },
  async read(a: { id: string }): Promise<Msg> {
    const j = await json({ provider: "gmail", path: `/messages/${encodeURIComponent(a.id)}`, query: { format: "full" } });
    return { id: a.id, date: hdr(j, "Date"), from: hdr(j, "From"), to: hdr(j, "To"), subject: hdr(j, "Subject"), body: text(j.payload) };
  },
  async draft(a: { to: string; subject: string; body: string; confirm?: boolean }): Promise<Out> {
    check(a.to, a.subject);
    if (!a.confirm) return plan("gmail draft", "gmail", { to: a.to, subject: a.subject, chars: a.body.length });
    const j = await json({ provider: "gmail", method: "POST", path: "/drafts", json: { message: { raw: b64url(mime(a.to, a.subject, a.body)) } }, confirm: true });
    return { id: j.id ?? "", to: a.to };
  },
  async send(a: { to: string; subject: string; body: string; confirm?: boolean }): Promise<Out> {
    check(a.to, a.subject);
    if (!a.confirm) return plan("gmail send", "gmail", { to: a.to, subject: a.subject, chars: a.body.length });
    const j = await json({ provider: "gmail", method: "POST", path: "/messages/send", json: { raw: b64url(mime(a.to, a.subject, a.body)) }, confirm: true });
    return { id: j.id ?? "", to: a.to };
  },
};

const who = (x: any) => { const e = x?.emailAddress ?? {}; return `${e.name ?? ""} <${e.address ?? ""}>`.trim(); };
const message = (to: string, subject: string, body: string) => ({ subject, body: { contentType: "Text", content: body }, toRecipients: to.split(",").map((s) => s.trim()).filter(Boolean).map((address) => ({ emailAddress: { address } })) });

export const outlook = {
  async search(a: { query?: string; limit?: number }): Promise<Row[]> {
    const q: Record<string, string | number> = { $top: Math.max(1, Math.min(a.limit ?? 10, 50)), $select: "id,subject,from,receivedDateTime" };
    if (a.query) q.$search = `"${a.query.replaceAll('"', "")}"`;
    const j = await json<{ value?: any[] }>({ provider: "outlook", path: "/messages", query: q });
    return (j.value ?? []).map((m) => ({ id: m.id, date: m.receivedDateTime ?? "", from: who(m.from), subject: m.subject ?? "" }));
  },
  async read(a: { id: string }): Promise<Msg> {
    const m = await json({ provider: "outlook", path: `/messages/${encodeURIComponent(a.id)}`, query: { $select: "subject,from,toRecipients,receivedDateTime,body" } });
    return { id: a.id, date: m.receivedDateTime ?? "", from: who(m.from), to: (m.toRecipients ?? []).map(who).join(", "), subject: m.subject ?? "", body: m.body?.content ?? "" };
  },
  async draft(a: { to: string; subject: string; body: string; confirm?: boolean }): Promise<Out> {
    check(a.to, a.subject);
    if (!a.confirm) return plan("outlook draft", "outlook", { to: a.to, subject: a.subject, chars: a.body.length });
    const j = await json({ provider: "outlook", method: "POST", path: "/messages", json: message(a.to, a.subject, a.body), confirm: true });
    return { id: j.id ?? "", to: a.to };
  },
  async send(a: { to: string; subject: string; body: string; confirm?: boolean }): Promise<Out> {
    check(a.to, a.subject);
    if (!a.confirm) return plan("outlook send", "outlook", { to: a.to, subject: a.subject, chars: a.body.length });
    const r = await http({ provider: "outlook", method: "POST", path: "/sendMail", json: { message: message(a.to, a.subject, a.body), saveToSentItems: true }, confirm: true });
    if (!r.ok) throw new OmniError("outlook", r.status, `outlook: ${r.status} ${r.text.slice(0, 200)}`);
    return { id: "", to: a.to };
  },
};
