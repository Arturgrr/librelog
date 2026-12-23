import { t } from "@lingui/core/macro";
import { type LanguageModelMiddleware, wrapLanguageModel } from "ai";

import {
  type Kind as PrivateDataKind,
  commands as miscCommands,
  type Replacement,
} from "@anlg/plugin-misc";

import { getStoredSettingValues } from "~/settings/queries";
import { resolveConfigValue } from "~/shared/config";

export type { PrivateDataKind };

export const PRIVATE_DATA_KINDS = [
  "cards",
  "documents",
  "secrets",
  "emails",
  "phones",
] as const satisfies readonly PrivateDataKind[];

type LanguageModelV3 = Parameters<typeof wrapLanguageModel>[0]["model"];
type CallOptions = Parameters<LanguageModelV3["doGenerate"]>[0];
type DeltaPart = Extract<
  StreamPart,
  { type: "text-delta" | "reasoning-delta" | "tool-input-delta" }
>;
type StreamPart =
  Awaited<
    ReturnType<LanguageModelV3["doStream"]>
  >["stream"] extends ReadableStream<infer Part>
    ? Part
    : never;

/** The chosen kinds; throws when the setting can't be read, so nothing is sent. */
export function parsePrivateDataKinds(value: string): PrivateDataKind[] {
  const parsed = JSON.parse(value) as unknown;
  if (
    !Array.isArray(parsed) ||
    !parsed.every((kind) => PRIVATE_DATA_KINDS.includes(kind))
  ) {
    throw new Error(`Unknown kinds of private data: ${value}`);
  }
  return parsed;
}

/**
 * The texts of one request with private values replaced by labels, and the
 * labels to put back. Rejects when that fails: the caller must then not send.
 */
export async function hidePrivateData(
  texts: string[],
): Promise<{ texts: string[]; replacements: Replacement[] }> {
  try {
    const kinds = parsePrivateDataKinds(
      resolveConfigValue(
        "privacy_redact_kinds",
        await getStoredSettingValues(),
      ),
    );
    if (kinds.length === 0 || texts.length === 0) {
      return { texts, replacements: [] };
    }
    const result = await miscCommands.redactPrivateData(texts, kinds);
    if (result.status === "error") throw new Error(result.error);
    if (result.data.texts.length !== texts.length) {
      throw new Error("The redactor returned another number of texts");
    }
    return result.data;
  } catch (error) {
    console.error("[private-data]", error);
    throw new Error(
      t`Librelog couldn't hide the private data in this text, so nothing was sent.`,
    );
  }
}

/** `value` with every string inside it, but no key, replaced by `change`. */
function mapStrings<T>(value: T, change: (text: string) => string): T {
  if (typeof value === "string") return change(value) as T;
  if (Array.isArray(value)) {
    return value.map((item) => mapStrings(item, change)) as T;
  }
  if (
    typeof value === "object" &&
    value !== null &&
    [Object.prototype, null].includes(Object.getPrototypeOf(value))
  ) {
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [
        key,
        mapStrings(item, change),
      ]),
    ) as T;
  }
  return value;
}

/** `value` with its private values replaced, and how to put them back. */
export async function hidePrivateDataIn<T>(
  value: T,
): Promise<{ value: T; restore: <R>(answer: R) => R }> {
  const texts: string[] = [];
  mapStrings(value, (text) => {
    texts.push(text);
    return text;
  });
  const hidden = await hidePrivateData(texts);
  let at = 0;
  return {
    value: mapStrings(value, () => hidden.texts[at++]),
    restore: (answer) =>
      mapStrings(answer, (text) =>
        restorePrivateData(text, hidden.replacements),
      ),
  };
}

