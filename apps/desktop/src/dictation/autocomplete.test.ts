import { expect, it, vi } from "vitest";

vi.mock("@anlg/plugin-dictation", () => ({ commands: {} }));

import { autocompleteChoice } from "./autocomplete";

const conn = (providerId: string) =>
  ({
    providerId,
    modelId: "m",
    baseUrl: "http://127.0.0.1:1234/v1",
    apiKey: "",
  }) as NonNullable<Parameters<typeof autocompleteChoice>[0]>;

it("never picks a model that isn't on this computer or can't continue text", () => {
  expect(autocompleteChoice(conn("openai"), false, [], "")).toBeNull();
  expect(autocompleteChoice(conn("ollama"), false, [], "")).toBeNull();
  expect(
    autocompleteChoice(conn("apple_foundation"), true, ["qwen3-4b"], ""),
  ).toEqual({ type: "builtin", model: "qwen3-4b" });
  expect(autocompleteChoice(null, false, ["a", "b"], "b")).toEqual({
    type: "builtin",
    model: "b",
  });
});

it("uses the selected model while it is on this computer", () => {
  expect(autocompleteChoice(conn("builtin"), true, ["other"], "other")).toEqual(
    { type: "builtin", model: "m" },
  );
  expect(autocompleteChoice(conn("ollama"), true, [], "")).toMatchObject({
    type: "server",
    model: { model: "m", ollama: true },
  });
});
