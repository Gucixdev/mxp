import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, ok, throws, KEY } from "../test/t.ts";
import { dryRunAll } from "../test/conform.ts";
import * as slack from "./adapter.ts";

const TOK = KEY("slack");
let hits429 = 0;
const fake = () => startFake({
  slack: (h) => {
    const j = h.method === "POST" && h.body ? JSON.parse(h.body) : {};
    switch (h.path) {
      case "/search.messages": return h.query.get("query") === "none" ? { json: { ok: true, messages: { total: 0, matches: [] } } }
        : { json: { ok: true, messages: { total: 5, matches: [{ channel: { id: "C0123ABCD", name: "dev" }, ts: "1512085950.000216", username: "ann", text: "deploy\tdone\nnow" }] } } };
      case "/conversations.list": return { json: { ok: true, channels: [{ id: "C0123ABCD", name: "dev", is_member: true, topic: { value: "builds" } }], response_metadata: { next_cursor: "x" } } };
      case "/conversations.history":
        if (h.query.get("channel") === "C0NOCHAN1") return { json: { ok: false, error: "channel_not_found" } };
        if (h.query.get("channel") === "C0LONG0001") return { json: { ok: true, messages: Array.from({ length: 400 }, (_, i) => ({ ts: `1512085950.${String(i).padStart(6, "0")}`, user: "U1", text: "line " + i + " " + "x".repeat(60) })), has_more: true } };
        if (h.query.get("channel") === "C0RATE0001") { hits429++; return { status: 429, headers: { "retry-after": "31" }, json: { ok: false, error: "ratelimited" } }; }
        if (h.query.get("channel") === "C0DOWN0001") return { status: 503, text: "<html>busy</html>" };
        return { json: { ok: true, messages: [{ ts: "1512085950.000216", user: "U1", text: "hello" }], has_more: false } };
      case "/users.list": return { json: { ok: true, members: [{ id: "U1", name: "ann", real_name: "Ann A", is_bot: false }, { id: "U2", name: "bot", deleted: true, is_bot: true }] } };
      case "/chat.postMessage":
        if (j.channel === "C0SCOPE001") return { json: { ok: false, error: "missing_scope", needed: "chat:write", provided: "channels:read" } };
        if (j.channel === "C0NOTIN001") return { json: { ok: false, error: "not_in_channel" } };
        return { json: { ok: true, channel: j.channel, ts: "1512085950.000300" } };
    }
    return { status: 404, text: "?" };
  },
});

Deno.test("slack: search, channels, history and users answer as short text lines with the token only on the host", async () => {
  const f = fake(); useFake(f, { SLACK_TOKEN: TOK });
  const s = await slack.search("deploy", { limit: 5 });
  eq(s.split("\n"), ["channel\tts\ttime\tuser\ttext", "C0123ABCD\t1512085950.000216\t2017-11-30T23:52Z\tann\tdeploy done now", "[more exist: raise limit or narrow the query]"]);
  eq(await slack.search("none"), "(nothing found)");
  ok((await slack.channels()).includes("C0123ABCD\tdev\tmember\tbuilds"));
  eq((await slack.history("C0123ABCD", { limit: 1, oldest: "1512085000.0" })).split("\n")[1], "1512085950.000216\t2017-11-30T23:52Z\tU1\thello");
  ok((await slack.users()).includes("U2\tbot\t\tbot,deleted"));
  ok(f.sent("slack", "GET").every((h) => h.headers.get("authorization") === "Bearer " + TOK));
  eq(f.sent("slack").find((h) => h.path === "/search.messages")!.query.get("count"), "5");
  eq(f.sent("slack").find((h) => h.path === "/conversations.history")!.query.get("oldest"), "1512085000.0");
  await f.close();
});

