// Every adapter of this build, one namespace each: `adapters.gmail.search(...)`. The host writes only the folders a script
// mentions (src/adapters.rs filters these lines), so a run that names one adapter loads one adapter.
export * as brave from "./brave/adapter.ts";
export * as coderabbit from "./coderabbit/adapter.ts";
export * as context7 from "./context7/adapter.ts";
export * as ddg from "./ddg/adapter.ts";
export * as deepwiki from "./deepwiki/adapter.ts";
export * as digitalocean from "./digitalocean/adapter.ts";
export * as gmail from "./gmail/adapter.ts";
export * as hetzner from "./hetzner/adapter.ts";
export * as hosting from "./hosting/adapter.ts";
export * as jev from "./jev/adapter.ts";
export * as license from "./license/adapter.ts";
export * as linode from "./linode/adapter.ts";
export * as models from "./models/adapter.ts";
export * as notion from "./notion/adapter.ts";
export * as obsidian from "./obsidian/adapter.ts";
export * as outlook from "./outlook/adapter.ts";
export * as searxng from "./searxng/adapter.ts";
export * as vultr from "./vultr/adapter.ts";
export * as websearch from "./websearch/adapter.ts";
export { list } from "./list.ts";