// Models escape brackets in Markdown and sometimes change the case.
const LABEL = /\\?\[([a-z]+(?:[ _][a-z]+)?)[ _-]?(\d{1,5})\\?\]/giu;
// The start of a label that the next piece of a stream may finish.
const UNFINISHED_LABEL =
  /(?:\\|\\?\[(?:[a-z]{0,8}|[a-z]{1,8}[ _][a-z]{0,8})(?:[ _-]?\d{0,5})\\?)$/iu;

/** Puts back the values of the labels in `replacements`; other text stays. */
export function restorePrivateData(
  text: string,
  replacements: Replacement[],
  encode: (value: string) => string = (value) => value,
): string {
  if (replacements.length === 0) return text;
  const values = new Map(
    replacements.map(({ label, value }) => [label, encode(value)]),
  );
  return text.replace(
    LABEL,
    (written, name: string, number: string) =>
      values.get(`[${name.toUpperCase().replace("_", " ")} ${number}]`) ??
      written,
  );
}

/** Restores streamed text, holding back a label until all of it arrived. */
export function createPrivateDataRestorer(
  replacements: Replacement[],
  encode?: (value: string) => string,
) {
  let held = "";
  return {
    push(text: string): string {
      const all = held + text;
      const cut = all.match(UNFINISHED_LABEL)?.index ?? all.length;
      held = all.slice(cut);
      return restorePrivateData(all.slice(0, cut), replacements, encode);
    },
    flush(): string {
      const rest = restorePrivateData(held, replacements, encode);
      held = "";
      return rest;
    },
  };
}

/** A value as it stands inside a JSON string. */
const inJson = (value: string) => JSON.stringify(value).slice(1, -1);

const LABELS_NOTE =
  "Private values in this conversation were replaced by labels in square brackets, such as [CARD 1] or [EMAIL 2]. Where a value belongs in your answer or in a tool call, write its label exactly as given, brackets included; the user sees the real value. Never guess a value, renumber a label, or mention that values were replaced.";

const TEXT_FILE = /^(?:text\/|application\/(?:json|xml|yaml)\b)/u;

type Prompt = CallOptions["prompt"];

/** The prompt with each of its texts, attached text files too, replaced. */
function mapPrompt(prompt: Prompt, change: (text: string) => string): Prompt {
  return prompt.map((message) => {
    if (message.role === "system") {
      return { ...message, content: change(message.content) };
    }
    return {
      ...message,
      content: message.content.map((part) => {
        switch (part.type) {
          case "text":
          case "reasoning":
            return { ...part, text: change(part.text) };
          case "tool-call":
            return { ...part, input: mapStrings(part.input, change) };
          case "tool-result":
            return { ...part, output: mapToolOutput(part.output, change) };
          case "file":
            return TEXT_FILE.test(part.mediaType) && !(part.data instanceof URL)
              ? {
                  ...part,
                  data: new TextEncoder().encode(change(fileText(part.data))),
                }
              : part;
          default:
            return part;
        }
      }),
    };
  }) as Prompt;
}

function fileText(data: Uint8Array | string): string {
  return new TextDecoder().decode(
    typeof data === "string"
      ? Uint8Array.from(atob(data), (char) => char.charCodeAt(0))
      : data,
  );
}

function mapToolOutput(output: unknown, change: (text: string) => string) {
  const result = output as { type: string; value?: unknown; reason?: string };
  if (result.type === "content" && Array.isArray(result.value)) {
    return {
      ...result,
      value: result.value.map((item) =>
        item?.type === "text" ? { ...item, text: change(item.text) } : item,
      ),
    };
  }
  return {
    ...result,
    ...("value" in result && { value: mapStrings(result.value, change) }),
    ...(result.reason !== undefined && { reason: change(result.reason) }),
  };
}

async function hideInCall(params: CallOptions) {
  const texts: string[] = [];
  mapPrompt(params.prompt, (text) => {
    texts.push(text);
    return text;
  });
  const hidden = await hidePrivateData(texts);
  if (hidden.replacements.length === 0) {
    return { params, replacements: [] };
  }
  let at = 0;
  const prompt = mapPrompt(params.prompt, () => hidden.texts[at++]);
  const system = prompt.findIndex(({ role }) => role === "system");
  const noted: Prompt =
    system < 0
      ? [{ role: "system", content: LABELS_NOTE }, ...prompt]
      : prompt.map((message, index) =>
          index === system && message.role === "system"
            ? { ...message, content: `${message.content}\n\n${LABELS_NOTE}` }
            : message,
        );
  return {
    params: { ...params, prompt: noted },
    replacements: hidden.replacements,
  };
}

/**
 * Hides private values in everything an online model is sent and puts them
 * back in its answer, so notes, chat and tools have the real ones. The one
 * place all of the app's language models go through.
 */
export const privateDataMiddleware: LanguageModelMiddleware = {
  specificationVersion: "v3",
  wrapGenerate: async ({ params, model }) => {
    const hidden = await hideInCall(params);
    const result = await model.doGenerate(hidden.params);
    if (hidden.replacements.length === 0) return result;
    const inText = params.responseFormat?.type === "json" ? inJson : undefined;
    return {
      ...result,
      content: result.content.map((part) => {
        if (part.type === "text") {
          return {
            ...part,
            text: restorePrivateData(part.text, hidden.replacements, inText),
          };
        }
        if (part.type === "reasoning") {
          return {
            ...part,
            text: restorePrivateData(part.text, hidden.replacements),
          };
        }
        if (part.type === "tool-call") {
          return {
            ...part,
            input: restorePrivateData(part.input, hidden.replacements, inJson),
          };
        }
        return part;
      }),
    };
  },
  wrapStream: async ({ params, model }) => {
    const hidden = await hideInCall(params);
    const result = await model.doStream(hidden.params);
    if (hidden.replacements.length === 0) return result;
    return {
      ...result,
      stream: result.stream.pipeThrough(
        restoreStream(
          hidden.replacements,
          params.responseFormat?.type === "json",
        ),
      ),
    };
  },
};

function restoreStream(replacements: Replacement[], json: boolean) {
  const blocks = new Map<
    string,
    {
      restorer: ReturnType<typeof createPrivateDataRestorer>;
      last: DeltaPart;
    }
  >();
  const deltaType = {
    "text-delta": "text",
    "reasoning-delta": "reasoning",
    "tool-input-delta": "tool-input",
  } as const;
  type Controller = TransformStreamDefaultController<StreamPart>;
  const finish = (key: string, controller: Controller) => {
    const block = blocks.get(key);
    if (!block) return;
    blocks.delete(key);
    const delta = block.restorer.flush();
    if (delta) controller.enqueue({ ...block.last, delta });
  };

  return new TransformStream<StreamPart, StreamPart>({
    transform(part, controller) {
      switch (part.type) {
        case "text-delta":
        case "reasoning-delta":
        case "tool-input-delta": {
          const key = `${deltaType[part.type]}:${part.id}`;
          let block = blocks.get(key);
          if (!block) {
            block = {
              restorer: createPrivateDataRestorer(
                replacements,
                part.type === "tool-input-delta" ||
                  (json && part.type === "text-delta")
                  ? inJson
                  : undefined,
              ),
              last: part,
            };
            blocks.set(key, block);
          }
          block.last = part;
          const delta = block.restorer.push(part.delta);
          // A reasoning signature comes in a delta without text.
          if (delta || !part.delta) controller.enqueue({ ...part, delta });
          return;
        }
        case "text-end":
          finish(`text:${part.id}`, controller);
          break;
        case "reasoning-end":
          finish(`reasoning:${part.id}`, controller);
          break;
        case "tool-input-end":
          finish(`tool-input:${part.id}`, controller);
          break;
        case "tool-call":
          controller.enqueue({
            ...part,
            input: restorePrivateData(part.input, replacements, inJson),
          });
          return;
        case "finish":
          for (const key of [...blocks.keys()]) finish(key, controller);
          break;
      }
      controller.enqueue(part);
    },
    flush(controller) {
      for (const key of [...blocks.keys()]) finish(key, controller);
    },
  });
}

/** An online model that never gets the private values the person hides. */
export function withPrivateDataHidden(model: LanguageModelV3): LanguageModelV3 {
  return wrapLanguageModel({ model, middleware: privateDataMiddleware });
}
