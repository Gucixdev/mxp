// Gmail. The OAuth refresh happens on the host; nothing here sees a token.
// Reading runs at once. Draft and send are dry-run plans until `confirm: true`.
import { type Done, type Plan, OmniError, b64encode, json, http, noNewline, plan } from "../core.ts";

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


export async function search(a: { query?: string; limit?: number }): Promise<Row[]> {
  const l = await json<{ messages?: { id: string }[] }>({ adapter: "gmail", path: "/messages", query: { q: a.query ?? "", maxResults: Math.max(1, Math.min(a.limit ?? 10, 50)) } });
  return await Promise.all((l.messages ?? []).map(async (m) => {
    const j = await json({ adapter: "gmail", path: `/messages/${encodeURIComponent(m.id)}`, query: { format: "metadata", metadataHeaders: ["From", "Subject", "Date"] } });
    return { id: m.id, date: hdr(j, "Date"), from: hdr(j, "From"), subject: hdr(j, "Subject") };
  }));
}
export async function read(a: { id: string }): Promise<Msg> {
  const j = await json({ adapter: "gmail", path: `/messages/${encodeURIComponent(a.id)}`, query: { format: "full" } });
  return { id: a.id, date: hdr(j, "Date"), from: hdr(j, "From"), to: hdr(j, "To"), subject: hdr(j, "Subject"), body: text(j.payload) };
}
export async function draft(a: { to: string; subject: string; body: string; confirm?: boolean }): Promise<Out> {
  check(a.to, a.subject);
  if (!a.confirm) return plan("gmail draft", "gmail", { to: a.to, subject: a.subject, chars: a.body.length });
  const j = await json({ adapter: "gmail", method: "POST", path: "/drafts", json: { message: { raw: b64url(mime(a.to, a.subject, a.body)) } }, confirm: true });
  return { id: j.id ?? "", to: a.to };
}
export async function send(a: { to: string; subject: string; body: string; confirm?: boolean }): Promise<Out> {
  check(a.to, a.subject);
  if (!a.confirm) return plan("gmail send", "gmail", { to: a.to, subject: a.subject, chars: a.body.length });
  const j = await json({ adapter: "gmail", method: "POST", path: "/messages/send", json: { raw: b64url(mime(a.to, a.subject, a.body)) }, confirm: true });
  return { id: j.id ?? "", to: a.to };
}

