// SPDX licences, offline: lookup by id, check of an expression, a pick for your own code, compatibility of inbound and
// outbound licences, detection of a licence from its text. A TypeScript port of the `license` tool of mediactx (Python):
// `ask()` returns the same strings, the other functions return the same facts as data. The rules are the usual reading
// of each licence: a quick check, not legal advice. Only `text()` (and `ask("<id> text")`) uses the network.
import { OmniError, brief, http } from "../core.ts";
import data from "./spdx.json" with { type: "json" };

export type Family = "public-domain" | "permissive" | "weak-copyleft" | "strong-copyleft" | "network-copyleft" | "noncommercial" | "other";
export const FAMILIES: Family[] = ["public-domain", "permissive", "weak-copyleft", "strong-copyleft", "network-copyleft", "noncommercial", "other"];
export type Verdict = "yes" | "no" | "check";
export type Licence = { id: string; name: string; osi: boolean; fsf: boolean; deprecated: boolean; family: Family; duties: string };

type Row = [string, string, boolean, boolean, boolean];
const LICS = data.licenses as Row[];
const EXCS = data.exceptions as string[];
const EX = '{"q":"MIT"} or {"q":"GPL-3.0-only -> MIT"} or {"q":"mit or apache-2.0"} or {"q":"permissive"}';

const KNOWN: Record<string, [Family, string]> = {
  "CC0-1.0": ["public-domain", "nothing"], "Unlicense": ["public-domain", "nothing"],
  "0BSD": ["public-domain", "nothing, no notice needed"], "MIT-0": ["public-domain", "nothing, no notice needed"],
  "MIT": ["permissive", "keep the copyright line and the license text"], "ISC": ["permissive", "keep the copyright line and the license text"],
  "BSD-2-Clause": ["permissive", "keep the notice in source and in binaries' docs"],
  "BSD-3-Clause": ["permissive", "keep the notice; do not use the authors' names to endorse"],
  "Zlib": ["permissive", "do not misrepresent the origin; mark changed sources"],
  "Apache-2.0": ["permissive", "keep NOTICE and the license, mark changed files; includes a patent grant that ends if you sue over patents"],
  "BSL-1.0": ["permissive", "keep the notice in source only"],
  "CC-BY-4.0": ["permissive", "credit the author; meant for content, not code"],
  "MPL-2.0": ["weak-copyleft", "changes to MPL files stay MPL and public; other files in the work can be under any license"],
  "LGPL-2.1-only": ["weak-copyleft", "changes to the library stay LGPL; users must be able to relink it"],
  "LGPL-2.1-or-later": ["weak-copyleft", "changes to the library stay LGPL; users must be able to relink it"],
  "LGPL-3.0-only": ["weak-copyleft", "like LGPL-2.1 plus GPLv3 terms on patents and installation"],
  "LGPL-3.0-or-later": ["weak-copyleft", "like LGPL-2.1 plus GPLv3 terms on patents and installation"],
  "EPL-2.0": ["weak-copyleft", "changes to EPL files stay EPL"],
  "GPL-2.0-only": ["strong-copyleft", "the whole combined work must be GPL-2.0 with source"],
  "GPL-2.0-or-later": ["strong-copyleft", "the whole combined work must be GPL (2 or later) with source"],
  "GPL-3.0-only": ["strong-copyleft", "the whole combined work must be GPL-3.0 with source"],
  "GPL-3.0-or-later": ["strong-copyleft", "the whole combined work must be GPL (3 or later) with source"],
  "AGPL-3.0-only": ["network-copyleft", "like GPL-3.0, and also for users who only reach it over a network"],
  "AGPL-3.0-or-later": ["network-copyleft", "like GPL-3.0, and also for users who only reach it over a network"],
  "SSPL-1.0": ["network-copyleft", "not OSI approved; offering it as a service obliges you to publish your whole service stack"],
  "CC-BY-NC-4.0": ["noncommercial", "no commercial use; not a software license"],
};
const has = (o: object, k: string) => Object.prototype.hasOwnProperty.call(o, k);

