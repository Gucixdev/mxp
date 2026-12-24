// Builds the data of the license adapter from the SPDX lists that the Python tool of mediactx keeps (spdx.tsv,
// exceptions.tsv), and compare.json: the answers of the Python tool for the cases in cases.json. Read only on mediactx.
//   deno run --allow-read --allow-write --allow-run=python3 build-data.ts ../../../../mediactx/moved-out/license/mx
const mx = Deno.args[0] ?? "../../../../mediactx/moved-out/license/mx";
const here = new URL(".", import.meta.url).pathname;
const tsv = (f: string) => Deno.readTextFileSync(`${mx}/${f}`).split("\n");
const lics = tsv("spdx.tsv").map((l) => l.split("\t")).filter((c) => c.length >= 5).map((c) => [c[0], c[1], c[2] === "1", c[3] === "1", c[4] === "1"]);
const exceptions = tsv("exceptions.tsv").filter((l) => l);
await Deno.writeTextFile(`${here}spdx.json`, JSON.stringify({ v: 1, source: "mediactx spdx.tsv and exceptions.tsv (SPDX license list)", licenses: lics, exceptions }) + "\n");
console.log(`spdx.json: ${lics.length} licences, ${exceptions.length} exceptions`);

const cases: { q: string; link?: string }[] = JSON.parse(Deno.readTextFileSync(`${here}cases.json`));
const py = `
import sys, json
sys.path.insert(0, sys.argv[1] + "/..")
from mx import license as L
from mx.common import Fail
out = []
for c in json.loads(sys.argv[2]):
    try:
        out.append(L.run(c))
    except Fail as e:
        out.append("FAIL: " + str(e))
print(json.dumps(out))
`;
const r = await new Deno.Command("python3", { args: ["-I", "-c", py, mx, JSON.stringify(cases)], stdout: "piped", stderr: "piped" }).output();
if (!r.success) throw new Error(new TextDecoder().decode(r.stderr));
const answers: string[] = JSON.parse(new TextDecoder().decode(r.stdout));
await Deno.writeTextFile(`${here}compare.json`, JSON.stringify(cases.map((c, i) => ({ ...c, python: answers[i] })), null, 1) + "\n");
console.log(`compare.json: ${cases.length} cases`);
