import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, ok, throws, KEY } from "../test/t.ts";
import { dryRunAll } from "../test/conform.ts";
import * as gcal from "./adapter.ts";

// built at run time so that secret scanners see no token-shaped literal
const TOK = ["fa", "ke", "-gcal-", "1"].join("");
const keys = { GOOGLE_CLIENT_ID: "cid", GOOGLE_CLIENT_SECRET: KEY("gsecret"), GOOGLE_REFRESH_TOKEN: KEY("grefresh") };
const ev = (i: number) => ({ id: "e" + i, summary: "Meeting " + i, start: { dateTime: "2026-12-24T09:00:00+01:00" }, end: { dateTime: "2026-12-24T10:00:00+01:00" }, location: "Room " + i + " " + "x".repeat(80) });

const fake = (tokenStatus = 200) => startFake({
  gcal: (h) => {
    if (h.path === "/token") return tokenStatus === 200 ? { json: { access_token: TOK, expires_in: 3600 } } : { status: tokenStatus, json: { error: "invalid_grant" } };
    if (h.path === "/users/me/calendarList") return { json: { items: [{ id: "primary", accessRole: "owner", summary: "Me" }, { id: "team@group.test", accessRole: "reader", summary: "Team", summaryOverride: "Team (mine)" }] } };
    if (h.path === "/calendars/primary/events" && h.method === "GET") {
      if (h.query.get("q") === "rate") return { status: 429, headers: { "retry-after": "17" }, json: { error: { message: "slow down" } } };
      if (h.query.get("q") === "quota") return { status: 403, json: { error: { message: "Rate Limit Exceeded", errors: [{ reason: "userRateLimitExceeded" }] } } };
      if (h.query.get("q") === "scope") return { status: 403, json: { error: { message: "Request had insufficient authentication scopes." } } };
      if (h.query.get("q") === "long") return { json: { items: Array.from({ length: 100 }, (_, i) => ev(i)), nextPageToken: "n" } };
      return { json: { items: [ev(1), { id: "e2", summary: "Day off", start: { date: "2026-12-25" }, end: { date: "2026-12-26" } }] } };
    }
    if (h.path === "/calendars/primary/events/e1") return { json: { ...ev(1), attendees: [{ email: "a@x.test", responseStatus: "accepted" }], htmlLink: "https://calendar.google.com/e1", description: "agenda" } };
    if (h.path === "/calendars/primary/events/gone") return { status: 404, json: { error: { code: 404, message: "Not Found" } } };
    if (h.path === "/calendars/primary/events" && h.method === "POST") return { json: { id: "new1", htmlLink: "https://calendar.google.com/new1" } };
    return { status: 404, text: "?" };
  },
});

Deno.test("gcal: calendars, events, get read with the refreshed token and answer as short lines", async () => {
  const f = fake(); useFake(f, keys);
  eq((await gcal.calendars()).split("\n"), ["id\trole\tname", "primary\towner\tMe", "team@group.test\treader\tTeam (mine)"]);
  const e = (await gcal.events({ from: "2026-12-24T00:00:00+01:00", to: "2026-12-26T00:00:00Z", q: "meet", limit: 5 })).split("\n");
  eq(e[0], "id\tstart\tend\ttitle\twhere");
  ok(e[1].startsWith("e1\t2026-12-24T09:00:00+01:00\t2026-12-24T10:00:00+01:00\tMeeting 1\tRoom 1"));
  eq(e[2], "e2\t2026-12-25\t2026-12-26\tDay off\t");
  const q = f.sent("gcal").find((h) => h.path === "/calendars/primary/events")!.query;
  eq([q.get("timeMin"), q.get("timeMax"), q.get("q"), q.get("maxResults"), q.get("singleEvents"), q.get("orderBy")], ["2026-12-24T00:00:00+01:00", "2026-12-26T00:00:00Z", "meet", "5", "true", "startTime"]);
  const g = await gcal.get("e1");
  ok(g.includes("attendees: a@x.test (accepted)") && g.includes("link: https://calendar.google.com/e1") && g.endsWith("\n\nagenda"), g);
  ok(f.sent("gcal", "GET").filter((h) => h.path !== "/token").every((h) => h.headers.get("authorization") === "Bearer " + TOK));
  eq(f.sent("gcal", "POST").length, 1, "only the token request is a POST");
  await f.close();
});

