import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";
import { useId } from "react";

import {
  commands as shortcutCommands,
  type DictationShortcut,
} from "@anlg/plugin-shortcut";
import { Button } from "@anlg/ui/components/ui/button";

import {
  ShortcutCapture,
  ShortcutCaptureHint,
  ShortcutKeys,
  shortcutIdentity,
  shortcutKeys,
  useShortcutRecorder,
} from "./dictation-shortcut";

import { useAnnotateShortcuts } from "~/annotate/system";
import { useCaptureShortcuts } from "~/capture/system";
import { useActionShortcutsStatus } from "~/dictation/action-shortcuts";
import { useDictationPresetShortcut } from "~/dictation/presets";
import {
  isHandsFree,
  useActionShortcutKeys,
  useExtraDictationShortcuts,
  useTakenDictationShortcuts,
} from "~/dictation/shortcut-modes";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { setSettingValue, useSetSettingValue } from "~/settings/queries";
import type { SettingId } from "~/settings/search-index";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/** A setting holding one optional shortcut, recorded in place. */
export function ShortcutSettingRow({
  id,
  title,
  description,
  value,
  emptyLabel,
  captureLabel,
  validate,
  save,
  reset,
  status = null,
  disabled = false,
}: {
  id?: SettingId;
  title: React.ReactNode;
  description: React.ReactNode;
  value: string;
  emptyLabel: React.ReactNode;
  captureLabel: string;
  validate: (value: string) => Promise<string | null>;
  save: (value: string) => Promise<void>;
  reset: { label: React.ReactNode; value: string } | null;
  /** Why the saved shortcut could not be registered, if it could not. */
  status?: string | null;
  disabled?: boolean;
}) {
  const hintId = useId();
  const recorder = useShortcutRecorder<true>({
    validate,
    persist: save,
  });
  const clear = useMutation({ mutationFn: (next: string) => save(next) });
  const busy = disabled || recorder.saving || clear.isPending;
  const error = recorder.error?.message ?? clear.error?.message ?? status;
  return (
    <div data-setting-id={id} className="flex flex-col gap-3">
      <div className="flex items-start justify-between gap-4">
        <div className="min-w-0 flex-1">
          <h3 className="mb-1 text-sm font-medium">{title}</h3>
          <p className="text-muted-foreground text-xs">{description}</p>
        </div>
        <div className="flex shrink-0 items-center gap-1">
          {recorder.editing ? (
            <ShortcutCapture
              label={captureLabel}
              doubleTap={false}
              describedBy={hintId}
              busy={recorder.saving}
              onInput={recorder.input}
              onConfirm={(next) => recorder.save(next, true)}
              onCancel={recorder.finish}
            />
          ) : (
            <Button
              type="button"
              variant="outline"
              disabled={busy}
              data-shortcut-record
              onClick={() => {
                clear.reset();
                recorder.start(true);
              }}
            >
              {value ? <ShortcutKeys keys={shortcutKeys(value)} /> : emptyLabel}
            </Button>
          )}
          {reset && value !== reset.value && (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              disabled={busy}
              onClick={() => clear.mutate(reset.value)}
            >
              {reset.label}
            </Button>
          )}
        </div>
      </div>
      {recorder.editing && (
        <ShortcutCaptureHint id={hintId} doubleTap={false} />
      )}
      {error && (
        <p role="alert" className="text-destructive text-sm">
          {error}
        </p>
      )}
    </div>
  );
}

/**
 * The key that cancels the dictation recording, held or hands-free. It is
 * taken from other apps only while one records, so a stray press of it
 * elsewhere does nothing to a dictation.
 */
