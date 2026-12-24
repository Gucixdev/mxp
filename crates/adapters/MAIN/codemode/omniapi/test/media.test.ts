import { startFake } from "./fake.ts";
import { useFake } from "./direct.ts";
import { eq, ok, throws, KEY } from "./t.ts";
import * as media from "../media.ts";

const png = Uint8Array.from([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);
const b64 = (u: Uint8Array) => btoa(String.fromCharCode(...u));

Deno.test("image: a keyed OpenAI-style provider writes the file, the answer holds the path only", async () => {
  const dir = await Deno.makeTempDir({ prefix: "omni-img-" });
  const f = startFake({ together: () => ({ json: { data: [{ b64_json: b64(png) }] } }) });
  useFake(f, { TOGETHER_API_KEY: KEY("together") });
  const r = await media.image({ prompt: "a cat", dir });
  eq(r.provider, "together"); ok(r.path.startsWith(dir) && r.path.endsWith(".png"));
  eq(Array.from(await Deno.readFile(r.path)), Array.from(png));
  ok(!JSON.stringify(r).includes("FAKEKEY"));
  eq(JSON.parse(f.sent("together", "POST")[0].body).model, "black-forest-labs/FLUX.1-schnell");
  await f.close();
});

Deno.test("image: without a key falls back to the keyless pollinations", async () => {
  const dir = await Deno.makeTempDir({ prefix: "omni-img-" });
  const f = startFake({ pollinations_image: (h) => ({ bytes: png, headers: { "content-type": "image/jpeg" } }) });
  useFake(f, {});
  const r = await media.image({ prompt: "a cat", dir, width: 256, height: 128 });
  eq(r.provider, "pollinations_image");
  eq(f.sent("pollinations_image")[0].query.get("width"), "256");
  ok(f.sent("pollinations_image")[0].path.startsWith("/prompt/a%20cat"));
  await f.close();
});

Deno.test("image: every provider failing lists why", async () => {
  const dir = await Deno.makeTempDir({ prefix: "omni-img-" });
  const f = startFake({ together: () => ({ status: 500, text: "down" }), pollinations_image: () => ({ text: "not an image", headers: { "content-type": "text/html" } }) });
  useFake(f, { TOGETHER_API_KEY: KEY("together") });
  await throws(() => media.image({ prompt: "x", dir }), /together: 500.*pollinations_image: not an image/s);
  await f.close();
});

Deno.test("speak: groq wav, then elevenlabs mp3 when groq fails", async () => {
  const dir = await Deno.makeTempDir({ prefix: "omni-tts-" });
  const wav = new TextEncoder().encode("RIFF....WAVEdata");
  const f = startFake({ groq: () => ({ bytes: wav }) });
  useFake(f, { GROQ_API_KEY: KEY("groq") });
  const r = await media.speak({ text: "hello", dir });
  eq(r.provider, "groq"); ok(r.path.endsWith(".wav"));
  eq(JSON.parse(f.sent("groq", "POST")[0].body).voice, "troy");
  await f.close();
  const mp3 = Uint8Array.from([0x49, 0x44, 0x33, 4, 0]);
  const g = startFake({ groq: () => ({ status: 400, text: "terms not accepted" }), elevenlabs: (h) => ({ bytes: mp3 }) });
  useFake(g, { GROQ_API_KEY: KEY("groq"), ELEVENLABS_API_KEY: KEY("eleven") });
  const r2 = await media.speak({ text: "hello", dir });
  eq(r2.provider, "elevenlabs"); ok(r2.path.endsWith(".mp3"));
  ok(r2.tried.some((t) => t.startsWith("groq: 400")));
  eq(g.sent("elevenlabs")[0].headers.get("xi-api-key"), KEY("eleven"));
  await g.close();
});

Deno.test("transcribe: uploads the file as multipart and returns the text", async () => {
  const dir = await Deno.makeTempDir({ prefix: "omni-stt-" });
  await Deno.writeFile(`${dir}/a.mp3`, Uint8Array.from([1, 2, 3, 4]));
  const f = startFake({ groq: (h) => ({ json: { text: " spoken words " } }) });
  useFake(f, { GROQ_API_KEY: KEY("groq") });
  eq(await media.transcribe({ path: `${dir}/a.mp3`, language: "pl" }), "spoken words");
  const hit = f.sent("groq", "POST")[0];
  ok((hit.headers.get("content-type") ?? "").startsWith("multipart/form-data"));
  ok(hit.body.includes("whisper-large-v3-turbo") && hit.body.includes('name="language"'));
  await throws(() => media.transcribe({ path: `${dir}/missing.mp3` }), /no such file/);
  await f.close();
});