const fam = (i: string): Family => {
  if (has(KNOWN, i)) return KNOWN[i][0];
  for (const [p, f] of [["AGPL", "network-copyleft"], ["GPL", "strong-copyleft"], ["LGPL", "weak-copyleft"], ["CC-BY-NC", "noncommercial"], ["MPL", "weak-copyleft"], ["BSD", "permissive"]] as [string, Family][]) if (i.startsWith(p)) return f;
  return "other";
};
const permissive = (f: Family) => f === "public-domain" || f === "permissive";
const copyleft = (f: Family) => f === "weak-copyleft" || f === "strong-copyleft" || f === "network-copyleft";
const words = (s: string) => s.split(/\s+/).filter(Boolean);
const cmp = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

const find = (i: string): Row | undefined => LICS.find((x) => x[0] === i) ?? LICS.find((x) => x[0].toLowerCase() === i.toLowerCase());
const pyrepr = (s: string) => (s.includes("'") && !s.includes('"') ? `"${s.replaceAll("\\", "\\\\")}"` : `'${s.replaceAll("\\", "\\\\").replaceAll("'", "\\'")}'`);
const mustFind = (i: string): Row => {
  const r = find(i);
  if (!r) throw new Error(`no SPDX id ${pyrepr(i)}. Search by words instead: {"q":"${i.split("-")[0].toLowerCase()}"}`);
  return r;
};
const licence = (r: Row): Licence => ({ id: r[0], name: r[1], osi: r[2], fsf: r[3], deprecated: r[4], family: fam(r[0]), duties: has(KNOWN, r[0]) ? KNOWN[r[0]][1] : "read the text" });
const line = (r: Row) => {
  const flags = ([["OSI", r[2]], ["FSF-libre", r[3]], ["deprecated", r[4]]] as [string, boolean][]).filter((x) => x[1]).map((x) => x[0]).join(", ");
  return `${r[0]} | ${r[1]} | ${fam(r[0])}` + (flags ? ` | ${flags}` : "");
};

// ---- data API --------------------------------------------------------------------------------

/** One licence by SPDX id (any case), or null. */
export function lookup(id: string): Licence | null { const r = find(id); return r ? licence(r) : null; }
export const isPermissive = (id: string) => permissive(fam(find(id)?.[0] ?? id));
export const isCopyleft = (id: string) => copyleft(fam(find(id)?.[0] ?? id));

/** Licences whose id or name contains every word; `families` narrows; known ones first, then by id. Deprecated ones are left out. */
export function search(w: string[], families?: Family[]): Licence[] {
  const ws = w.map((x) => x.toLowerCase());
  const out = LICS.filter((l) => !l[4] && (!families?.length || families.includes(fam(l[0]))) && ws.every((x) => `${l[0]} ${l[1]}`.toLowerCase().includes(x)));
  out.sort((a, b) => Number(!has(KNOWN, a[0])) - Number(!has(KNOWN, b[0])) || cmp(a[0], b[0]));
  return out.map(licence);
}