export function DictationCancelShortcut() {
  const { t } = useLingui();
  const cancel = useConfigValue("dictation_cancel_shortcut");
  const dictation = useTakenDictationShortcuts();
  const typedText = useConfigValue("dictation_typed_text_shortcut");
  const meeting = useConfigValue("meeting_shortcut");
  const pasteLastEnabled = useConfigValue("dictation_paste_last_enabled");
  const pasteLast = useConfigValue("dictation_paste_last_shortcut");
  const annotate = useAnnotateShortcuts();
  const capture = useCaptureShortcuts();
  const preset = useDictationPresetShortcut();
  const actions = useActionShortcutKeys();
  return (
    <ShortcutSettingRow
      id="cancel-shortcut"
      title={<Trans>Cancel shortcut</Trans>}
      description={
        platform() === "linux" ? (
          <Trans>
            Cancels the dictation recording, and only while one records. On
            Wayland, use Control + Alt + period instead.
          </Trans>
        ) : (
          <Trans>
            Cancels the dictation recording, and only while one records. A
            dictation longer than 10 seconds asks for a second press.
          </Trans>
        )
      }
      value={cancel || "Escape"}
      emptyLabel={<Trans>Escape</Trans>}
      captureLabel={t`New cancel shortcut`}
      validate={async (value) => {
        const result = await shortcutCommands.validateCancel(value, dictation, [
          ...(pasteLastEnabled ? [pasteLast] : []),
          ...annotate,
          ...capture,
          ...(preset ? [preset] : []),
          ...(typedText ? [typedText] : []),
          ...(meeting ? [meeting] : []),
          ...actions,
        ]);
        return result.status === "error"
          ? localizeExternalMessage(result.error)
          : null;
      }}
      save={(value) => setSettingValue("dictation_cancel_shortcut", value)}
      reset={{ label: <Trans>Use Escape</Trans>, value: "Escape" }}
    />
  );
}

/**
 * Holding the mute key while a dictation records mutes the microphone
 * without ending it. The key is taken from other apps only while one
 * records, so it types as usual the rest of the time.
 */
export function DictationMuteShortcut() {
  const { t } = useLingui();
  const enabled = useConfigValue("dictation_mute_enabled");
  const setEnabled = useSetSettingValue("dictation_mute_enabled");
  const value = useConfigValue("dictation_mute_shortcut");
  const taken = useShortcutsTakenFromActions("");
  return (
    <>
      <SettingSwitchRow
        id="mute-enabled"
        title={<Trans>Hold to mute</Trans>}
        description={
          platform() === "linux" ? (
            <Trans>
              While dictating, hold the mute key to leave out what the
              microphone hears until you let go. Not available on Wayland.
            </Trans>
          ) : (
            <Trans>
              While dictating, hold the mute key to leave out what the
              microphone hears until you let go.
            </Trans>
          )
        }
        checked={enabled}
        onChange={setEnabled}
      />
      <ShortcutSettingRow
        id="mute-shortcut"
        title={<Trans>Mute key</Trans>}
        description={
          <Trans>
            Mutes only while a dictation records and you hold it. The rest of
            the time it types as usual.
          </Trans>
        }
        value={value || "Space"}
        emptyLabel={<Trans>Space</Trans>}
        captureLabel={t`New mute key`}
        validate={async (next) => {
          const result = await shortcutCommands.validateMute(next, taken);
          return result.status === "error"
            ? localizeExternalMessage(result.error)
            : null;
        }}
        save={(next) => setSettingValue("dictation_mute_shortcut", next)}
        reset={{ label: <Trans>Use Space</Trans>, value: "Space" }}
        disabled={!enabled}
      />
    </>
  );
}

type ExtraShortcutSetting =
  | "dictation_raw_shortcut"
  | "dictation_cleanup_shortcut"
  | "dictation_memo_shortcut";

/**
 * An optional shortcut that dictates as the first one does, for something
 * else: as heard, always cleaned up with AI, or into a new note.
 */
