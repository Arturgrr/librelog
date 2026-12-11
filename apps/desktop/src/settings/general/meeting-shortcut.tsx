import { Trans, useLingui } from "@lingui/react/macro";

import { commands as shortcutCommands } from "@anlg/plugin-shortcut";

import { useAnnotateShortcuts } from "~/annotate/system";
import { useCaptureShortcuts } from "~/capture/system";
import { useDictationPresetShortcut } from "~/dictation/presets";
import {
  useActionShortcutKeys,
  useTakenDictationShortcuts,
} from "~/dictation/shortcut-modes";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { ShortcutSettingRow } from "~/settings/dictation-shortcut-extra";
import { setSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import { useMeetingShortcutStatus } from "~/stt/meeting-shortcut";

/**
 * One shortcut that starts a meeting recording from any app, or stops the
 * one recording. Unbound until chosen, as no key is free everywhere.
 */
export function MeetingShortcutSetting() {
  const { t } = useLingui();
  const shortcut = useConfigValue("meeting_shortcut");
  const dictation = useTakenDictationShortcuts();
  const pasteLastEnabled = useConfigValue("dictation_paste_last_enabled");
  const pasteLast = useConfigValue("dictation_paste_last_shortcut");
  const typedText = useConfigValue("dictation_typed_text_shortcut");
  const cancel = useConfigValue("dictation_cancel_shortcut");
  const annotate = useAnnotateShortcuts();
  const capture = useCaptureShortcuts();
  const preset = useDictationPresetShortcut();
  const actions = useActionShortcutKeys();
  const status = useMeetingShortcutStatus((state) => state.error);

  return (
    <ShortcutSettingRow
      id="meeting-shortcut"
      title={<Trans>Meeting shortcut</Trans>}
      description={
        <Trans>
          Starts recording a meeting in a new note from any app, and stops the
          meeting being recorded.
        </Trans>
      }
      value={shortcut}
      emptyLabel={<Trans>Add shortcut</Trans>}
      captureLabel={t`New meeting shortcut`}
      validate={async (value) => {
        const result = await shortcutCommands.validateMeeting(value, [
          ...dictation,
          ...(pasteLastEnabled ? [pasteLast] : []),
          ...annotate,
          ...capture,
          ...(preset ? [preset] : []),
          ...(typedText ? [typedText] : []),
          ...(cancel ? [cancel] : []),
          ...actions,
        ]);
        return result.status === "error"
          ? localizeExternalMessage(result.error)
          : null;
      }}
      save={(value) => setSettingValue("meeting_shortcut", value)}
      reset={shortcut ? { label: <Trans>Remove</Trans>, value: "" } : null}
      status={status}
    />
  );
}
