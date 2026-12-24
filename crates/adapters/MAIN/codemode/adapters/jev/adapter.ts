// Jev (TypeSafe System One): typed questions about a text, answered with probabilities. One POST that only reads; the
// host lets it through without `confirm` because manifest `read_post` names it.
import { OmniError, brief, http } from "../core.ts";

export type Question = { type: string; instructions: string; [k: string]: unknown };

export async function ask(a: { state: string; questions: Record<string, Question>; model?: string }): Promise<Record<string, unknown>> {
  if (!a.state || !a.state.trim()) throw new OmniError("jev", 0, "state is empty: give the text the questions are about");
  if (!a.questions || !Object.keys(a.questions).length) throw new OmniError("jev", 0, "questions is empty: give at least one question");
  const r = await http({ adapter: "jev", method: "POST", path: "/v1/systemone", json: { state: a.state, model: a.model ?? "jev-latest", questions: a.questions } });
  if (!r.ok) throw new OmniError("jev", r.status, `jev: HTTP ${r.status}: ${brief(r.text, 200)}`);
  return (JSON.parse(r.text || "{}").answers ?? {}) as Record<string, unknown>;
}
