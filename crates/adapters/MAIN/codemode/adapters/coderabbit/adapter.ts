// CodeRabbit admin and metrics API: GET only, under /v1/. The key stays on the host.
import { OmniError, brief, http } from "../core.ts";

/** GET `path` (default /v1/users). The answer is parsed JSON, or text when it is not JSON; at most 6000 characters of text. */
export async function get(a: { path?: string; query?: Record<string, string | number | boolean> } = {}): Promise<unknown> {
  const path = a.path ?? "/v1/users";
  if (!path.startsWith("/v1/") || path.includes("..") || path.includes("?") || path.includes("#")) throw new OmniError("coderabbit", 0, `path must start with /v1/ and have no .., ? or #: ${path.slice(0, 60)}`);
  const r = await http({ adapter: "coderabbit", path, query: a.query });
  if (!r.ok) throw new OmniError("coderabbit", r.status, `coderabbit: HTTP ${r.status}: ${brief(r.text, 200)}`);
  try { return JSON.parse(r.text); } catch { return r.text.slice(0, 6000); }
}