export type Check = { valid: boolean; normalized: string; ids: string[]; deprecated: string[]; errors: string[] };
/** An SPDX expression (`MIT OR Apache-2.0`, `GPL-2.0-only WITH Classpath-exception-2.0`, `Foo+`): valid or not, normalized ids, the problem. */
export function check(expr: string): Check {
  const toks = words(expr.replaceAll("(", " ( ").replaceAll(")", " ) "));
  const errors: string[] = [], unknown: string[] = [], ids = new Set<string>(), norm: string[] = [];
  let depth = 0, wantOperand = true, wantExc = false;
  for (const t of toks) {
    const up = t.toUpperCase();
    if (wantExc) {
      wantExc = false;
      const e = EXCS.find((x) => x.toLowerCase() === t.toLowerCase());
      if (e) norm.push(e); else { unknown.push(t); norm.push(t); }
    } else if (t === "(" && wantOperand) { depth++; norm.push("("); }
    else if (t === ")" && !wantOperand && depth > 0) { depth--; norm.push(")"); }
    else if ((up === "AND" || up === "OR") && !wantOperand) { wantOperand = true; norm.push(up); }
    else if (up === "WITH" && !wantOperand) { wantExc = true; norm.push(up); }
    else if (wantOperand && t !== "(" && t !== ")") {
      wantOperand = false;
      const plus = t.endsWith("+"), base = plus ? t.slice(0, -1) : t, l = find(base);
      if (base.startsWith("LicenseRef-") || base.startsWith("DocumentRef-")) norm.push(t);
      else if (l) { ids.add(l[0]); norm.push(l[0] + (plus ? "+" : "")); }
      else { unknown.push(t); norm.push(t); }
    } else errors.push(`unexpected ${pyrepr(t)}`);
  }
  if (!toks.length) errors.push("empty expression");
  if (depth) errors.push("unbalanced parentheses");
  if ((wantOperand && toks.length) || wantExc) errors.push("expression ends where an id or exception is expected");
  if (unknown.length) errors.push("unknown license key(s): " + unknown.join(", "));
  const sorted = [...ids].sort(cmp);
  return {
    valid: !errors.length, normalized: norm.join(" ").replaceAll("( ", "(").replaceAll(" )", ")"), ids: sorted,
    deprecated: sorted.filter((i) => LICS.some((l) => l[0] === i && l[4])), errors,
  };
}
const checkText = (c: Check) => c.valid
  ? `valid: ${c.normalized}\nfamilies: ${c.ids.map((i) => `${i}=${fam(i)}`).join(", ")}` + (c.deprecated.length ? `\ndeprecated: ${c.deprecated.join(", ")}` : "")
  : `invalid: ${c.errors.join("; ")}\nfix: join ids with AND, OR or WITH; look an id up with {"q":"<word>"}`;

export type Pick = { id: string; why: string };
/** A licence for your own code from a few words of need ("patent grant", "saas", "library", "single header"). */
export function choose(need: string): Pick[] {
  const s = need.toLowerCase(), any = (...w: string[]) => w.some((x) => s.includes(x));
  let pick: [string, string][], share: string;
  if (any("public domain", "no conditions", "no notice")) {
    pick = [["Unlicense", "public-domain dedication, no notice duty"], ["0BSD", "no conditions at all; closer to a license than a dedication, so lawyers like it more"], ["CC0-1.0", "the dedication with a fallback license; meant for data more than code"]]; share = "no";
  } else if (any("network", "saas", "agpl", "hosted")) { pick = [["AGPL-3.0-or-later", "copyleft that also covers network use"]]; share = "network"; }
  else if (any("library", "lgpl", "relink")) { pick = [["LGPL-3.0-or-later", "library changes come back, apps may be closed; users must be able to relink"], ["MPL-2.0", "file-level, no relinking duty, patent clause"]]; share = "library"; }
  else if (any("per file", "per-file", "file level", "file-level", "mpl")) { pick = [["MPL-2.0", "changes to your files stay open, the rest of a work can be closed; patent clause"]]; share = "file"; }
  else if (any("copyleft", "everything open", "share all", "gpl", "stay open")) { pick = [["GPL-3.0-or-later", "everything built on it stays open; patent clause included"], ["GPL-2.0-or-later", "same, but compatible with GPLv2-only code; no patent clause"]]; share = "all"; }
  else if (any("patent")) { pick = [["Apache-2.0", "explicit patent grant; adds NOTICE and changed-file duties; not compatible with GPL-2.0-only"]]; share = "no"; }
  else if (any("single file", "single-file", "header", "stb", "paste")) { pick = [["MIT", "short, widely accepted, one notice"], ["Unlicense", "stb-style 'MIT or public domain': offer both"]]; share = "no"; }
  else { pick = [["MIT", "short, compatible with nearly everything, the usual default"], ["Apache-2.0", "the same plus a patent grant, at the cost of NOTICE duties"], ["BSD-3-Clause", "like MIT plus a no-endorsement clause"]]; share = "no"; }
  if (any("no closed", "open only", "not closed", "no proprietary") && share === "no") pick = [["GPL-3.0-or-later", "closed programs may not use it"]];
  const osiOnly = !any("not osi", "non-osi");
  return pick.filter((p) => !osiOnly || p[0] === "Unlicense" || !!find(p[0])?.[2]).map(([id, why]) => ({ id, why }));
}

