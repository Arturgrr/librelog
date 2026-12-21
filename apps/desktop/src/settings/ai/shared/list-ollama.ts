import { fetch as tauriFetch } from "@tauri-apps/plugin-http";
import { Effect, pipe } from "effect";
import { Ollama } from "ollama/browser";

import {
  DEFAULT_RESULT,
  listModelsFailure,
  type IgnoredModel,
  type ListModelsResult,
  type ModelIgnoreReason,
  type ModelMetadata,
  REQUEST_TIMEOUT,
} from "./list-common";

import { withNetworkProxy } from "~/shared/network-proxy";

export async function listOllamaModels(
  baseUrl: string,
  _apiKey: string,
): Promise<ListModelsResult> {
  if (!baseUrl) {
    return DEFAULT_RESULT;
  }

  return pipe(
    createOllamaClient(baseUrl),
    Effect.flatMap((ollama) =>
      pipe(
        fetchOllamaInventory(ollama),
        Effect.flatMap(({ models, runningModelNames }) =>
          pipe(
            fetchOllamaDetails(ollama, models, runningModelNames),
            Effect.map(summarizeOllamaDetails),
          ),
        ),
      ),
    ),
    Effect.timeout(REQUEST_TIMEOUT),
    Effect.catchAll((error) => Effect.succeed(listModelsFailure(error))),
    Effect.runPromise,
  );
}

const createOllamaClient = (baseUrl: string) =>
  Effect.sync(() => {
    const host = baseUrl.replace(/\/v1\/?$/, "");
    const ollamaOrigin = new URL(host).origin;
    const ollamaFetch: typeof fetch = async (input, init) => {
      const headers = new Headers(init?.headers);
      headers.set("Origin", ollamaOrigin);
      return tauriFetch(
        input as RequestInfo | URL,
        withNetworkProxy(input as RequestInfo | URL, { ...init, headers }),
      );
    };
    return new Ollama({ host, fetch: ollamaFetch });
  });

const fetchOllamaInventory = (ollama: Ollama) =>
  pipe(
    Effect.all(
      [
        Effect.tryPromise(() => ollama.list()),
        Effect.tryPromise(() => ollama.ps()).pipe(
          Effect.catchAll(() =>
            Effect.succeed({
              models: [] as Array<{ name: string }>,
            }),
          ),
        ),
      ],
      { concurrency: 2 },
    ),
    Effect.map(([listResponse, psResponse]) => ({
      models: listResponse.models,
      runningModelNames: new Set<string>(
        psResponse.models?.map((model) => model.name) ?? [],
      ),
    })),
  );

const fetchOllamaDetails = (
  ollama: Ollama,
  models: Array<{ name: string }>,
  runningModelNames: Set<string>,
) =>
  Effect.all(
    models.map((model) =>
      Effect.tryPromise(() => ollama.show({ model: model.name })).pipe(
        Effect.map((info) => ({
          name: model.name,
          capabilities: info.capabilities ?? [],
          isRunning: runningModelNames.has(model.name),
        })),
        Effect.catchAll(() =>
          Effect.succeed({
            name: model.name,
            capabilities: [] as string[],
            isRunning: runningModelNames.has(model.name),
          }),
        ),
      ),
    ),
    { concurrency: 4 },
  );

const summarizeOllamaDetails = (
  details: Array<{
    name: string;
    capabilities: string[];
    isRunning: boolean;
  }>,
): ListModelsResult => {
  const supported: Array<{ name: string; isRunning: boolean }> = [];
  const ignored: IgnoredModel[] = [];
  const metadata: Record<string, ModelMetadata> = {};

  for (const detail of details) {
    const hasCompletion = detail.capabilities.includes("completion");
    const hasTools = detail.capabilities.includes("tools");

    if (hasCompletion && hasTools) {
      supported.push({ name: detail.name, isRunning: detail.isRunning });
      metadata[detail.name] = {
        input_modalities: detail.capabilities.includes("vision")
          ? ["text", "image"]
          : ["text"],
      };
    } else {
      const reasons: ModelIgnoreReason[] = [];
      if (!hasCompletion) {
        reasons.push("no_completion");
      }
      if (!hasTools) {
        reasons.push("no_tool");
      }
      ignored.push({ id: detail.name, reasons });
    }
  }

  supported.sort((a, b) => {
    if (a.isRunning === b.isRunning) {
      return a.name.localeCompare(b.name);
    }
    return a.isRunning ? -1 : 1;
  });

  return {
    models: supported.map((detail) => detail.name),
    ignored,
    metadata,
  };
};

export type OllamaPullProgress = {
  status: string;
  /** Downloaded share of every layer seen so far, 0 to 1; `null` before sizes are known. */
  fraction: number | null;
};

/**
 * Downloads `model` into the Ollama server at `baseUrl` through its
 * `/api/pull` stream, reporting the progress of all its layers together.
 * Rejects with Ollama's message when the pull fails.
 */
export async function pullOllamaModel(
  baseUrl: string,
  model: string,
  onProgress: (progress: OllamaPullProgress) => void,
  signal?: AbortSignal,
): Promise<void> {
  const ollama = await Effect.runPromise(createOllamaClient(baseUrl));
  const stream = await ollama.pull({ model, stream: true });
  const abort = () => stream.abort();
  signal?.addEventListener("abort", abort, { once: true });
  const layers = new Map<string, { total: number; completed: number }>();
  try {
    for await (const part of stream) {
      if (part.digest && part.total > 0) {
        layers.set(part.digest, {
          total: part.total,
          completed: part.completed ?? 0,
        });
      }
      let total = 0;
      let completed = 0;
      for (const layer of layers.values()) {
        total += layer.total;
        completed += Math.min(layer.completed, layer.total);
      }
      onProgress({
        status: part.status,
        fraction: total > 0 ? completed / total : null,
      });
    }
  } finally {
    signal?.removeEventListener("abort", abort);
  }
}
