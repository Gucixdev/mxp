import { startFake } from "../test/fake.ts";
import { useFake } from "../test/direct.ts";
import { eq, ok, throws } from "../test/t.ts";
import * as license from "./adapter.ts";

type Case = { q: string; link?: string; python: string };
const cases: Case[] = JSON.parse(await Deno.readTextFile(new URL("./compare.json", import.meta.url)));
const mediactx = new URL("../../../../mediactx/moved-out/license/mx", import.meta.url).pathname;
const same = async (q: string, link?: string) => {
  try { return await license.ask(q, { link }); } catch (e) { return "FAIL: " + (e as Error).message; }
};

Deno.test(`license: ask() gives the answer of the Python tool of mediactx on ${cases.length} cases (fixed answers)`, async () => {
  ok(cases.length >= 15);
  const wrong: string[] = [];
  for (const c of cases) { const got = await same(c.q, c.link); if (got !== c.python) wrong.push(`${c.q}\n  want ${JSON.stringify(c.python.slice(0, 200))}\n  got  ${JSON.stringify(got.slice(0, 200))}`); }
  eq(wrong, [], "answers that differ from the Python tool");
});

// The same cases against the Python tool itself, when python3 and the mediactx folder are there (it is only read).
const havePython = await new Deno.Command("python3", { args: ["--version"], stdout: "null", stderr: "null" }).output().then((r) => r.success, () => false)
  && await Deno.stat(`${mediactx}/license.py`).then(() => true, () => false);
Deno.test({ name: "license: ask() against the live Python tool", ignore: !havePython }, async () => {
  const py = `import sys, json\nsys.path.insert(0, sys.argv[1] + "/..")\nfrom mx import license as L\nfrom mx.common import Fail\nout = []\nfor c in json.loads(sys.argv[2]):\n    try: out.append(L.run(c))\n    except Fail as e: out.append("FAIL: " + str(e))\nprint(json.dumps(out))`;
  const r = await new Deno.Command("python3", { args: ["-I", "-c", py, mediactx, JSON.stringify(cases.map(({ q, link }) => ({ q, link })))], stdout: "piped", stderr: "piped" }).output();
  ok(r.success, new TextDecoder().decode(r.stderr));
  const live: string[] = JSON.parse(new TextDecoder().decode(r.stdout));
  for (const [i, c] of cases.entries()) eq(await same(c.q, c.link), live[i], c.q);
});

Deno.test("license: lookup by id (case-insensitive) gives family, flags and duties", () => {
  const m = license.lookup("mit")!;
  eq([m.id, m.family, m.osi, m.fsf, m.deprecated], ["MIT", "permissive", true, true, false]);
  ok(m.duties.includes("copyright line"));
  eq(license.lookup("GPL-3.0-only")!.family, "strong-copyleft");
  eq(license.lookup("AGPL-3.0-or-later")!.family, "network-copyleft");
  eq(license.lookup("No-Such-1.0"), null);
  eq([license.isPermissive("Apache-2.0"), license.isPermissive("GPL-2.0-only"), license.isCopyleft("GPL-2.0-only"), license.isCopyleft("MPL-2.0"), license.isCopyleft("MIT")], [true, false, true, true, false]);
});

Deno.test("license: expression check normalizes and names the problem", () => {
  eq(license.check("mit or apache-2.0"), { valid: true, normalized: "MIT OR Apache-2.0", ids: ["Apache-2.0", "MIT"], deprecated: [], errors: [] });
  const bad = license.check("MIT OR Foo-9.9");
  eq([bad.valid, bad.errors], [false, ["unknown license key(s): Foo-9.9"]]);
  eq(license.check("(MIT").errors, ["unbalanced parentheses"]);
});

Deno.test("license: compat says what may go into MIT, Apache-2.0 and GPL", () => {
  const into = (to: string, ...from: string[]) => license.compat(from, to).rows.map((r) => `${r.id}:${r.verdict}`);
  eq(into("MIT", "MIT", "Apache-2.0", "BSD-3-Clause", "GPL-3.0-only"), ["MIT:yes", "Apache-2.0:yes", "BSD-3-Clause:yes", "GPL-3.0-only:no"]);
  eq(into("GPL-2.0-only", "Apache-2.0", "MIT", "GPL-3.0-only"), ["Apache-2.0:no", "MIT:yes", "GPL-3.0-only:no"]);
  eq(into("GPL-3.0-or-later", "Apache-2.0", "MPL-2.0", "AGPL-3.0-only"), ["Apache-2.0:yes", "MPL-2.0:check", "AGPL-3.0-only:check"]);
  eq(license.compat(["GPL-3.0-only"], "MIT", "process").rows[0].verdict, "yes");
  eq(license.compat(["CC-BY-NC-4.0"], "MIT").rows[0].verdict, "no");
  throws2(() => license.compat(["MIT"], "MIT", "sideways" as never), /static.*process/);
  throws2(() => license.compat(["Nope-1"], "MIT"), /no SPDX id/);
});