function ExtraDictationShortcut({
  id,
  setting,
  entries,
  title,
  description,
  captureLabel,
}: {
  id: SettingId;
  setting: ExtraShortcutSetting;
  entries: DictationShortcut[];
  title: React.ReactNode;
  description: React.ReactNode;
  captureLabel: string;
}) {
  const { t } = useLingui();
  const value = useConfigValue(setting);
  const extras = useExtraDictationShortcuts();
  const typedText = useConfigValue("dictation_typed_text_shortcut");
  const meeting = useConfigValue("meeting_shortcut");
  const cancel = useConfigValue("dictation_cancel_shortcut") || "Escape";
  const pasteLastEnabled = useConfigValue("dictation_paste_last_enabled");
  const pasteLast = useConfigValue("dictation_paste_last_shortcut");
  const annotate = useAnnotateShortcuts();
  const capture = useCaptureShortcuts();
  const preset = useDictationPresetShortcut();
  const actions = useActionShortcutKeys();
  const others = (
    [
      ["dictation_raw_shortcut", extras.raw],
      ["dictation_cleanup_shortcut", extras.cleanup],
      ["dictation_memo_shortcut", extras.memo],
    ] as const
  ).flatMap(([key, shortcut]) =>
    key !== setting && shortcut ? [shortcut] : [],
  );
  return (
    <ShortcutSettingRow
      id={id}
      title={title}
      description={description}
      value={value}
      emptyLabel={<Trans>Add shortcut</Trans>}
      captureLabel={captureLabel}
      validate={async (next) => {
        const identity = shortcutIdentity(next);
        if (
          entries.some((entry) => shortcutIdentity(entry.shortcut) === identity)
        )
          return t`This shortcut is already in your list.`;
        if (others.some((other) => shortcutIdentity(other) === identity))
          return t`This shortcut already dictates. Choose another one.`;
        if (typedText && shortcutIdentity(typedText) === identity)
          return t`This shortcut already cleans up typed text. Choose another one.`;
        if (meeting && shortcutIdentity(meeting) === identity)
          return t`This shortcut already starts and stops meetings. Choose another one.`;
        if (shortcutIdentity(cancel) === identity)
          return t`This shortcut already cancels dictation. Choose another one.`;
        if (actions.some((action) => shortcutIdentity(action) === identity))
          return t`This shortcut is already used by another Librelog shortcut. Choose another one.`;
        const result = await shortcutCommands.validate(
          next,
          pasteLastEnabled ? pasteLast : null,
          annotate,
          capture,
          preset,
        );
        return result.status === "error"
          ? localizeExternalMessage(result.error)
          : null;
      }}
      save={(next) => setSettingValue(setting, next)}
      reset={value ? { label: <Trans>Remove</Trans>, value: "" } : null}
    />
  );
}

/**
 * Every shortcut but `own`, for an action shortcut to keep off: the ones
 * that dictate, paste, annotate, capture, switch, clean up typed text, start
 * meetings, cancel, and the other action shortcuts.
 */
export function useShortcutsTakenFromActions(own: string) {
  const dictation = useTakenDictationShortcuts();
  const pasteLastEnabled = useConfigValue("dictation_paste_last_enabled");
  const pasteLast = useConfigValue("dictation_paste_last_shortcut");
  const typedText = useConfigValue("dictation_typed_text_shortcut");
  const meeting = useConfigValue("meeting_shortcut");
  const cancel = useConfigValue("dictation_cancel_shortcut") || "Escape";
  const annotate = useAnnotateShortcuts();
  const capture = useCaptureShortcuts();
  const preset = useDictationPresetShortcut();
  const actions = useActionShortcutKeys();
  const ownIdentity = own ? shortcutIdentity(own) : null;
  return [
    ...dictation,
    ...(pasteLastEnabled ? [pasteLast] : []),
    ...annotate,
    // The replay's and the screen memory's may be `own`.
    ...capture.filter((other) => shortcutIdentity(other) !== ownIdentity),
    ...(preset ? [preset] : []),
    typedText,
    meeting,
    cancel,
    ...actions.filter((action) => shortcutIdentity(action) !== ownIdentity),
  ].filter(Boolean);
}

