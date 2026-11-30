import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation } from "@tanstack/react-query";
import { useId, type ReactNode } from "react";

import { commands as shortcutCommands } from "@anlg/plugin-shortcut";
import { X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";

import { DesktopShortcutsNote } from "./desktop-shortcuts";
import {
  ShortcutCapture,
  ShortcutCaptureHint,
  ShortcutKeys,
  shortcutKeys,
  useKeyLabel,
  useShortcutRecorder,
} from "./dictation-shortcut";

import { useAnnotateShortcuts } from "~/annotate/system";
import { useCaptureShortcuts } from "~/capture/system";
import { MAX_SIGNATURE_LENGTH } from "~/dictation/output";
import { useDictationPresetShortcut } from "~/dictation/presets";
import { voicePromptPhraseProblem } from "~/dictation/refine";
import { useTakenDictationShortcuts } from "~/dictation/shortcut-modes";
import { typedTextAvailable, useTypedTextStatus } from "~/dictation/typed-text";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { setSettingValue, useSetSettingValue } from "~/settings/queries";
import { SettingRow, SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/** Finishing a hands-free dictation by saying a phrase. */
export function DictationStopPhraseSettings() {
  const { t } = useLingui();
  const enabled = useConfigValue("dictation_stop_phrase");
  const setEnabled = useSetSettingValue("dictation_stop_phrase");
  return (
    <>
      <SettingSwitchRow
        title={<Trans>Stop by voice</Trans>}
        description={
          <Trans>
            End a hands-free dictation by saying "stop dictation" ("parar
            ditado" in Portuguese); the phrase isn't typed. It needs a
            transcription model that shows live text while you speak; with other
            models, press the shortcut to finish.
          </Trans>
        }
        checked={enabled}
        onChange={setEnabled}
      />
      {enabled && (
        <TextSetting
          setting="dictation_stop_phrase_text"
          label={<Trans>Your stop phrase</Trans>}
          hint={
            <Trans>
              Leave it empty to use "stop dictation" and, in Portuguese, "parar
              ditado" or "pare o ditado". Your own phrase replaces them.
            </Trans>
          }
          placeholder={t`stop dictation`}
          problem={voicePromptPhraseProblem}
        />
      )}
    </>
  );
}

/** A signature line and the spoken clipboard phrase. */
export function DictationOutputExtrasSettings() {
  const { t } = useLingui();
  const signature = useConfigValue("dictation_signature");
  const setSignature = useSetSettingValue("dictation_signature");
  const clipboard = useConfigValue("dictation_clipboard_phrase");
  const setClipboard = useSetSettingValue("dictation_clipboard_phrase");
  return (
    <div className="flex flex-col gap-6">
      <SettingSwitchRow
        title={<Trans>Add a signature</Trans>}
        description={
          <Trans>
            Adds a line at the end of each dictation, such as "— sent by voice".
            Edits of selected text don't get it.
          </Trans>
        }
        checked={signature}
        onChange={setSignature}
      />
      {signature && (
        <TextSetting
          setting="dictation_signature_text"
          label={<Trans>Your signature</Trans>}
          placeholder={t`— sent by voice`}
          maxLength={MAX_SIGNATURE_LENGTH}
        />
      )}
      <SettingSwitchRow
        title={<Trans>Paste the clipboard by voice</Trans>}
        description={
          <Trans>
            Say "paste clipboard" ("colar área de transferência" in Portuguese)
            in a dictation to put the text you copied there.
          </Trans>
        }
        checked={clipboard}
        onChange={setClipboard}
      />
      {clipboard && (
        <TextSetting
          setting="dictation_clipboard_phrase_text"
          label={<Trans>Your clipboard phrase</Trans>}
          hint={
            <Trans>
              Leave it empty to use "paste clipboard" and, in Portuguese, "colar
              área de transferência". Your own phrase replaces them.
            </Trans>
          }
          placeholder={t`paste clipboard`}
          problem={voicePromptPhraseProblem}
        />
      )}
    </div>
  );
}

function TextSetting({
  setting,
  label,
  hint,
  placeholder,
  maxLength,
  problem,
}: {
  setting:
    | "dictation_stop_phrase_text"
    | "dictation_signature_text"
    | "dictation_clipboard_phrase_text";
  label: ReactNode;
  hint?: ReactNode;
  placeholder: string;
  maxLength?: number;
  problem?: (value: string) => string | null;
}) {
  const stored = useConfigValue(setting);
  const setStored = useSetSettingValue(setting);
  const form = useForm({
    defaultValues: { text: stored },
    onSubmit: ({ value }) => {
      const next = value.text.trim();
      if (next !== stored) setStored(next);
    },
  });
  const save = () => void form.handleSubmit();

  return (
    <form
      className="border-border flex flex-col gap-2 border-l-2 pl-4"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        save();
      }}
    >
      <form.Field
        name="text"
        validators={{
          onChange: ({ value }) => problem?.(value) ?? undefined,
        }}
      >
        {(field) => (
          <label className="flex flex-col gap-2 text-sm">
            <span>{label}</span>
            {hint && (
              <span className="text-muted-foreground text-xs">{hint}</span>
            )}
            <Input
              value={field.state.value}
              placeholder={placeholder}
              maxLength={maxLength}
              aria-invalid={field.state.meta.errors.length > 0}
              onChange={(event) => field.handleChange(event.target.value)}
              onBlur={() => {
                field.handleBlur();
                if (field.state.meta.errors.length === 0) save();
              }}
            />
            {field.state.meta.errors.length > 0 && (
              <span role="alert" className="text-destructive text-xs">
                {field.state.meta.errors.join(" ")}
              </span>
            )}
          </label>
        )}
      </form.Field>
    </form>
  );
}

/** The shortcut that cleans up text already typed. */
export function DictationTypedTextSettings() {
  const { t } = useLingui();
  const label = useKeyLabel();
  const hintId = useId();
  const available = typedTextAvailable();
  const shortcut = useConfigValue("dictation_typed_text_shortcut");
  const dictation = useTakenDictationShortcuts();
  const pasteLastEnabled = useConfigValue("dictation_paste_last_enabled");
  const pasteLast = useConfigValue("dictation_paste_last_shortcut");
  const annotate = useAnnotateShortcuts();
  const capture = useCaptureShortcuts();
  const preset = useDictationPresetShortcut();
  const cancel = useConfigValue("dictation_cancel_shortcut");
  const meeting = useConfigValue("meeting_shortcut");
  const registrationError = useTypedTextStatus((state) => state.error);
  const recorder = useShortcutRecorder<"typed-text">({
    validate: async (value) => {
      const result = await shortcutCommands.validateTypedText(value, [
        ...dictation,
        ...(pasteLastEnabled ? [pasteLast] : []),
        ...annotate,
        ...capture,
        ...(preset ? [preset] : []),
        ...(cancel ? [cancel] : []),
        ...(meeting ? [meeting] : []),
      ]);
      return result.status === "error"
        ? localizeExternalMessage(result.error)
        : null;
    },
    persist: (value) => setSettingValue("dictation_typed_text_shortcut", value),
  });
  const clear = useMutation({
    mutationFn: () => setSettingValue("dictation_typed_text_shortcut", ""),
  });
  const parts = shortcut ? shortcutKeys(shortcut) : [];
  const keys = parts.map(label).join(" ");
  const busy = recorder.saving || clear.isPending;
  const error =
    recorder.error?.message ?? clear.error?.message ?? registrationError;

  return (
    <div className="flex flex-col gap-3">
      <SettingRow
        title={<Trans>Clean up typed text shortcut</Trans>}
        description={
          available ? (
            <Trans>
              Select text you typed in any app and press this shortcut: it is
              cleaned up as a dictation would be, with your AI model,
              instructions, Dictionary and style, and replaces the selection.
            </Trans>
          ) : (
            <Trans>
              Cleans up text you selected in any app as a dictation would be.
              Not available on Windows yet.
            </Trans>
          )
        }
        controlWidth="content"
      >
        {() =>
          recorder.editing !== null ? (
            <ShortcutCapture
              label={t`New clean up typed text shortcut`}
              doubleTap={false}
              describedBy={hintId}
              busy={recorder.saving}
              onInput={recorder.input}
              onConfirm={(value) => recorder.save(value, "typed-text")}
              onCancel={recorder.finish}
            />
          ) : (
            <div className="flex items-center gap-1">
              <Button
                type="button"
                variant="outline"
                aria-label={
                  shortcut ? t`Change shortcut ${keys}` : t`Set a shortcut`
                }
                disabled={busy || !available}
                onClick={() => {
                  clear.reset();
                  recorder.start("typed-text");
                }}
              >
                {shortcut ? (
                  <ShortcutKeys keys={parts} />
                ) : (
                  <span className="text-muted-foreground text-xs">
                    <Trans>Not set</Trans>
                  </span>
                )}
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="text-muted-foreground hover:text-foreground"
                aria-label={t`Clear shortcut`}
                disabled={busy || !shortcut}
                onClick={() => clear.mutate()}
              >
                <X className="size-4" />
              </Button>
            </div>
          )
        }
      </SettingRow>
      {available && shortcut && <DesktopShortcutsNote shortcuts={[shortcut]} />}
      {recorder.editing !== null && (
        <ShortcutCaptureHint id={hintId} doubleTap={false} />
      )}
      {available && error && (
        <p role="alert" className="text-destructive text-sm">
          {error}
        </p>
      )}
    </div>
  );
}
