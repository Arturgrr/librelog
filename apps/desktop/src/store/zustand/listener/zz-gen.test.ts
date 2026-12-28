import { writeFileSync } from "node:fs";
import { createStore } from "zustand";
import { test } from "vitest";
import { createBatchSlice } from "./batch";

let seed = 12345;
const rnd = () => {
  seed = (seed * 1664525 + 1013904223) >>> 0;
  return seed / 4294967296;
};
const pick = <T>(xs: T[]): T => xs[Math.floor(rnd() * xs.length)]!;
const num = (max: number) => {
  const d = pick([1, 10, 100, 1000, 2000, 10000]);
  return Math.floor(rnd() * max * d) / d;
};
const TOKENS = ["Olá", "mundo.", "hi", "a", "b,", "42", "ção", "日本", "😀", "a b", "", " ", "\ufeffx", "x\u0085", "re-do"];
const SEP = [" ", "", "  ", "\n", "\u00a0", "\t"];
const sources = ["provider_word", "provider_segment_interpolated", "synthetic_text", "bogus", null, 3];

function transcriptOf(texts: string[]) {
  let s = pick(["", " ", ""]);
  for (const t of texts) if (rnd() > 0.1) s += t.trim() + pick(SEP);
  return s;
}
function response() {
  const channels = Array.from({ length: 1 + Math.floor(rnd() * 3) }, (_, ch) => {
    const n = Math.floor(rnd() * 6);
    const words = Array.from({ length: n }, () => {
      const start = num(20);
      return {
        word: pick(TOKENS), start, end: start + num(1), confidence: pick([0, 1, 0.5, 0.333, 0.987]),
        channel: pick([ch, 0, 2]), speaker: pick([null, 0, 1, 3]), punctuated_word: pick([null, ...TOKENS]),
      };
    });
    const texts = words.length ? words.map((w) => w.punctuated_word ?? w.word) : Array.from({ length: Math.floor(rnd() * 5) }, () => pick(TOKENS));
    return { alternatives: rnd() < 0.07 ? [] : [{ transcript: transcriptOf(texts), confidence: 1, words }] };
  });
  const metadata: any = rnd() < 0.1 ? pick([null, [], 3]) : {};
  if (metadata && typeof metadata === "object" && !Array.isArray(metadata)) {
    if (rnd() < 0.5) metadata.duration = pick([0, -1, num(30), "x"]);
    if (rnd() < 0.3) metadata.timing = pick([{ source: pick(sources) }, null, [], 1]);
    if (rnd() < 0.3) metadata.timing_source = pick(sources);
    if (rnd() < 0.5) metadata.timing_sources_by_channel = pick([[pick(sources), pick(sources)], "x"]);
    if (rnd() < 0.2) metadata.shared_mic = pick([true, false, "true"]);
    if (rnd() < 0.2) metadata.diarization = pick([{ shared_mic: true }, null, {}]);
    if (rnd() < 0.5)
      metadata.synthetic_chunks = Array.from({ length: Math.floor(rnd() * 6) }, () => {
        const s = num(10);
        return pick([{ channel: pick([0, 1]), start_seconds: s, end_seconds: s + num(3) - 0.2 }, { channel: 0, start_seconds: s, end_seconds: s + 2 }, null, { channel: "0" }]);
      });
  }
  return { metadata, results: { channels } };
}
function segment() {
  const n = Math.floor(rnd() * 6);
  const words = Array.from({ length: n }, () => {
    const start = num(20) - 1;
    return { word: pick(TOKENS), start, end: start + num(1), confidence: pick([0, 1, 0.5, 0.333, 0.987, 0.125, 1.5]), speaker: pick([null, 0, 1, -1]), punctuated_word: pick([null, ...TOKENS]), language: pick([null, null, "pt", ""]) };
  });
  const texts = words.length ? words.map((w) => w.punctuated_word ?? w.word) : Array.from({ length: Math.floor(rnd() * 5) }, () => pick(TOKENS));
  return {
    type: "Results", start: num(20), duration: pick([0, num(3), num(3)]), is_final: true, speech_final: true, from_finalize: rnd() < 0.3,
    channel: { alternatives: rnd() < 0.05 ? [] : [{ transcript: transcriptOf(texts), words, confidence: 1, languages: pick([[], ["en"], [""]]) }] },
    metadata: { request_id: "", model_info: { name: "", version: "", arch: "" }, model_uuid: "", extra: null },
    channel_index: rnd() < 0.05 ? [] : [pick([0, 1, 2]), 1],
  };
}
const merge = (words: any[], hints: any[]) =>
  words.map((w, i) => {
    const h = hints.filter((x) => x.wordIndex === i);
    if (h.length > 1) throw new Error("two hints");
    return { text: w.text, start_ms: w.start_ms + 0, end_ms: w.end_ms + 0, channel: w.channel, ...(h[0] ? { speaker_index: h[0].data.speaker_index } : {}), metadata: w.metadata };
  });
test("gen", () => {
  for (const [file, count, start] of [["/tmp/bw-big.jsonl", 20000, 999], ["/tmp/bw-small.jsonl", 60, 7]] as const) {
    seed = start;
    const lines: string[] = [];
    for (let i = 0; i < count; i++) {
      const store = createStore<any>((set, get) => createBatchSlice(set as any, get as any));
      let got: any[] = [];
      store.getState().setBatchPersist("s", (w: any, h: any) => { got = merge(w, h); });
      if (i % 2) {
        const r = response();
        store.getState().handleBatchResponse("s", r as any);
        lines.push(JSON.stringify({ response: r, words: got }));
      } else {
        const r = segment();
        store.getState().handleBatchResponseStreamed("s", { type: "segment", percentage: 0, response: r } as any);
        lines.push(JSON.stringify({ segment: r, words: got }));
      }
    }
    writeFileSync(file, lines.join("\n") + "\n");
  }
});
