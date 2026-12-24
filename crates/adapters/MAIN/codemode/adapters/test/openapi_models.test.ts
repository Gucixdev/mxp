// `openapi` keeps only AI models and providers: no service tool (gmail, outlook, obsidian, notion, coderabbit,
// hosting, jev) in its tool list, its README, or any redirect table of the repo. The 18 tools that stay are named here.
import { eq, ok } from "./t.ts";

const here = new URL("../", import.meta.url); // .../codemode/adapters/
const crates = new URL("../../../", here); // crates/adapters/
const root = new URL("../../", crates); // repo root
const text = (u: URL) => Deno.readTextFileSync(u);
const exists = (u: URL) => { try { Deno.statSync(u); return true; } catch { return false; } };

// Models (ask research council best budget list_models stats status), media (image video speak transcribe),
// the generic REST bridge (api services) and the DCC starters (blender gimp krita godot).
const KEEP = ["ask", "research", "council", "best", "budget", "list_models", "image", "video", "blender", "gimp", "krita", "godot", "stats", "status", "services", "api", "speak", "transcribe"];
const SERVICE_TOOLS = [
  "obsidian_search", "obsidian_read", "obsidian_write", "notion_search", "notion_read", "notion_create", "coderabbit",
  "gmail_search", "gmail_read", "gmail_draft", "gmail_send", "outlook_search", "outlook_read", "outlook_draft", "outlook_send",
  "hosting_servers", "hosting_plans", "hosting_create", "hosting_delete", "jev",
];
const SERVICE_WORDS = /\b(gmail|outlook|obsidian|notion|coderabbit|hosting|jev|slack)\b/i;
const underscore = new RegExp(`\\b(${SERVICE_TOOLS.filter((n) => n.includes("_")).join("|")})\\b`);
const prefixed = /\bopenapi\.(coderabbit|jev)\b/;

const tools = () => JSON.parse(text(new URL("omniapi/tools.json", crates))).tools as { name: string; description: string; inputSchema: unknown }[];

Deno.test("openapi tools.json: exactly the 18 model, media, REST and DCC tools, no service tool", () => {
  const names = tools().map((t) => t.name);
  eq([...names].sort(), [...KEEP].sort(), "tool names");
  eq(names.filter((n) => SERVICE_TOOLS.includes(n)), [], "service tools in the list");
  for (const t of tools()) ok(t.description.length > 10 && t.inputSchema, `${t.name}: description and schema`);
});

Deno.test("openapi README: no word about services, and the counts in it are true", () => {
  const md = text(new URL("omniapi/README.md", crates));
  const bad = md.split("\n").map((l, i) => [i + 1, l] as const).filter(([, l]) => SERVICE_WORDS.test(l));
  eq(bad, [], "lines that name a service");
  ok(!/\b38 tools\b/.test(md), "README still says 38 tools");
  ok(new RegExp(`\\b${tools().length} tools\\b`).test(md), `README does not state ${tools().length} tools`);
});

Deno.test("no service tool name in a redirect, alias or migration table, in the root README or in docs (ROADMAP aside)", () => {
  const files = [new URL("README.md", root), new URL("hooks/prefer-mxp", root), new URL("crates/mxp-core/hooks/prefer-mxp", root),
    new URL("codemode/omniapi/README.md", crates.pathname.endsWith("/") ? new URL("MAIN/", crates) : crates)];
  for (const e of Deno.readDirSync(new URL("docs/", root))) if (e.isFile && e.name.endsWith(".md") && e.name !== "ROADMAP.md") files.push(new URL(`docs/${e.name}`, root));
  const hits: string[] = [];
  for (const f of files) {
    if (!exists(f)) continue;
    text(f).split("\n").forEach((l, i) => { if (underscore.test(l) || prefixed.test(l)) hits.push(`${f.pathname.split("/").slice(-2).join("/")}:${i + 1}`); });
  }
  eq(hits, [], "service tool names");
});

Deno.test("the manifest of openapi is one file: tools.models.json is gone and nothing points at it", () => {
  ok(!exists(new URL("omniapi/tools.models.json", crates)), "tools.models.json still exists");
  const hits: string[] = [];
  const walk = (dir: URL) => {
    for (const e of Deno.readDirSync(dir)) {
      if (["target", "target-dev", ".git", "node_modules", "graphify-out"].includes(e.name) || e.isSymlink) continue;
      const u = new URL(e.name + (e.isDirectory ? "/" : ""), dir);
      if (e.isDirectory) walk(u);
      else if (/\.(md|ts|rs|toml|json|py|sh)$/.test(e.name) && e.name !== "ROADMAP.md" && e.name !== "openapi_models.test.ts" && text(u).includes("tools.models.json")) hits.push(u.pathname.replace(root.pathname, ""));
    }
  };
  walk(new URL("crates/", root)); walk(new URL("docs/", root));
  eq(hits, [], "files that name tools.models.json");
});
