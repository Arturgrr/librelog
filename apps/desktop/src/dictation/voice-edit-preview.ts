import { t } from "@lingui/core/macro";
import { emitTo, listen } from "@tauri-apps/api/event";

import {
  commands as dictation,
  type ContextExclusions,
  type DictationField,
  type ReturnTarget,
} from "@anlg/plugin-dictation";
import { commands as windows } from "@anlg/plugin-windows";

import {
  type DictationModels,
  refineOutcome,
  type RefineOptions,
} from "./refine";

// The preview's window and what the main window and it say to each other.
export const VOICE_EDIT_PREVIEW_WINDOW = "voice-edit-preview";
export const VOICE_EDIT_PREVIEW_STATE = "voice-edit-preview:state";
export const VOICE_EDIT_PREVIEW_READY = "voice-edit-preview:ready";
export const VOICE_EDIT_PREVIEW_REVISE = "voice-edit-preview:revise";
export const VOICE_EDIT_PREVIEW_INSERT = "voice-edit-preview:insert";
export const VOICE_EDIT_PREVIEW_DISCARD = "voice-edit-preview:discard";

export type VoiceEditPreviewState = {
  id: string;
  /** The selection the edits started from. */
  original: string;
  /** The text the edits so far made of it. */
  draft: string;
  /** Each instruction applied, oldest first. */
  instructions: string[];
  status: "ready" | "revising" | "inserting" | "failed";
  error: string | null;
};

/** Rewrites `draft` as `instruction` says, with the edit model. */
export type Revise = (
  draft: string,
  instruction: string,
  signal: AbortSignal,
) => Promise<string>;

/**
 * `draft` rewritten as `instruction` says, as a voice edit of a selection
 * holding the draft: the same model, instructions and window context.
 */
export async function reviseDraft({
  draft,
  instruction,
  field,
  options,
  models,
  signal,
}: {
  draft: string;
  instruction: string;
  field: DictationField | null;
  options: RefineOptions;
  models: DictationModels;
  signal: AbortSignal;
}): Promise<string> {
  const outcome = await refineOutcome({
    operationId: crypto.randomUUID(),
    text: instruction,
    terms: [],
    options: { ...options, voiceEdit: true },
    // A voice edit runs only on a selection it can check again; the draft
    // is checked when it is inserted, against the selection it came from.
    field: {
      text: null,
      context: field?.context ?? null,
      selection: draft,
      fingerprint: field?.fingerprint ?? "voice-edit-preview",
    },
    models,
    signal,
  });
  if (outcome.type === "edited") return outcome.text;
  throw new Error(t`Your AI model couldn't apply this change.`);
}

type Session = {
  state: VoiceEditPreviewState;
  revise: Revise;
  /** Where the draft goes: over the same selection, in the app it was made in. */
  fingerprint: string | null;
  exclusions: ContextExclusions | null;
  returnTo: ReturnTarget | null;
  running: AbortController | null;
};

let session: Session | null = null;
let listening: Promise<void> | null = null;

function publish(state: VoiceEditPreviewState) {
  if (session) session.state = state;
  void emitTo(VOICE_EDIT_PREVIEW_WINDOW, VOICE_EDIT_PREVIEW_STATE, state).catch(
    () => {},
  );
}

// The panel loads after the first events are sent, so it asks for the latest
// state once it listens; its buttons and typed instructions come back here.
function listenToPanel() {
  listening ??= Promise.all([
    listen(VOICE_EDIT_PREVIEW_READY, () => {
      if (session) publish(session.state);
    }),
    listen<string>(VOICE_EDIT_PREVIEW_REVISE, ({ payload }) => {
      void reviseVoiceEditDraft(payload);
    }),
    listen(VOICE_EDIT_PREVIEW_INSERT, () => {
      void insertVoiceEditDraft();
    }),
    listen(VOICE_EDIT_PREVIEW_DISCARD, () => {
      discardVoiceEditDraft();
    }),
  ]).then(() => {});
  return listening;
}

/** Whether a draft waits in the preview, so the next dictation revises it. */
export function hasVoiceEditDraft() {
  return session !== null;
}

/**
 * Shows a voice edit of the selection as a draft instead of typing it: more
 * instructions, spoken or typed, revise the draft, and it is written over the
 * selection only once confirmed. A new edit replaces a draft still open.
 */
export async function openVoiceEditPreview({
  original,
  draft,
  instruction,
  revise,
  fingerprint,
  exclusions,
  returnTo,
}: {
  original: string;
  draft: string;
  instruction: string;
  revise: Revise;
  fingerprint: string | null;
  exclusions: ContextExclusions | null;
  returnTo: ReturnTarget | null;
}) {
  session?.running?.abort();
  session = {
    state: {
      id: crypto.randomUUID(),
      original,
      draft,
      instructions: [instruction],
      status: "ready",
      error: null,
    },
    revise,
    fingerprint,
    exclusions,
    returnTo,
    running: null,
  };
  await listenToPanel().catch(console.error);
  publish(session.state);
  const shown = await windows.windowShow({ type: "voiceEditPreview" });
  if (shown.status === "error") throw new Error(shown.error);
}

/** Applies one more instruction to the open draft. */
export async function reviseVoiceEditDraft(instruction: string) {
  const current = session;
  const said = instruction.trim();
  if (!current || !said || current.state.status === "inserting") return;
  current.running?.abort();
  const abort = new AbortController();
  current.running = abort;
  const before = current.state;
  publish({ ...before, status: "revising", error: null });
  try {
    const draft = await current.revise(before.draft, said, abort.signal);
    if (session !== current || abort.signal.aborted) return;
    publish({
      ...before,
      draft,
      instructions: [...before.instructions, said],
      status: "ready",
      error: null,
    });
  } catch (error) {
    if (session !== current || abort.signal.aborted) return;
    publish({
      ...before,
      status: "failed",
      error:
        error instanceof Error
          ? error.message
          : t`Could not apply this change.`,
    });
  } finally {
    if (current.running === abort) current.running = null;
  }
}

/**
 * Writes the draft over the selection it was made from, in that app. When
 * the selection changed meanwhile nothing is typed: the draft is copied, so
 * it can still be pasted.
 */
export async function insertVoiceEditDraft() {
  const current = session;
  if (!current || current.state.status !== "ready") return;
  publish({ ...current.state, status: "inserting" });
  await windows.windowHide({ type: "voiceEditPreview" }).catch(console.error);
  const inserted = await dictation.insertDictation(
    current.state.draft,
    current.fingerprint
      ? { type: "replaceSelection", fingerprint: current.fingerprint }
      : { type: "fit" },
    current.exclusions,
    null,
    current.returnTo,
  );
  if (session !== current) return;
  if (inserted.status === "ok" && !inserted.data.noField) {
    session = null;
    return;
  }
  await navigator.clipboard.writeText(current.state.draft).catch(() => {});
  publish({
    ...current.state,
    status: "ready",
    error: t`Could not write the draft over your selection, so it was copied instead. Paste it where you want it.`,
  });
  await windows.windowShow({ type: "voiceEditPreview" }).catch(console.error);
}

/** Closes the preview, leaving the selection as it was. */
export function discardVoiceEditDraft() {
  session?.running?.abort();
  session = null;
  void windows.windowHide({ type: "voiceEditPreview" }).catch(console.error);
}
