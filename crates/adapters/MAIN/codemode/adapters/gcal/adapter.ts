// Google Calendar API v3. The OAuth refresh happens on the host (same variables as `gmail`); nothing here sees a token.
// Reading runs at once; `create` is a dry-run plan until `confirm: true`.
import { type Done, type Plan, brief, plan } from "../core.ts";
import { type Hints, cap, clean, fail, jcall, limitOf, line, maxOf, oneLine, table, textOf } from "../svc.ts";

const WHO = "gcal";
const H: Hints = {
  key: "Set GOOGLE_ACCESS_TOKEN, or GOOGLE_CLIENT_ID, GOOGLE_CLIENT_SECRET and GOOGLE_REFRESH_TOKEN (environment or ~/.secrets).",
  scope: "https://www.googleapis.com/auth/calendar",
};
export type Opt = { limit?: number; max?: number; calendar?: string };

const RFC = /^\d{4}-\d\d-\d\dT\d\d:\d\d(:\d\d(\.\d+)?)?(Z|[+-]\d\d:\d\d)$/, DAY = /^\d{4}-\d\d-\d\d$/;
const EMAIL = /^[^\s<>,;@]+@[^\s<>,;@]+\.[^\s<>,;@]+$/;
const cal = (c?: string) => encodeURIComponent(oneLine(WHO, "calendar", c ?? "primary", 200));
const t = (x: any): string => x?.dateTime ?? x?.date ?? "";
const ref = (id: string) => encodeURIComponent(oneLine(WHO, "id", id, 200));

/** The calendars of the account: `id role name`. */
export async function calendars(o: { max?: number } = {}): Promise<string> {
  const j = await jcall(WHO, { path: "/users/me/calendarList", query: { maxResults: 100 } }, H);
  return table("id\trole\tname", (j.items ?? []).map((c: any) => line(c.id, c.accessRole, c.summaryOverride ?? c.summary)), maxOf(WHO, o.max), !!j.nextPageToken);
}
/**
 * Events from `from` (default now) to `to`, in start order, recurring events expanded: `id start end title where`.
 * `from` and `to` are RFC 3339 with an offset (2026-12-24T09:00:00+01:00); `q` is a text search; `calendar` defaults to primary.
 */
export async function events(o: Opt & { from?: string; to?: string; q?: string } = {}): Promise<string> {
  const q: Record<string, string | number | boolean> = { maxResults: limitOf(WHO, o.limit, 20, 100), singleEvents: true, orderBy: "startTime" };
  for (const [k, v] of [["timeMin", o.from ?? new Date().toISOString()], ["timeMax", o.to]] as const) {
    if (v === undefined) continue;
    if (!RFC.test(v)) throw fail(WHO, 0, `${k === "timeMin" ? "from" : "to"} is RFC 3339 with an offset, e.g. 2026-12-24T09:00:00+01:00`);
    q[k] = v;
  }
  if (o.q !== undefined) { q.q = oneLine(WHO, "q", o.q, 200); clean(WHO, "q", q.q); }
  const j = await jcall(WHO, { path: `/calendars/${cal(o.calendar)}/events`, query: q }, H);
  return table("id\tstart\tend\ttitle\twhere", (j.items ?? []).map((e: any) => line(e.id, t(e.start), t(e.end), e.summary ?? "(no title)", e.location)), maxOf(WHO, o.max), !!j.nextPageToken);
}
/** One event: title, time, place, attendees with their answers, link and the description. */
export async function get(id: string, o: Opt = {}): Promise<string> {
  const e = await jcall(WHO, { path: `/calendars/${cal(o.calendar)}/events/${ref(id)}` }, H);
  const who = (e.attendees ?? []).map((a: any) => `${a.email}${a.responseStatus ? ` (${a.responseStatus})` : ""}`).join(", ");
  return cap([e.summary ?? "(no title)", `id: ${e.id}`, `when: ${t(e.start)} to ${t(e.end)}`, e.location ? `where: ${e.location}` : "", who ? `attendees: ${who}` : "",
    e.htmlLink ? `link: ${e.htmlLink}` : "", "", e.description ?? ""].filter((x, i) => x || i === 6).join("\n"), maxOf(WHO, o.max));
}

function slot(name: string, v: string): { date: string } | { dateTime: string } {
  if (DAY.test(v)) return { date: v };
  if (RFC.test(v)) return { dateTime: v };
  throw fail(WHO, 0, `${name} is a date (2026-12-24) or RFC 3339 with an offset (2026-12-24T09:00:00+01:00)`);
}
/**
 * Create an event. `start` and `end` are both dates (all day, `end` is the day after the last day) or both RFC 3339 with an offset.
 * Attendees are not told unless `notify: true`. A dry-run plan until `confirm: true`.
 */
export async function create(a: { summary: string; start: string; end: string; calendar?: string; description?: string; location?: string; attendees?: string[]; notify?: boolean; confirm?: boolean }): Promise<Plan | Done<{ id: string; link: string }>> {
  const summary = oneLine(WHO, "summary", a.summary, 300), c = cal(a.calendar);
  const start = slot("start", a.start), end = slot("end", a.end);
  if (Object.keys(start)[0] !== Object.keys(end)[0]) throw fail(WHO, 0, "start and end are both dates or both date-times");
  if (!(Date.parse(a.end) > Date.parse(a.start))) throw fail(WHO, 0, "end is not after start");
  const description = a.description === undefined ? undefined : textOf(WHO, "description", a.description, 8000);
  const location = a.location === undefined ? undefined : oneLine(WHO, "location", a.location, 300);
  const att = a.attendees ?? [];
  if (!Array.isArray(att) || att.length > 20 || att.some((x) => typeof x !== "string" || !EMAIL.test(x))) throw fail(WHO, 0, "attendees is a list of at most 20 e-mail addresses");
  for (const [w, v] of [["summary", summary], ["description", description], ["location", location]] as const) if (v) clean(WHO, w, v);
  const notify = a.notify === true;
  const body = { summary, start, end, ...(description ? { description } : {}), ...(location ? { location } : {}), ...(att.length ? { attendees: att.map((email) => ({ email })) } : {}) };
  if (!a.confirm) return plan("gcal create", WHO, { call: `POST /calendars/${c}/events?sendUpdates=${notify ? "all" : "none"}`, summary, start: a.start, end: a.end, attendees: att.length, notify: notify && att.length > 0 });
  const e = await jcall(WHO, { method: "POST", path: `/calendars/${c}/events`, query: { sendUpdates: notify ? "all" : "none" }, json: body, confirm: true }, H);
  return { id: String(e.id ?? ""), link: brief(String(e.htmlLink ?? ""), 200) };
}