Deno.test("gcal: errors are short and say what happened (404, 403 scope, rate limit, bad token refresh)", async () => {
  const f = fake(); useFake(f, keys);
  await throws(() => gcal.get("gone"), /^gcal: HTTP 404: not found: Not Found$/);
  await throws(() => gcal.events({ q: "scope" }), /^gcal: HTTP 403: access denied \(the token needs https:\/\/www.googleapis.com\/auth\/calendar\): Request had insufficient/);
  await throws(() => gcal.events({ q: "quota" }), /^gcal: rate limited \(HTTP 403\): wait, then try again$/);
  await throws(() => gcal.events({ from: "tomorrow" }), /from is RFC 3339 with an offset/);
  await throws(() => gcal.get("a\nb"), /id is one line/);
  await f.close();
  const f2 = fake(400); useFake(f2, keys);
  await throws(() => gcal.calendars(), /^gcal: the token endpoint refused the refresh \(HTTP 400\)\. Set GOOGLE_ACCESS_TOKEN/);
  await f2.close();
});

Deno.test("gcal: no token names the variables to set", async () => {
  const f = fake(); useFake(f, {});
  await throws(() => gcal.calendars(), /^gcal: no token\. Set GOOGLE_ACCESS_TOKEN, or GOOGLE_CLIENT_ID/);
  await f.close();
});

Deno.test("gcal: a long answer is cut with a [cut: ...] footer and says when more exist", async () => {
  const f = fake(); useFake(f, { GOOGLE_ACCESS_TOKEN: TOK });
  const t = (await gcal.events({ q: "long", limit: 100, max: 1500 })).split("\n");
  ok(t.at(-2)!.startsWith("[cut: ") && t.at(-2)!.endsWith("or narrow the query]"), t.at(-2));
  eq(t.at(-1), "[more exist: raise limit or narrow the query]");
  ok(t.join("\n").length < 1700);
  await f.close();
});

Deno.test("gcal: text that looks like a secret, a local path or an e-mail address is refused", async () => {
  const f = fake(); useFake(f, { GOOGLE_ACCESS_TOKEN: TOK });
  const secret = ["gh", "p_", "a1B2c3D4e5F6g7H8i9J0k1L2m3N4"].join("");
  const base = { start: "2026-12-24T09:00:00+01:00", end: "2026-12-24T10:00:00+01:00", confirm: true };
  await throws(() => gcal.create({ ...base, summary: "x " + secret }), /a secret/);
  await throws(() => gcal.create({ ...base, summary: "x", description: "file /home/user/a.txt" }), /a local path/);
  await throws(() => gcal.create({ ...base, summary: "x", location: "mail me a@b.test" }), /an e-mail address/);
  await throws(() => gcal.events({ q: "a@b.test" }), /e-mail address/);
  eq(f.log.length, 0, "nothing reached the server");
  await f.close();
});

Deno.test("gcal: create is a plan without confirm (it shows the call); with confirm one POST, attendees not told by default", async () => {
  const f = fake(); useFake(f, { GOOGLE_ACCESS_TOKEN: TOK });
  const a = { summary: "Review", start: "2026-12-24T09:00:00+01:00", end: "2026-12-24T10:00:00+01:00", attendees: ["a@x.test"] };
  const p: any = await gcal.create(a);
  eq([p.dry_run, p.plan.call, p.plan.attendees, p.plan.notify], [true, "POST /calendars/primary/events?sendUpdates=none", 1, false]);
  eq(((await gcal.create({ ...a, notify: true })) as any).plan.call, "POST /calendars/primary/events?sendUpdates=all");
  await dryRunAll("gcal", f, { create: () => gcal.create(a) });
  const r = await gcal.create({ ...a, confirm: true });
  eq(r, { id: "new1", link: "https://calendar.google.com/new1" });
  const s = f.sent("gcal", "POST");
  eq(s.length, 1);
  eq(s[0].query.get("sendUpdates"), "none");
  eq(JSON.parse(s[0].body), { summary: "Review", start: { dateTime: a.start }, end: { dateTime: a.end }, attendees: [{ email: "a@x.test" }] });
  await throws(() => gcal.create({ ...a, end: a.start }), /end is not after start/);
  await throws(() => gcal.create({ ...a, end: "2026-12-25" }), /both dates or both date-times/);
  await throws(() => gcal.create({ ...a, attendees: ["nobody"] }), /e-mail addresses/);
  await f.close();
});

Deno.test("gcal: HTTP 429 says how long to wait", async () => {
  const f = fake(); useFake(f, { GOOGLE_ACCESS_TOKEN: TOK });
  await throws(() => gcal.events({ q: "rate" }), /^gcal: rate limited \(HTTP 429\): wait 17 s, then try again$/);
  await f.close();
});
