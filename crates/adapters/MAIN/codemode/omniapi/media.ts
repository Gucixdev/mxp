// Image, speech and transcription. Providers are tried in order, any failure falls through. Files are written under `dir`
// (default ./omniapi-out in the run's folder) and the answer is the path, never the bytes.
import { OmniError, b64decode, b64encode, brief, http, providers } from "./core.ts";

export type Made = { provider: string; path: string; tried: string[] };
const why = (p: string, s: number, t: string) => `${p}: ${s} ${brief(t, 70)}`;

async function out(dir: string | undefined, prefix: string, ext: string, bytes: Uint8Array): Promise<string> {
  const d = dir ?? "./omniapi-out";
  await Deno.mkdir(d, { recursive: true });
  const path = `${d}/${prefix}-${Date.now()}.${ext}`;
  await Deno.writeFile(path, bytes);
  return path;
}

export async function image(a: { prompt: string; width?: number; height?: number; dir?: string }): Promise<Made> {
  const w = a.width ?? 1024, h = a.height ?? 1024, tried: string[] = [];
  for (const p of (await providers("llm")).filter((x) => x.keyed && x.image)) {
    try {
      const r = await http({ provider: p.name, method: "POST", path: "/images/generations", json: { model: p.image, prompt: a.prompt, n: 1, size: `${w}x${h}` }, timeout_s: 120 });
      if (!r.ok) { tried.push(why(p.name, r.status, r.text)); continue; }
      const item = JSON.parse(r.text).data?.[0];
      if (!item?.b64_json) { tried.push(`${p.name}: answer is a url, not bytes`); continue; }
      return { provider: p.name, path: await out(a.dir, "img", "png", b64decode(item.b64_json)), tried };
    } catch (e) { tried.push(`${p.name}: ${brief((e as Error).message, 70)}`); }
  }
  try {
    const r = await http({ provider: "pollinations_image", path: `/prompt/${encodeURIComponent(a.prompt)}`, query: { width: w, height: h, nologo: "true" }, binary: true, timeout_s: 120 });
    if (!r.ok) tried.push(why("pollinations_image", r.status, r.text));
    else if (!(r.headers["content-type"] ?? "").startsWith("image/") || !r.b64) tried.push("pollinations_image: not an image");
    else return { provider: "pollinations_image", path: await out(a.dir, "img", "jpg", b64decode(r.b64)), tried };
  } catch (e) { tried.push(`pollinations_image: ${brief((e as Error).message, 70)}`); }
  throw new OmniError("", 0, "no image provider worked: " + tried.join("; "));
}

const head = (u: Uint8Array, s: string) => s.split("").every((c, i) => u[i] === c.charCodeAt(0));

export async function speak(a: { text: string; voice?: string; dir?: string }): Promise<Made> {
  const text = a.text.trim(), tried: string[] = [];
  if (!text) throw new OmniError("", 0, "nothing to say");
  for (const p of (await providers("llm")).filter((x) => x.keyed && x.tts)) {
    try {
      const r = await http({ provider: p.name, method: "POST", path: "/audio/speech", json: { model: p.tts!.model, input: text, voice: a.voice || p.tts!.voice, response_format: "wav" }, binary: true, timeout_s: 120 });
      if (!r.ok) { tried.push(why(p.name, r.status, r.text)); continue; }
      const u = b64decode(r.b64 ?? "");
      if (!head(u, "RIFF")) { tried.push(`${p.name}: not a wav`); continue; }
      return { provider: p.name, path: await out(a.dir, "speech", "wav", u), tried };
    } catch (e) { tried.push(`${p.name}: ${brief((e as Error).message, 70)}`); }
  }
  if ((await providers("media")).find((x) => x.name === "elevenlabs")?.keyed) {
    try {
      const r = await http({ provider: "elevenlabs", method: "POST", path: `/text-to-speech/${encodeURIComponent(a.voice || "JBFqnCBsd6RMkjVDRZzb")}`, query: { output_format: "mp3_44100_128" }, json: { text, model_id: "eleven_flash_v2_5" }, binary: true, timeout_s: 120 });
      if (!r.ok) tried.push(why("elevenlabs", r.status, r.text));
      else {
        const u = b64decode(r.b64 ?? "");
        if (!(head(u, "ID3") || u[0] === 0xff)) tried.push("elevenlabs: not an mp3");
        else return { provider: "elevenlabs", path: await out(a.dir, "speech", "mp3", u), tried };
      }
    } catch (e) { tried.push(`elevenlabs: ${brief((e as Error).message, 70)}`); }
  }
  throw new OmniError("", 0, "no text-to-speech provider worked: " + (tried.join("; ") || "no key for groq, openai or elevenlabs"));
}

const MAX_UPLOAD = 25 * 1024 * 1024;

export async function transcribe(a: { path: string; language?: string }): Promise<string> {
  let u: Uint8Array;
  try { u = await Deno.readFile(a.path); } catch { throw new OmniError("", 0, `no such file: ${a.path}`); }
  if (u.length > MAX_UPLOAD) throw new OmniError("", 0, `${a.path} is over 25 MB; cut it first`);
  const name = a.path.split("/").pop() ?? "audio", file = b64encode(u), tried: string[] = [];
  for (const p of (await providers("llm")).filter((x) => x.keyed && x.stt)) {
    try {
      const form = [{ name: "model", value: p.stt }, { name: "response_format", value: "json" }, ...(a.language ? [{ name: "language", value: a.language }] : []), { name: "file", b64: file, filename: name }];
      const r = await http({ provider: p.name, method: "POST", path: "/audio/transcriptions", form: form as any, timeout_s: 180 });
      if (!r.ok) { tried.push(why(p.name, r.status, r.text)); continue; }
      return String(JSON.parse(r.text).text ?? "").trim();
    } catch (e) { tried.push(`${p.name}: ${brief((e as Error).message, 70)}`); }
  }
  if ((await providers("media")).find((x) => x.name === "elevenlabs")?.keyed) {
    try {
      const form = [{ name: "model_id", value: "scribe_v1" }, ...(a.language ? [{ name: "language_code", value: a.language }] : []), { name: "file", b64: file, filename: name }];
      const r = await http({ provider: "elevenlabs", method: "POST", path: "/speech-to-text", form: form as any, timeout_s: 180 });
      if (r.ok) return String(JSON.parse(r.text).text ?? "").trim();
      tried.push(why("elevenlabs", r.status, r.text));
    } catch (e) { tried.push(`elevenlabs: ${brief((e as Error).message, 70)}`); }
  }
  throw new OmniError("", 0, "no speech-to-text provider worked: " + (tried.join("; ") || "no key for groq, openai or elevenlabs"));
}
