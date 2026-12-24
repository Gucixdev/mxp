// Outlook calendar (Microsoft Graph, the default calendar of the account). The OAuth refresh happens on the host (same
// variables as `outlook`); nothing here sees a token. Reading runs at once; `create` is a dry-run plan until `confirm: true`.
// Times come back in UTC (header Prefer: outlook.timezone="UTC" in the manifest).
import { type Done, type Plan, brief, plan } from "../core.ts";
import { type Hints, cap, clean, fail, jcall, limitOf, line, maxOf, oneLine, table, textOf } from "../svc.ts";

const WHO = "mscal";
const H: Hints = {
  key: "Set MS_ACCESS_TOKEN, or MS_CLIENT_ID, MS_CLIENT_SECRET and MS_REFRESH_TOKEN (environment or ~/.secrets).",
  scope: "Calendars.ReadWrite",
};
export type Opt = { limit?: number; max?: number };

const RFC = /^\d{4}-\d\d-\d\dT\d\d:\d\d(:\d\d(\.\d+)?)?(Z|[+-]\d\d:\d\d)$/;
const EMAIL = /^[^\s<>,;@]+@[^\s<>,;@]+\.[^\s<>,;@]+$/;
const SEL = "id,subject,start,end,location,isCancelled";
const ref = (id: string) => encodeURIComponent(oneLine(WHO, "id", id, 300));
const rfc = (name: string, v: string) => { if (!RFC.test(v ?? "")) throw fail(WHO, 0, `${name} is RFC 3339 with an offset, e.g. 2026-12-24T09:00:00+01:00`); return v; };
/** "2026-12-24T08:00:00.0000000" (UTC, from Graph) to "2026-12-24T08:00Z". */
const utc = (x: any) => (x?.dateTime ? String(x.dateTime).slice(0, 16) + "Z" : "");
const row = (e: any) => line(e.id, utc(e.start), utc(e.end), e.subject ?? "(no title)", e.location?.displayName, e.isCancelled ? "cancelled" : "");
const HEAD = "id\tstart\tend\ttitle\twhere\tflag";

/** Events between `from` and `to` (RFC 3339 with an offset; recurring events expanded), in start order: `id start end title where flag`, times in UTC. */
export async function events(o: Opt & { from: string; to: string }): Promise<string> {
  const q = { startDateTime: rfc("from", o.from), endDateTime: rfc("to", o.to), $top: limitOf(WHO, o.limit, 20, 100), $orderby: "start/dateTime", $select: SEL };
  const j = await jcall(WHO, { path: "/calendarView", query: q }, H);
  return table(HEAD, (j.value ?? []).map(row), maxOf(WHO, o.max), !!j["@odata.nextLink"]);
}
/** Events whose title contains `query`, over the whole calendar (not time ordered): same columns as `events`. */
export async function search(query: string, o: Opt = {}): Promise<string> {
  const s = oneLine(WHO, "query", query, 200); clean(WHO, "query", s);
  const j = await jcall(WHO, { path: "/events", query: { $filter: `contains(subject,'${s.replaceAll("'", "''")}')`, $top: limitOf(WHO, o.limit, 20, 100), $select: SEL } }, H);
  return table(HEAD, (j.value ?? []).map(row), maxOf(WHO, o.max), !!j["@odata.nextLink"]);
}
/** One event: title, time (UTC), place, organizer, attendees with their answers, link and the text of the invitation. */
export async function get(id: string, o: { max?: number } = {}): Promise<string> {
  const e = await jcall(WHO, { path: `/events/${ref(id)}`, query: { $select: "id,subject,start,end,location,organizer,attendees,webLink,bodyPreview,body,isCancelled" } }, H);
  const who = (e.attendees ?? []).map((a: any) => `${a.emailAddress?.address}${a.status?.response && a.status.response !== "none" ? ` (${a.status.response})` : ""}`).join(", ");
  return cap([e.subject ?? "(no title)", `id: ${e.id}`, `when: ${utc(e.start)} to ${utc(e.end)}`, e.location?.displayName ? `where: ${e.location.displayName}` : "",
    e.organizer?.emailAddress?.address ? `organizer: ${e.organizer.emailAddress.address}` : "", who ? `attendees: ${who}` : "", e.webLink ? `link: ${e.webLink}` : "",
    "", e.body?.content ?? e.bodyPreview ?? ""].filter((x, i) => x || i === 7).join("\n"), maxOf(WHO, o.max));
}
/**
 * Create an event in the default calendar. `start` and `end` are RFC 3339 with an offset. Graph sends an invitation to every
 * attendee as soon as the event is created: the plan says so. A dry-run plan until `confirm: true`.
 */
export async function create(a: { subject: string; start: string; end: string; body?: string; location?: string; attendees?: string[]; confirm?: boolean }): Promise<Plan | Done<{ id: string; link: string }>> {
  const subject = oneLine(WHO, "subject", a.subject, 300);
  rfc("start", a.start); rfc("end", a.end);
  if (!(Date.parse(a.end) > Date.parse(a.start))) throw fail(WHO, 0, "end is not after start");
  const body = a.body === undefined ? undefined : textOf(WHO, "body", a.body, 8000);
  const location = a.location === undefined ? undefined : oneLine(WHO, "location", a.location, 300);
  const att = a.attendees ?? [];
  if (!Array.isArray(att) || att.length > 20 || att.some((x) => typeof x !== "string" || !EMAIL.test(x))) throw fail(WHO, 0, "attendees is a list of at most 20 e-mail addresses");
  for (const [w, v] of [["subject", subject], ["body", body], ["location", location]] as const) if (v) clean(WHO, w, v);
  const z = (s: string) => ({ dateTime: new Date(s).toISOString().slice(0, 19), timeZone: "UTC" });
  const json = { subject, start: z(a.start), end: z(a.end), ...(body ? { body: { contentType: "text", content: body } } : {}), ...(location ? { location: { displayName: location } } : {}),
    ...(att.length ? { attendees: att.map((address) => ({ emailAddress: { address }, type: "required" })) } : {}) };
  if (!a.confirm) return plan("mscal create", WHO, { call: "POST /events", subject, start: a.start, end: a.end, attendees: att.length, invitations_sent: att.length > 0 });
  const e = await jcall(WHO, { method: "POST", path: "/events", json, confirm: true }, H);
  return { id: String(e.id ?? ""), link: brief(String(e.webLink ?? ""), 200) };
}