Deno.test("license: fits() answers for MIT, Apache-2.0 and GPL at once; mayCombine() lists the outbound licences", () => {
  eq(license.fits("Apache-2.0"), { "MIT": "yes", "Apache-2.0": "yes", "GPL-2.0-only": "no", "GPL-3.0-or-later": "yes" });
  eq(license.fits("GPL-3.0-only"), { "MIT": "no", "Apache-2.0": "no", "GPL-2.0-only": "no", "GPL-3.0-or-later": "check" });
  const m = license.mayCombine(["MIT", "Apache-2.0"]);
  ok(m.yes.includes("MIT") && m.yes.includes("GPL-3.0-or-later") && m.no.includes("GPL-2.0-only"), JSON.stringify(m));
  const g = license.mayCombine(["MIT", "GPL-3.0-only"]);
  ok(g.no.includes("MIT") && g.yes.includes("GPL-3.0-only"), JSON.stringify(g));
});

Deno.test("license: search and choose", () => {
  const s = license.search(["apache"]);
  eq(s.map((r) => r.id), ["Apache-2.0", "Apache-1.0", "Apache-1.1"].filter((i) => s.some((r) => r.id === i)));
  ok(license.search([], ["public-domain"]).some((r) => r.id === "CC0-1.0"));
  eq(license.choose("need patent grant")[0].id, "Apache-2.0");
  eq(license.choose("saas")[0].id, "AGPL-3.0-or-later");
  eq(license.choose("something plain")[0].id, "MIT");
});

// licence texts are written here in short form: only the sentences that identify a licence
const MIT = "Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the \"Software\"), to deal in the Software without restriction. The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software. THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND.";
const MIT0 = "Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the \"Software\"), to deal in the Software without restriction. THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND.";
const BSD3 = "Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met: 1. Redistributions of source code must retain the above copyright notice. 2. Redistributions in binary form must reproduce the above copyright notice. 3. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.";
const BSD2 = BSD3.replace(/ 3\. Neither.*$/, "");
const ISC = "Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted, provided that the above copyright notice and this permission notice appear in all copies.";
const ZERO = "Permission to use, copy, modify, and/or distribute this software for any purpose with or without fee is hereby granted.";
Deno.test("license: detect() names the licence of a text, with 'or later' when the text says so", () => {
  const id = (t: string) => license.detect(t)?.id ?? null;
  eq(id(MIT), "MIT"); eq(id("  " + MIT.replaceAll(" ", "\n  ")), "MIT", "whitespace does not matter");
  eq(id(MIT0), "MIT-0"); eq(id(BSD3), "BSD-3-Clause"); eq(id(BSD2), "BSD-2-Clause"); eq(id(ISC), "ISC"); eq(id(ZERO), "0BSD");
  eq(id("Apache License\nVersion 2.0, January 2004\nhttp://www.apache.org/licenses/"), "Apache-2.0");
  eq(id("GNU GENERAL PUBLIC LICENSE Version 3, 29 June 2007"), "GPL-3.0-only");
  eq(id("GNU GENERAL PUBLIC LICENSE Version 3, 29 June 2007 ... either version 3 of the License, or (at your option) any later version."), "GPL-3.0-or-later");
  eq(id("GNU GENERAL PUBLIC LICENSE Version 2, June 1991"), "GPL-2.0-only");
  eq(id("GNU AFFERO GENERAL PUBLIC LICENSE Version 3"), "AGPL-3.0-only");
  eq(id("GNU LESSER GENERAL PUBLIC LICENSE Version 2.1, February 1999"), "LGPL-2.1-only");
  eq(id("Mozilla Public License Version 2.0"), "MPL-2.0");
  eq(id("This is free and unencumbered software released into the public domain."), "Unlicense");
  eq(id("CC0 1.0 Universal"), "CC0-1.0");
  eq(id("Boost Software License - Version 1.0 - August 17th, 2003"), "BSL-1.0");
  eq(id("The quick brown fox"), null);
  eq(license.detect(MIT)!.family, "permissive");
});

Deno.test("license: the text of a licence comes from the SPDX list through the host, holder and year filled in", async () => {
  const f = startFake({ license: (h) => h.path === "/text/MIT.txt" ? { text: "MIT License\n\nCopyright (c) <year> <copyright holders>\n\nPermission is hereby granted" } : { status: 404, text: "no" } });
  useFake(f, {});
  const t = await license.ask("MIT text", { holder: "Ada", year: "2026" });
  eq(t, "SPDX-License-Identifier: MIT\n---\nMIT License\n\nCopyright (c) 2026 Ada\n\nPermission is hereby granted");
  eq(f.sent("license").map((h) => h.method + " " + h.path), ["GET /text/MIT.txt"]);
  await throws2(() => license.ask("NoSuch-1.0 text"), /no SPDX id/);
  await f.close();
});

Deno.test("license: no network is used for a lookup, a check or a comparison", async () => {
  const f = startFake({}); useFake(f, {});
  await license.ask("MIT"); await license.ask("MIT OR Apache-2.0"); await license.ask("GPL-3.0-only -> MIT");
  eq(f.log.length, 0);
  await f.close();
});

function throws2(f: () => unknown, re: RegExp) {
  try { const r = f(); if (r instanceof Promise) return r.then(() => { throw new Error("did not throw"); }, (e) => { if (!re.test(e.message)) throw new Error(`${e.message} !~ ${re}`); }); }
  catch (e) { if (!re.test((e as Error).message)) throw new Error(`${(e as Error).message} !~ ${re}`); return; }
  throw new Error("did not throw");
}
