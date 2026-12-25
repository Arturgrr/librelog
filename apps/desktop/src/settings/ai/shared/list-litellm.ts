import { Effect, pipe, Schema } from "effect";

import {
  DEFAULT_RESULT,
  extractMetadataMap,
  fetchJson,
  listModelsFailure,
  type ListModelsResult,
  partition,
  REQUEST_TIMEOUT,
  sortModelsByRecency,
} from "./list-common";
import { processGenericModels } from "./list-openai";

// https://docs.litellm.ai/docs/proxy/model_cost_map_fields
const ModelInfoSchema = Schema.Struct({
  data: Schema.Array(
    Schema.Struct({
      model_name: Schema.String,
      model_info: Schema.optional(
        Schema.NullOr(
          Schema.Struct({
            mode: Schema.optional(Schema.NullOr(Schema.String)),
            supports_vision: Schema.optional(Schema.NullOr(Schema.Boolean)),
          }),
        ),
      ),
    }),
  ),
});

const ModelsSchema = Schema.Struct({
  data: Schema.Array(Schema.Struct({ id: Schema.String })),
});

const TEXT_MODES = new Set(["chat", "completion", "responses"]);
const TRANSCRIPTION_NAME =
  /whisper|transcri|(?:^|[^a-z])(?:asr|stt)(?:[^a-z]|$)|nova-[23]|scribe/i;

type LiteLlmModel = {
  id: string;
  mode: string | null;
  readsImages: boolean | null;
};

// `/model/info` says what each model is for; a key without access to it still
// lists names, which then have to tell.
function fetchLiteLlmModels(baseUrl: string, apiKey: string) {
  const base = baseUrl.replace(/\/+$/, "");
  const headers: Record<string, string> = apiKey
    ? { Authorization: `Bearer ${apiKey}` }
    : {};
  return pipe(
    fetchJson(`${base}/model/info`, headers),
    Effect.andThen((json) => Schema.decodeUnknown(ModelInfoSchema)(json)),
    Effect.map(({ data }): LiteLlmModel[] => {
      // Several deployments can share one public name.
      const models = new Map<string, LiteLlmModel>();
      for (const { model_name, model_info } of data) {
        const known = models.get(model_name);
        models.set(model_name, {
          id: model_name,
          mode: known?.mode ?? model_info?.mode ?? null,
          readsImages:
            known?.readsImages ?? model_info?.supports_vision ?? null,
        });
      }
      return [...models.values()];
    }),
    Effect.catchAll(() =>
      pipe(
        fetchJson(`${base}/models`, headers),
        Effect.andThen((json) => Schema.decodeUnknown(ModelsSchema)(json)),
        Effect.map(({ data }): LiteLlmModel[] =>
          data.map(({ id }) => ({ id, mode: null, readsImages: null })),
        ),
      ),
    ),
    Effect.timeout(REQUEST_TIMEOUT),
  );
}

/** The text models a LiteLLM proxy serves. */
export async function listLiteLlmModels(
  baseUrl: string,
  apiKey: string,
): Promise<ListModelsResult> {
  if (!baseUrl) return DEFAULT_RESULT;

  return pipe(
    fetchLiteLlmModels(baseUrl, apiKey),
    Effect.map((all) => {
      const named = processGenericModels(all.filter(({ mode }) => !mode));
      const typed = partition(
        all.filter(({ mode }) => mode),
        ({ mode }) => (TEXT_MODES.has(mode!) ? null : ["not_llm"]),
        ({ id }) => id,
      );
      return {
        models: sortModelsByRecency([...typed.models, ...named.models]),
        ignored: [...typed.ignored, ...named.ignored],
        metadata: extractMetadataMap(
          all,
          ({ id }) => id,
          ({ readsImages }) =>
            readsImages === null
              ? undefined
              : {
                  input_modalities: readsImages ? ["text", "image"] : ["text"],
                },
        ),
      };
    }),
    Effect.catchAll((error) => Effect.succeed(listModelsFailure(error))),
    Effect.runPromise,
  );
}

/** The transcription models a LiteLLM proxy serves. */
export async function listLiteLlmTranscriptionModels(
  baseUrl: string,
  apiKey: string,
): Promise<string[]> {
  return pipe(
    fetchLiteLlmModels(baseUrl, apiKey),
    Effect.map((models) =>
      models
        .filter(({ id, mode }) =>
          mode ? mode === "audio_transcription" : TRANSCRIPTION_NAME.test(id),
        )
        .map(({ id }) => id),
    ),
    Effect.runPromise,
  );
}
