import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, throws, KEY } from "../test/t.ts";
import { dryRunAll } from "../test/conform.ts";
import * as outlook from "./adapter.ts";

const TOK2 = ["fa", "ke", "-ms-", "2"].join("");

const fake = () => startFake({
  outlook: (h) => {
    if (h.path === "/token") return { json: { access_token: TOK2, expires_in: 3600 } };
    if (h.path === "/messages" && h.method === "GET") return { json: { value: [{ id: "o1", subject: "Sub", from: { emailAddress: { name: "N", address: "n@x.test" } }, receivedDateTime: "2026-01-01T10:00:00Z" }] } };
    if (h.path === "/messages/o1") return { json: { subject: "Sub", from: { emailAddress: { name: "N", address: "n@x.test" } }, toRecipients: [{ emailAddress: { name: "Me", address: "me@x.test" } }], receivedDateTime: "2026-01-01T10:00:00Z", body: { content: "hello" } } };
    if (h.path === "/sendMail") return { status: 202, text: "" };
    if (h.path === "/messages" && h.method === "POST") return { json: { id: "od1" } };
    return { status: 404, text: "?" };
  },
});
const keys = { MS_CLIENT_ID: "cid", MS_REFRESH_TOKEN: KEY("msrefresh") };

Deno.test("outlook: search, read, dry-run send, confirmed send", async () => {
  const f = fake(); useFake(f, keys);
  eq((await outlook.search({ query: "x" }))[0], { id: "o1", date: "2026-01-01T10:00:00Z", from: "N <n@x.test>", subject: "Sub" });
  eq((await outlook.read({ id: "o1" })).body, "hello");
  await dryRunAll("outlook", f, {
    draft: () => outlook.draft({ to: "a@b.test", subject: "s", body: "b" }),
    send: () => outlook.send({ to: "a@b.test, c@d.test", subject: "s", body: "b" }),
  });
  await outlook.send({ to: "a@b.test, c@d.test", subject: "s", body: "b", confirm: true });
  const sent = JSON.parse(f.sent("outlook", "POST").find((h) => h.path === "/sendMail")!.body);
  eq(sent.message.toRecipients.map((x: any) => x.emailAddress.address), ["a@b.test", "c@d.test"]);
  await f.close();
});

Deno.test("outlook: header injection is refused, no key names the adapter", async () => {
  const f = fake(); useFake(f, {});
  await throws(() => outlook.send({ to: "a@b.test", subject: "s\nBcc: e@z.test", body: "b", confirm: true }), /newline/);
  await throws(() => outlook.search({}), /outlook/);
  await f.close();
});
