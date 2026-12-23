import { expect, it } from "vitest";

import { sttSelection } from "./features";

const notes = {
  current_stt_provider: "soniqo",
  current_stt_model: "soniqo-parakeet-batch",
};

it("transcribes dictation and Annotate with the notes' model until each has its own", () => {
  const values = {
    ...notes,
    dictation_stt_provider: "deepgram",
    dictation_stt_model: "nova-3",
    annotate_stt_provider: "deepgram",
    annotate_stt_model: "",
  };
  expect(sttSelection("dictation", values)).toEqual({
    provider: "deepgram",
    model: "nova-3",
    own: true,
  });
  expect(sttSelection("annotate", values)).toEqual({
    provider: "soniqo",
    model: "soniqo-parakeet-batch",
    own: false,
  });
});
