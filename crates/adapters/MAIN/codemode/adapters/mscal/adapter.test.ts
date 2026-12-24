import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, ok, throws, KEY } from "../test/t.ts";
import { dryRunAll } from "../test/conform.ts";
import * as mscal from "./adapter.ts";

const TOK = ["fa", "ke", "-mscal-", "1"].join("");
const keys = { MS_CLIENT_ID: "cid", MS_REFRESH_TOKEN: KEY("msrefresh") };
const ev = (i: number) => ({ id: "ev" + i, subject: "Meeting " + i, start: { dateTime: "2026-12-24T08:00:00.0000000", timeZone: "UTC" }, end: { dateTime: "2026-12-24T09:00:00.0000000", timeZone: "UTC" }, location: { displayName: "Room " + i + " " + "x".repeat(70) } });

const fake = (tokenStatus = 200) => startFake({
  mscal: (h) => {
    if (h.path === "/token") return tokenStatus === 200 ? { json: { access_token: TOK, expires_in: 3600 } } : { status: tokenStatus, json: { error: "invalid_grant" } };
    if (h.path === "/calendarView") {
      if (h.query.get("startDateTime") === "2030-01-01T00:00:00Z") return { status: 429, headers: { "retry-after": "23" }, json: { error: { code: "TooManyRequests", message: "Application is over its MailboxConcurrency limit." } } };
      if (h.query.get("startDateTime") === "2031-01-01T00:00:00Z") return { json: { value: Array.from({ length: 100 }, (_, i) => ev(i)), "@odata.nextLink": "https://graph.microsoft.com/next" } };
      return { json: { value: [ev(1), { id: "ev2", subject: "Off", isCancelled: true, start: { dateTime: "2026-12-25T00:00:00.0000000" }, end: { dateTime: "2026-12-26T00:00:00.0000000" } }] } };
    }
    if (h.path === "/events" && h.method === "GET") return { json: { value: [ev(3)] } };
    if (h.path === "/events/ev1") return { json: { ...ev(1), organizer: { emailAddress: { address: "boss@x.test" } }, attendees: [{ emailAddress: { address: "a@x.test" }, status: { response: "accepted" } }, { emailAddress: { address: "b@x.test" }, status: { response: "none" } }], webLink: "https://outlook.office.com/ev1", body: { content: "agenda" } } };
    if (h.path === "/events/denied") return { status: 403, json: { error: { code: "ErrorAccessDenied", message: "Access is denied. Check credentials and try again." } } };
    if (h.path === "/events/gone") return { status: 404, json: { error: { code: "ErrorItemNotFound", message: "The specified object was not found in the store." } } };
    if (h.path === "/events" && h.method === "POST") return { status: 201, json: { id: "new1", webLink: "https://outlook.office.com/new1" } };
    return { status: 404, text: "?" };
  },
});

Deno.test("mscal: events, search and get read with the refreshed token and answer as short lines in UTC", async () => {
  const f = fake(); useFake(f, keys);
  const e = (await mscal.events({ from: "2026-12-24T00:00:00+01:00", to: "2026-12-27T00:00:00Z", limit: 5 })).split("\n");
  eq(e[0], "id\tstart\tend\ttitle\twhere\tflag");
  ok(e[1].startsWith("ev1\t2026-12-24T08:00Z\t2026-12-24T09:00Z\tMeeting 1\tRoom 1"));
  eq(e[2], "ev2\t2026-12-25T00:00Z\t2026-12-26T00:00Z\tOff\t\tcancelled");
  const q = f.sent("mscal").find((h) => h.path === "/calendarView")!.query;
  eq([q.get("startDateTime"), q.get("$top"), q.get("$orderby")], ["2026-12-24T00:00:00+01:00", "5", "start/dateTime"]);
  ok((await mscal.search("it's")).includes("ev3\t"));
  eq(f.sent("mscal").find((h) => h.path === "/events")!.query.get("$filter"), "contains(subject,'it''s')");
  const g = await mscal.get("ev1");
  ok(g.includes("attendees: a@x.test (accepted), b@x.test\n") && g.includes("organizer: boss@x.test") && g.endsWith("\n\nagenda"), g);
  ok(f.sent("mscal", "GET").filter((h) => h.path !== "/token").every((h) => h.headers.get("authorization") === "Bearer " + TOK && /outlook.timezone="UTC"/.test(h.headers.get("prefer")!)));
  eq(f.sent("mscal", "POST").length, 1, "only the token request is a POST");
  await f.close();
});

