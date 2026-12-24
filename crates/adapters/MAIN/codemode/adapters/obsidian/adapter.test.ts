import { eq, ok, throws } from "../test/t.ts";
import { dryRunAll } from "../test/conform.ts";
import * as obsidian from "./adapter.ts";

async function vault() {
  const d = await Deno.makeTempDir({ prefix: "adapters-vault-" });
  await Deno.mkdir(`${d}/sub`);
  await Deno.mkdir(`${d}/.obsidian`);
  await Deno.writeTextFile(`${d}/a.md`, "# A\nthe quick brown fox\n");
  await Deno.writeTextFile(`${d}/sub/b.md`, "other text\n");
  await Deno.writeTextFile(`${d}/.obsidian/x.md`, "fox in settings\n");
  return d;
}

Deno.test("obsidian: search finds notes and skips .obsidian, read returns the text", async () => {
  const v = await vault();
  const hits = await obsidian.search({ vault: v, query: "FOX" });
  eq(hits.map((h) => h.path), ["a.md"]);
  ok(hits[0].snippet.includes("quick brown fox"));
  eq(await obsidian.read({ vault: v, path: "sub/b" }), "other text\n");
});

Deno.test("obsidian: write without confirm changes nothing, with confirm it writes and appends", async () => {
  const v = await vault();
  await dryRunAll("obsidian", { log: [] }, { write: () => obsidian.write({ vault: v, path: "new/c", text: "hello" }) });
  await throws(() => Deno.stat(`${v}/new/c.md`), /No such file|not found/i);
  await obsidian.write({ vault: v, path: "new/c", text: "hello", confirm: true });
  eq(await Deno.readTextFile(`${v}/new/c.md`), "hello\n");
  await obsidian.write({ vault: v, path: "new/c", text: "more", append: true, confirm: true });
  eq(await Deno.readTextFile(`${v}/new/c.md`), "hello\n\nmore\n");
});

Deno.test("obsidian: no path leaves the vault (.., absolute, symlink)", async () => {
  const v = await vault();
  const outside = await Deno.makeTempDir({ prefix: "adapters-outside-" });
  await Deno.writeTextFile(`${outside}/secret.md`, "secret");
  await Deno.symlink(outside, `${v}/link`);
  await throws(() => obsidian.read({ vault: v, path: "../x" }), /leaves the vault/);
  await throws(() => obsidian.read({ vault: v, path: "/etc/passwd" }), /leaves the vault/);
  await throws(() => obsidian.read({ vault: v, path: "link/secret" }), /leaves the vault/);
  await throws(() => obsidian.write({ vault: v, path: "link/evil", text: "x", confirm: true }), /leaves the vault/);
  await throws(() => Deno.stat(`${outside}/evil.md`), /No such file|not found/i);
});