export type CompatRow = { id: string; family: Family; verdict: Verdict; why: string };
export type Compat = { to: string; family: Family; link: string; rows: CompatRow[] };
/** Can code under each licence of `from` go into a project under `to`? `link` is "static" (copied or linked in) or "process" (a separate program). */
export function compat(from: string[], to: string, link: string = "static"): Compat {
  const o = mustFind(to)[0], fo = fam(o);
  if (link !== "static" && link !== "process") throw new Error("link is `static` (copied or linked in, default) or `process` (called as a separate program)");
  const rows: CompatRow[] = [];
  for (const raw of from) {
    const i = mustFind(raw)[0], fi = fam(i);
    let v: Verdict, why: string;
    if (link === "process" && (copyleft(fi) || fi === "noncommercial")) [v, why] = ["yes", "a separate process is not a derived work; keep its license for the program itself"];
    else if (i === o) [v, why] = ["yes", "same license"];
    else if (permissive(fi)) {
      if (i === "Apache-2.0" && o === "GPL-2.0-only") [v, why] = ["no", "Apache-2.0 patent terms clash with GPL-2.0-only; GPL-3.0 or GPL-2.0-or-later can take it"];
      else [v, why] = ["yes", "permissive: keep its notice" + (i === "Apache-2.0" ? "; the combined work is effectively governed by Apache terms too" : "")];
    } else if (fi === "noncommercial") [v, why] = ["no", "no-commercial terms are not open-source terms; inspiration only"];
    else if (fi === "other") [v, why] = ["check", "not in the rules table; read the text"];
    else if (permissive(fo)) [v, why] = ["no", `${fi} would force the whole result to ${i}; take the idea, write your own code`];
    else if (/^(GPL|AGPL|LGPL)/.test(i) && /^(GPL|AGPL)/.test(o)) {
      if (i === "GPL-2.0-only" || o === "GPL-2.0-only") [v, why] = ["no", "GPL-2.0-only and GPL-3.0 cannot be mixed"];
      else [v, why] = ["check", "possible when the outbound version is at least the inbound one; AGPL adds network duties"];
    } else if (fi === "weak-copyleft" && copyleft(fo)) [v, why] = ["check", "weak copyleft keeps its own files under its license; the rest follows the outbound license"];
    else [v, why] = ["check", `${fi} into ${fo}: depends on how the code is combined`];
    rows.push({ id: i, family: fi, verdict: v, why });
  }
  return { to: o, family: fo, link, rows };
}
const compatText = (c: Compat) => `into ${c.to} (${c.family}), ${c.link}:\n` + c.rows.map((r) => `${r.id} (${r.family}): ${r.verdict} - ${r.why}`).join("\n") + "\nnot legal advice";