Deno.test("mscal: errors say what happened (403, 404, bad refresh), no token names the variables", async () => {
  const f = fake(); useFake(f, keys);
  await throws(() => mscal.get("denied"), /^mscal: HTTP 403: access denied \(the token needs Calendars.ReadWrite\): Access is denied/);
  await throws(() => mscal.get("gone"), /^mscal: HTTP 404: not found: The specified object was not found in the store\.$/);
  await throws(() => mscal.events({ from: "today", to: "2026-12-27T00:00:00Z" }), /from is RFC 3339 with an offset/);
  await f.close();
  const f2 = fake(400); useFake(f2, keys);
  await throws(() => mscal.search("x"), /^mscal: the token endpoint refused the refresh \(HTTP 400\)\. Set MS_ACCESS_TOKEN/);
  await f2.close();
  const f3 = fake(); useFake(f3, {});
  await throws(() => mscal.search("x"), /^mscal: no token\. Set MS_ACCESS_TOKEN, or MS_CLIENT_ID/);
  await f3.close();
});

Deno.test("mscal: a long answer is cut with a [cut: ...] footer and says when more exist; 429 gives the wait", async () => {
  const f = fake(); useFake(f, { MS_ACCESS_TOKEN: TOK });
  const t = (await mscal.events({ from: "2031-01-01T00:00:00Z", to: "2031-02-01T00:00:00Z", limit: 100, max: 1200 })).split("\n");
  ok(t.at(-2)!.startsWith("[cut: "), t.at(-2));
  eq(t.at(-1), "[more exist: raise limit or narrow the query]");
  await throws(() => mscal.events({ from: "2030-01-01T00:00:00Z", to: "2030-02-01T00:00:00Z" }), /^mscal: rate limited \(HTTP 429\): wait 23 s, then try again$/);
  await f.close();
});

Deno.test("mscal: text that looks like a secret, a local path or an e-mail address is refused", async () => {
  const f = fake(); useFake(f, { MS_ACCESS_TOKEN: TOK });
  const secret = ["gh", "p_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4"].join("");
  const base = { start: "2026-12-24T09:00:00+01:00", end: "2026-12-24T10:00:00+01:00", confirm: true };
  await throws(() => mscal.create({ ...base, subject: "x " + secret }), /a secret/);
  await throws(() => mscal.create({ ...base, subject: "x", body: "see /home/user/a.txt" }), /a local path/);
  await throws(() => mscal.create({ ...base, subject: "x", location: "a@b.test" }), /an e-mail address/);
  await throws(() => mscal.search("a@b.test"), /e-mail address/);
  eq(f.log.length, 0);
  await f.close();
});

Deno.test("mscal: create is a plan without confirm (it says invitations go out) and one POST with it", async () => {
  const f = fake(); useFake(f, { MS_ACCESS_TOKEN: TOK });
  const a = { subject: "Review", start: "2026-12-24T09:00:00+01:00", end: "2026-12-24T10:00:00+01:00", attendees: ["a@x.test"] };
  const p: any = await mscal.create(a);
  eq([p.dry_run, p.plan.call, p.plan.attendees, p.plan.invitations_sent], [true, "POST /events", 1, true]);
  await dryRunAll("mscal", f, { create: () => mscal.create(a) });
  eq(await mscal.create({ ...a, body: "hi", confirm: true }), { id: "new1", link: "https://outlook.office.com/new1" });
  const s = f.sent("mscal", "POST");
  eq(s.length, 1);
  eq(JSON.parse(s[0].body), { subject: "Review", start: { dateTime: "2026-12-24T08:00:00", timeZone: "UTC" }, end: { dateTime: "2026-12-24T09:00:00", timeZone: "UTC" }, body: { contentType: "text", content: "hi" }, attendees: [{ emailAddress: { address: "a@x.test" }, type: "required" }] });
  await throws(() => mscal.create({ ...a, end: a.start }), /end is not after start/);
  await throws(() => mscal.create({ ...a, attendees: ["nobody"] }), /e-mail addresses/);
  await f.close();
});