/**
 * An optional shortcut that pastes the last dictation as it was heard, or
 * repeats it with the choices made now.
 */
export function DictationActionShortcut({
  setting,
  id,
  title,
  description,
  captureLabel,
}: {
  setting:
    | "dictation_paste_raw_shortcut"
    | "dictation_repeat_shortcut"
    | "dictation_scratchpad_shortcut"
    | "dictation_undo_shortcut"
    | "coding_task_shortcut"
    | "voice_chat_shortcut";
  id: SettingId;
  title: React.ReactNode;
  description: React.ReactNode;
  captureLabel: string;
}) {
  const value = useConfigValue(setting);
  const taken = useShortcutsTakenFromActions(value);
  const status = useActionShortcutsStatus((state) => state.error);
  return (
    <ShortcutSettingRow
      id={id}
      title={title}
      description={description}
      value={value}
      emptyLabel={<Trans>Add shortcut</Trans>}
      captureLabel={captureLabel}
      validate={async (next) => {
        const result = await shortcutCommands.validateAction(next, taken);
        return result.status === "error"
          ? localizeExternalMessage(result.error)
          : null;
      }}
      save={(next) => setSettingValue(setting, next)}
      reset={value ? { label: <Trans>Remove</Trans>, value: "" } : null}
      status={value ? status : null}
    />
  );
}

/**
 * An optional shortcut that dictates as the others do and types exactly what
 * was heard, as Hex's Dictate without processing.
 */
export function DictationRawShortcut({
  entries,
}: {
  entries: DictationShortcut[];
}) {
  const { t } = useLingui();
  const first = entries[0]?.mode ?? "tap";
  return (
    <ExtraDictationShortcut
      id="raw-dictation-shortcut"
      setting="dictation_raw_shortcut"
      entries={entries}
      title={<Trans>Dictate without processing</Trans>}
      description={
        isHandsFree(first) ? (
          <Trans>
            Types exactly what was heard, skipping replacements, Dictionary
            spellings, styles, AI cleanup and rewrites, and spoken commands. It
            starts and stops as your first shortcut does.
          </Trans>
        ) : (
          <Trans>
            Types exactly what was heard, skipping replacements, Dictionary
            spellings, styles, AI cleanup and rewrites, and spoken commands.
            Hold it as you hold your first shortcut.
          </Trans>
        )
      }
      captureLabel={t`New shortcut to dictate without processing`}
    />
  );
}

/** An optional shortcut whose dictations are always cleaned up with AI. */
export function DictationCleanupShortcut({
  entries,
}: {
  entries: DictationShortcut[];
}) {
  const { t } = useLingui();
  return (
    <ExtraDictationShortcut
      id="cleanup-dictation-shortcut"
      setting="dictation_cleanup_shortcut"
      entries={entries}
      title={<Trans>Dictate with AI cleanup</Trans>}
      description={
        <Trans>
          Cleans up the dictation with your AI model even while Clean up with AI
          is off, so you can choose for each dictation. It starts and stops as
          your first shortcut does.
        </Trans>
      }
      captureLabel={t`New shortcut to dictate with AI cleanup`}
    />
  );
}

/** An optional shortcut whose dictations become a new note. */
export function DictationMemoShortcut({
  entries,
}: {
  entries: DictationShortcut[];
}) {
  const { t } = useLingui();
  return (
    <ExtraDictationShortcut
      id="memo-shortcut"
      setting="dictation_memo_shortcut"
      entries={entries}
      title={<Trans>Voice memo</Trans>}
      description={
        <Trans>
          Saves what you say as a new note in Librelog instead of typing it, so
          you can capture an idea without opening the app. It starts and stops
          as your first shortcut does.
        </Trans>
      }
      captureLabel={t`New voice memo shortcut`}
    />
  );
}
