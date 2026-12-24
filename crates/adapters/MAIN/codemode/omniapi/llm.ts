// LLM providers with failover. Order: providers with a key, then keyless ones, then local servers; paid-only ones only with `paid: true`.
import { type ProviderInfo, OmniError, brief, http, json, provider, providers } from "./core.ts";

export type Answer = { text: string; provider: string; model: string; tokens: number; parts: number; truncated: boolean; tried: string[] };
export type AskArgs = {
  prompt: string; system?: string;
  /** "auto", "provider" or "provider/model". With a provider named there is no failover. */
  model?: string;
  /** general | code | reasoning: shifts the model choice. */
  task?: string;
  max_tokens?: number; temperature?: number; paid?: boolean;
  /** Extra calls to finish an answer cut at the token limit (default 3). */
  continue_max?: number;
};

const NOT_CHAT = /embed|whisper|tts|speech|transcri|rerank|moderation|guard|image|flux|stable-diffusion|sdxl|dall-e|video|ocr/i;

/** The ids worth asking, best first: not an embedding/speech/image model, `prefer` substrings in order, a task bonus. Ties keep the listed order. */
export function rank(ids: string[], prefer: string[], task = "general"): string[] {
  const score = (id: string) => {
    const low = id.toLowerCase();
    let s = 0;
    const h = prefer.findIndex((p) => low.includes(p));
    if (h >= 0) s += 2 * (prefer.length - h);
    if (task === "code" && /coder|code/.test(low)) s += 20;
    if (task === "reasoning" && /reason|thinking|-r1|o1|o3|gpt-oss/.test(low)) s += 20;
    return s;
  };
  return ids.map((id, n) => ({ id, n, s: score(id) })).filter((x) => !NOT_CHAT.test(x.id)).sort((a, b) => b.s - a.s || a.n - b.n).map((x) => x.id);
}

/** The providers to try, in order: with a key, keyless, local, paid-only (only when `paid`). Ties keep the table order. */
export async function plan(a: { paid?: boolean; model?: string }): Promise<ProviderInfo[]> {
  const tier = (p: ProviderInfo) => (p.paid ? 3 : p.local ? 2 : p.keyless ? 1 : 0);
  return (await providers("llm")).filter((p) => p.keyed && (a.paid || !p.paid)).map((p, n) => ({ p, n })).sort((x, y) => tier(x.p) - tier(y.p) || x.n - y.n).map((x) => x.p);
}

async function listModels(p: ProviderInfo): Promise<string[]> {
  if (p.models.length) return p.models;
  const j = await json<{ data?: { id: string; pricing?: Record<string, string | number> }[] }>({ provider: p.name, path: "/models", timeout_s: 20 });
  let rows = j.data ?? [];
  if (p.free_only) rows = rows.filter((m) => m.id.endsWith(":free") || (m.pricing && Object.values(m.pricing).length > 0 && Object.values(m.pricing).every((v) => Number(v) === 0)));
  return rows.map((m) => m.id);
}

export async function models(name: string): Promise<string[]> { return listModels(await provider(name)); }

type Msg = { role: string; content: string };
async function chat(p: ProviderInfo, model: string, messages: Msg[], a: AskArgs) {
  const body: Record<string, unknown> = { model, messages };
  if (a.max_tokens) body.max_tokens = a.max_tokens;
  if (a.temperature !== undefined) body.temperature = a.temperature;
  const r = await http({ provider: p.name, method: "POST", path: "/chat/completions", json: body, timeout_s: 90 });
  if (!r.ok) throw new OmniError(p.name, r.status, `${r.status} ${brief(r.text, 120)}`);
  let j: any;
  try { j = JSON.parse(r.text); } catch { throw new OmniError(p.name, r.status, `not JSON: ${brief(r.text, 80)}`); }
  const c = j.choices?.[0];
  if (!c) throw new OmniError(p.name, r.status, `no choices: ${brief(r.text, 80)}`);
  return { text: String(c.message?.content ?? ""), cut: c.finish_reason === "length", tokens: Number(j.usage?.total_tokens ?? 0) };
}

export async function ask(a: AskArgs): Promise<Answer> {
  const spec = a.model && a.model !== "auto" ? a.model : "";
  const msgs: Msg[] = [...(a.system ? [{ role: "system", content: a.system }] : []), { role: "user", content: a.prompt }];
  const tried: string[] = [];
  let order: ProviderInfo[];
  let fixed: string | undefined;
  if (spec) {
    const [head, ...rest] = spec.split("/");
    const p = await provider(head);
    if (!p.keyed) throw new OmniError(head, 0, `${head}: no key`);
    order = [p]; fixed = rest.join("/") || undefined;
  } else {
    order = await plan({ paid: a.paid });
    if (!order.length) throw new OmniError("", 0, "no provider with a key; set one (see providers())");
  }
  for (const p of order) {
    try {
      let ids: string[];
      if (fixed) ids = [fixed];
      else ids = rank(await listModels(p), p.prefer, a.task).slice(0, 3);
      if (!ids.length) throw new OmniError(p.name, 0, "no usable model");
      let lastErr: unknown;
      for (const model of ids) {
        try {
          let r = await chat(p, model, msgs, a);
          let text = r.text, tokens = r.tokens, parts = 1, cut = r.cut;
          const max = a.continue_max ?? 3;
          while (cut && parts <= max) {
            const follow = text
              ? [...msgs, { role: "assistant", content: text }, { role: "user", content: "Continue exactly where you stopped. No repetition, no preamble." }]
              : msgs;
            r = await chat(p, model, follow, text ? a : { ...a, max_tokens: (a.max_tokens ?? 1024) * 2 });
            text += r.text; tokens += r.tokens; parts++; cut = r.cut;
          }
          return { text, provider: p.name, model, tokens, parts, truncated: cut, tried };
        } catch (e) {
          lastErr = e;
          const st = (e as OmniError).status;
          if (fixed || !(st === 400 || st === 404 || st === 422)) break; // only a model the key may not use is worth the next model
        }
      }
      throw lastErr;
    } catch (e) {
      const err = e as OmniError;
      const why = `${p.name}: ${err.message.startsWith(p.name + ": ") ? err.message.slice(p.name.length + 2) : err.message}`;
      tried.push(why);
      if (spec) throw new OmniError(p.name, err.status, why);
    }
  }
  throw new OmniError("", 0, "all providers failed: " + tried.join("; "));
}

export type CouncilRow = { model: string; ok: boolean; text?: string; error?: string };
/** The same prompt to several `provider` or `provider/model` specs at once. */
export async function council(a: { prompt: string; models: string[]; max_tokens?: number; system?: string }): Promise<CouncilRow[]> {
  return await Promise.all(a.models.map(async (m): Promise<CouncilRow> => {
    try { return { model: m, ok: true, text: (await ask({ prompt: a.prompt, system: a.system, max_tokens: a.max_tokens, model: m })).text }; }
    catch (e) { return { model: m, ok: false, error: (e as Error).message }; }
  }));
}

/** The table with `keyed` set: what could answer right now. */
export const list = () => providers("llm");