Deno.test("slack: ok false and HTTP errors become one short line that says what happened", async () => {
  const f = fake(); useFake(f, { SLACK_TOKEN: TOK });
  await throws(() => slack.history("C0NOCHAN1"), /^slack: Slack error channel_not_found: channel not found/);
  await throws(() => slack.history("C0DOWN0001"), /^slack: HTTP 503: the service failed; try again later$/);
  await throws(() => slack.post({ channel: "C0SCOPE001", text: "hi", confirm: true }), /missing_scope: the token needs scope chat:write/);
  await throws(() => slack.post({ channel: "C0NOTIN001", text: "hi", confirm: true }), /invite it first/);
  await throws(() => slack.history("general"), /channel is an id/);
  await throws(() => slack.channels({ types: "x" }), /types is/);
  await f.close();
});

Deno.test("slack: no token names the variable to set", async () => {
  const f = fake(); useFake(f, {});
  await throws(() => slack.users(), /^slack: no token\. Set SLACK_TOKEN/);
  eq(f.log.length, 0);
  await f.close();
});

Deno.test("slack: a long answer is cut at max bytes with a [cut: ...] footer; a bad max is refused", async () => {
  const f = fake(); useFake(f, { SLACK_TOKEN: TOK });
  const t = await slack.history("C0LONG0001", { limit: 200, max: 1000 });
  ok(new TextEncoder().encode(t).length < 1300, "about max bytes");
  const last = t.split("\n").pop()!;
  ok(/^\[cut: \d+ of \d+ bytes shown; pass \{max: \d+\} \(at most 100000\) or narrow the query\]$/.test(last) || t.split("\n").at(-2)!.startsWith("[cut:"), t.slice(-200));
  await throws(() => slack.history("C0LONG0001", { max: 10 }), /max is a whole number/);
  await throws(() => slack.users({ limit: 0 }), /limit is a whole number from 1 to 200/);
  await f.close();
});

Deno.test("slack: text that looks like a secret, a local path or an e-mail address is refused before anything is sent", async () => {
  const f = fake(); useFake(f, { SLACK_TOKEN: TOK });
  const secret = ["sk", "-", "abcdefghij0123456789ABCD"].join("");
  await throws(() => slack.post({ channel: "C0123ABCD", text: "key " + secret, confirm: true }), /a secret/);
  await throws(() => slack.post({ channel: "C0123ABCD", text: "see /home/user/notes.txt", confirm: true }), /a local path/);
  await throws(() => slack.post({ channel: "C0123ABCD", text: "mail a@b.test", confirm: true }), /an e-mail address/);
  await throws(() => slack.search("who is a@b.test"), /e-mail address/);
  eq(f.log.length, 0, "nothing reached the server");
  await f.close();
});

Deno.test("slack: post is a plan without confirm (it shows the call) and one POST with it; the host refuses it again", async () => {
  const f = fake(); useFake(f, { SLACK_TOKEN: TOK });
  const p: any = await slack.post({ channel: "#dev", text: "build is green", thread: "1512085950.000216" });
  eq([p.dry_run, p.plan.call, p.plan.channel, p.plan.thread, p.plan.chars], [true, "POST /chat.postMessage", "#dev", "1512085950.000216", 14]);
  await dryRunAll("slack", f, { post: () => slack.post({ channel: "C0123ABCD", text: "hi" }) });
  const r = await slack.post({ channel: "C0123ABCD", text: "hi", thread: "1512085950.000216", confirm: true });
  eq(r, { channel: "C0123ABCD", ts: "1512085950.000300" });
  const sent = f.sent("slack", "POST");
  eq(sent.length, 1);
  eq(JSON.parse(sent[0].body), { channel: "C0123ABCD", text: "hi", thread_ts: "1512085950.000216" });
  eq(sent[0].headers.get("content-type"), "application/json; charset=utf-8");
  await throws(() => slack.post({ channel: "bad channel", text: "x", confirm: true }), /channel is an id/);
  await f.close();
});

Deno.test("slack: HTTP 429 says how long to wait", async () => {
  const f = fake(); useFake(f, { SLACK_TOKEN: TOK });
  await throws(() => slack.history("C0RATE0001"), /^slack: rate limited \(HTTP 429\): wait 31 s, then try again$/);
  eq(hits429, 1, "one request, no retry loop");
  await f.close();
});