/** Where one licence can go: its verdict for MIT, Apache-2.0, GPL-2.0-only and GPL-3.0-or-later. */
export function fits(id: string): Record<string, Verdict> {
  return Object.fromEntries(["MIT", "Apache-2.0", "GPL-2.0-only", "GPL-3.0-or-later"].map((to) => [to, compat([id], to).rows[0].verdict]));
}
const OUTBOUND = ["MIT", "Apache-2.0", "MPL-2.0", "LGPL-3.0-or-later", "GPL-2.0-only", "GPL-2.0-or-later", "GPL-3.0-only", "GPL-3.0-or-later", "AGPL-3.0-or-later"];
/** Under which licences may a project combine code under all of `ids`? Each outbound licence gets the worst verdict over the inputs. */
export function mayCombine(ids: string[]): { yes: string[]; check: string[]; no: string[] } {
  const out = { yes: [] as string[], check: [] as string[], no: [] as string[] };
  for (const to of OUTBOUND) {
    const vs = compat(ids, to).rows.map((r) => r.verdict);
    out[vs.includes("no") ? "no" : vs.includes("check") ? "check" : "yes"].push(to);
  }
  return out;
}

// ---- detect ----------------------------------------------------------------------------------

const norm = (t: string) => t.toLowerCase().replace(/[\s*#>]+/g, " ").trim();
const later = (t: string) => /any later version|or later|or \(at your option\) any later/.test(t);
/** The licence a text is, by the sentences that identify it; null when none matches. `or later` is read from the text. */
export function detect(text: string): { id: string; family: Family } | null {
  const t = norm(text);
  const id = ((): string | null => {
    const ver = (re: RegExp) => t.match(re)?.[1];
    if (t.includes("gnu affero general public license")) return ver(/version (3)/) ? `AGPL-3.0-${later(t) ? "or-later" : "only"}` : null;
    if (t.includes("gnu lesser general public license") || t.includes("gnu library general public license")) {
      const v = ver(/version (2\.1|3|2)\b/); if (!v) return null;
      return `LGPL-${v === "3" ? "3.0" : v === "2" ? "2.0" : v}-${later(t) ? "or-later" : "only"}`;
    }
    if (t.includes("gnu general public license")) {
      const v = ver(/version (3|2|1)\b/); if (!v) return null;
      return `GPL-${v}.0-${later(t) ? "or-later" : "only"}`;
    }
    if (t.includes("apache license") && /version 2\.0/.test(t)) return "Apache-2.0";
    if (t.includes("mozilla public license")) { const v = ver(/version (2\.0|1\.1|1\.0)/); return v ? `MPL-${v}` : null; }
    if (t.includes("eclipse public license") && /version 2\.0|v2\.0/.test(t)) return "EPL-2.0";
    if (t.includes("free and unencumbered software released into the public domain")) return "Unlicense";
    if (/cc0 1\.0 universal|creative commons zero/.test(t)) return "CC0-1.0";
    if (t.includes("boost software license") && /version 1\.0/.test(t)) return "BSL-1.0";
    if (t.includes("permission is hereby granted, free of charge")) return t.includes("above copyright notice and this permission notice") ? "MIT" : "MIT-0";
    if (t.includes("redistribution and use in source and binary forms")) return t.includes("neither the name of") ? "BSD-3-Clause" : "BSD-2-Clause";
    if (/permission to use, copy, modify,? (and\/or|and) distribute this software for any purpose with or without fee/.test(t)) return t.includes("provided that the above copyright notice") ? "ISC" : "0BSD";
    if (t.includes("altered source versions must be plainly marked")) return "Zlib";
    return null;
  })();
  return id && find(id) ? { id, family: fam(id) } : null;
}

// ---- text (the only network use) -------------------------------------------------------------

/** The full licence text from the SPDX list, `<year>` and the holder placeholders filled in. */
export async function text(id: string, o: { holder?: string; year?: string | number } = {}): Promise<string> {
  const l = mustFind(id);
  const path = `/text/${encodeURIComponent(l[0])}.txt`;
  const r = await http({ adapter: "license", path });
  if (!r.ok) throw new OmniError("license", r.status, `could not fetch ${path} from the SPDX list: HTTP ${r.status} ${brief(r.text, 100)}. Only the id leaves the machine; check the network`);
  let t = r.text;
  if (o.holder) for (const ph of ["<copyright holders>", "<owner>", "<name of author>", "<copyright holder>"]) t = t.replaceAll(ph, o.holder);
  if (o.year) t = t.replaceAll("<year>", String(o.year));
  return `SPDX-License-Identifier: ${l[0]}\n---\n${t}`;
}

// ---- ask: one string in, one string out, as the Python tool ----------------------------------

const lookupText = (r: Row) => `${line(r)}\nduties: ${licence(r).duties}`;
const STOP = new Set(["and", "or", "with", "&", "+"]);
/** The `license` tool of mediactx: `q` is an id, an expression, `A, B -> C`, `<id> text`, a family, words, or a need. */
export async function ask(q0: string, o: { link?: string; holder?: string; year?: string | number } = {}): Promise<string> {
  if (q0 === undefined || q0 === null || !String(q0).trim()) throw new Error(`pass \`q\`, e.g. ${EX}`);
  const q = String(q0).trim(), low = q.toLowerCase();
  let link = String(o.link || "static").toLowerCase();
  const m0 = q.match(/^([\s\S]*?)\s*(?:->|=>|→|\binto\b)\s*([\s\S]*)$/i);
  if (m0 && m0[1] && m0[2].trim()) {
    const left = m0[1].split(/[,;\s]+/).filter((x) => x && !STOP.has(x.toLowerCase()));
    const rw = words(m0[2]), right = rw[0].replace(/^[,;]+|[,;]+$/g, "");
    if (rw.length > 1 && (rw[1].toLowerCase() === "process" || rw[1].toLowerCase() === "static")) link = rw[1].toLowerCase();
    return compatText(compat(left, right, link));
  }
  const m = low.match(/^(\S+)\s+text$/);
  if (m || low.startsWith("text ")) return await text(mustFind(m ? words(q)[0] : q.split(/\s+/).slice(1).join(" ").trim().replace(/^\s+/, ""))[0], o);
  const one = find(q);
  if (one) return lookupText(one);
  if (q.endsWith("+") && find(q.slice(0, -1))) return checkText(check(q));
  const toks = words(q.replaceAll("(", " ( ").replaceAll(")", " ) "));
  const ids = toks.filter((t) => !STOP.has(t.toLowerCase()) && t !== "(" && t !== ")");
  if (toks.some((t) => ["AND", "OR", "WITH"].includes(t.toUpperCase())) || q.includes("(")) return checkText(check(q));
  const strip = (t: string) => t.replace(/[,;]+$/, "");
  if (ids.length > 1 && ids.every((t) => find(strip(t)))) return ids.map((t) => lookupText(find(strip(t))!)).join("\n");
  const searchText = (w: string[], f?: Family[]) => {
    const r = search(w, f);
    if (!r.length) throw new Error(`nothing matches ${pyrepr(w.join(" "))}. Try one word, e.g. {"q":"apache"}, or a family: ${FAMILIES.slice(0, 6).join(", ")}`);
    const rows = r.slice(0, 15).map((l) => line(find(l.id)!));
    return `${r.length} match(es), first ${Math.min(15, r.length)} (id | name | family | flags):\n` + rows.join("\n");
  };
  if ((FAMILIES as string[]).includes(low)) return searchText([], [low as Family]);
  if (low === "copyleft") return searchText([], ["weak-copyleft", "strong-copyleft", "network-copyleft"]);
  if (toks.length > 1 && /\b(need|want|choose|recommend|pick|which|patent|public domain|saas|network|library|single.file|header|closed)\b/.test(low)) {
    return choose(q).map((p, n) => `${n + 1}. ${p.id} - ${p.why}`).join("\n") + "\nnot legal advice; contributors must agree before a later change of license";
  }
  return searchText(words(low));
}
