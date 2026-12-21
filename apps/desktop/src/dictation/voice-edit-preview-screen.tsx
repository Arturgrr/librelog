import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { emit, listen } from "@tauri-apps/api/event";
import { useState } from "react";
import { useHotkeys } from "react-hotkeys-hook";

import { Check, CircleNotch, X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import {
  VOICE_EDIT_PREVIEW_DISCARD,
  VOICE_EDIT_PREVIEW_INSERT,
  VOICE_EDIT_PREVIEW_READY,
  VOICE_EDIT_PREVIEW_REVISE,
  VOICE_EDIT_PREVIEW_STATE,
  type VoiceEditPreviewState,
} from "./voice-edit-preview";

import { CompareTexts } from "~/dictation/history/diff-text";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { StandaloneWindowShell } from "~/shared/window-shell";

/**
 * The draft of a voice edit: what the instructions so far made of the
 * selection, marked against it. Dictating again, or typing below, changes it
 * further; Insert writes it over the selection and Escape drops it.
 */
export function VoiceEditPreviewScreen() {
  const { t } = useLingui();
  const [state, setState] = useState<VoiceEditPreviewState | null>(null);

  useMountEffect(() => {
    const stop = listen<VoiceEditPreviewState>(
      VOICE_EDIT_PREVIEW_STATE,
      ({ payload }) => setState(payload),
    );
    void stop.then(() => emit(VOICE_EDIT_PREVIEW_READY));
    return () => void stop.then((unlisten) => unlisten());
  });

  const discard = () => void emit(VOICE_EDIT_PREVIEW_DISCARD);
  const insert = () => void emit(VOICE_EDIT_PREVIEW_INSERT);
  useHotkeys("esc", discard, { enableOnFormTags: true }, []);
  useHotkeys("mod+enter", insert, { enableOnFormTags: true }, []);

  const form = useForm({
    defaultValues: { instruction: "" },
    onSubmit: ({ value }) => {
      if (!value.instruction.trim()) return;
      void emit(VOICE_EDIT_PREVIEW_REVISE, value.instruction);
      form.reset();
    },
  });

  const busy = state?.status === "revising" || state?.status === "inserting";

  return (
    <StandaloneWindowShell>
      <div className="bg-background text-foreground flex h-full flex-col gap-3 p-4 pt-10">
        <div className="flex items-start justify-between gap-3">
          <ol className="text-muted-foreground min-w-0 flex-1 text-xs">
            {(state?.instructions ?? []).map((instruction, index) => (
              <li key={index} className="truncate">
                {instruction}
              </li>
            ))}
          </ol>
          <Button
            size="icon"
            variant="ghost"
            aria-label={t`Discard the draft`}
            onClick={discard}
          >
            <X className="size-4" />
          </Button>
        </div>
        <div className="scrollbar-soft min-h-0 flex-1 overflow-y-auto">
          {state && (
            <CompareTexts before={state.original} after={state.draft} />
          )}
          {state?.status === "revising" && (
            <p className="text-muted-foreground mt-2 flex items-center gap-1 text-xs">
              <CircleNotch className="size-3 animate-spin" aria-hidden="true" />
              <Trans>Applying your change…</Trans>
            </p>
          )}
          {state?.error && (
            <p className="text-destructive mt-2 text-xs" role="alert">
              {localizeExternalMessage(state.error)}
            </p>
          )}
        </div>
        <form
          className="flex gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            event.stopPropagation();
            void form.handleSubmit();
          }}
        >
          <form.Field name="instruction">
            {(field) => (
              <Input
                className="h-8 flex-1"
                aria-label={t`Another change`}
                placeholder={t`Dictate or type another change`}
                value={field.state.value}
                disabled={!state || busy}
                onChange={(event) => field.handleChange(event.target.value)}
              />
            )}
          </form.Field>
          <Button
            size="sm"
            disabled={!state || busy || !state.draft.trim()}
            onClick={insert}
            type="button"
          >
            <Check className="size-4" />
            <Trans>Insert</Trans>
          </Button>
        </form>
      </div>
    </StandaloneWindowShell>
  );
}
