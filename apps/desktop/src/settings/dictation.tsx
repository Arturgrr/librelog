import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { platform } from "@tauri-apps/plugin-os";
import { useShallow } from "zustand/react/shallow";

import { Button } from "@anlg/ui/components/ui/button";
import { Textarea } from "@anlg/ui/components/ui/textarea";

import { AutocompleteSettings } from "./autocomplete";
import { DesktopShortcutsNote } from "./desktop-shortcuts";
import { DictationAiSettings } from "./dictation-ai";
import { DictationAudioSettings } from "./dictation-audio";
import { DictationCleanupPromptSettings } from "./dictation-cleanup-prompts";
import { DictationIndicatorSetting } from "./dictation-indicator";
import { DictationInsertionSettings } from "./dictation-insertion";
import { DictationLanguageSettings } from "./dictation-language";
import {
  DictationKeepMicrophoneOpen,
  DictationMicrophoneSettings,
} from "./dictation-microphone";
import { DictationModeSettings } from "./dictation-modes";
import { DictationOutputSettings } from "./dictation-output";
import { DictationPasteLastSettings } from "./dictation-paste-last";
import {
  DictationOutputExtrasSettings,
  DictationSendPhraseSettings,
  DictationSilenceStopSetting,
  DictationStopPhraseSettings,
  DictationTypedTextSettings,
} from "./dictation-phrases";
import { DictationPresetSettings } from "./dictation-presets";
import { DictationScriptSettings } from "./dictation-scripts";
import { DictationSendSettings } from "./dictation-send";
import { DictationShortcuts } from "./dictation-shortcut";
import {
  DictationActionShortcut,
  DictationCancelShortcut,
  DictationCleanupShortcut,
  DictationMemoShortcut,
  DictationMuteShortcut,
  DictationRawShortcut,
} from "./dictation-shortcut-extra";
import { ShortcutModeExplainer } from "./dictation-shortcut-modes";
import { DictationSoundSettings } from "./dictation-sounds";
import { DictationSpokenSettings } from "./dictation-spoken";
import { DictationVoiceFilterSettings } from "./dictation-voice-filter";
import { DictationWakeWordSettings } from "./dictation-wake-word";
import { DictationWritingSettings } from "./dictation-writing";

import { useDictationShortcutEntries } from "~/dictation/shortcut-modes";
import { useDictationStatus } from "~/dictation/state";
import { DictationVadSettings } from "~/settings/dictation-vad";
import { SettingsPageTitle } from "~/settings/page-title";
import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { useTabs } from "~/store/zustand/tabs";

export function SettingsDictation() {
  const { t } = useLingui();
  const enabled = useConfigValue("dictation_enabled");
  const shortcuts = useConfigValue("dictation_shortcuts");
  const entries = useDictationShortcutEntries();
  const livePreview = useConfigValue("dictation_live_preview");
  const setLivePreview = useSetSettingValue("dictation_live_preview");
  const liveTyping = useConfigValue("dictation_live_typing");
  const setLiveTyping = useSetSettingValue("dictation_live_typing");
  const fasterLiveText = useConfigValue("dictation_faster_live_text");
  const setFasterLiveText = useSetSettingValue("dictation_faster_live_text");
  const warmMicrophone = useConfigValue("dictation_warm_microphone");
  const setWarmMicrophone = useSetSettingValue("dictation_warm_microphone");
  const setEnabled = useSetSettingValue("dictation_enabled");
  const status = useDictationStatus(
    useShallow((state) => ({
      phase: state.phase,
      error: state.error,
      ready: state.ready,
      retry: state.retry,
      cancel: state.cancel,
      lastTranscript: state.lastTranscript,
    })),
  );
  const openNew = useTabs((state) => state.openNew);
  const copy = useMutation({
    mutationFn: (transcript: string) => writeText(transcript),
  });

  return (
    <div className="flex flex-col gap-8">
      <SettingsPageTitle title={<Trans>Dictation</Trans>} />
      <div className="flex flex-col gap-6">
        <p className="text-muted-foreground text-sm">
          <Trans>
            Speak into the focused text field in your apps. Your transcript
            appears when you finish. You can start the next dictation while
            earlier ones are transcribed; they're inserted in order.
          </Trans>
        </p>
        <SettingSwitchRow
          id="enable-dictation"
          title={<Trans>Enable dictation</Trans>}
          description={
            <Trans>
              Keep Librelog running to use your dictation shortcuts in other
              apps.
            </Trans>
          }
          checked={enabled}
          onChange={setEnabled}
        />
        <DictationShortcuts entries={entries} />
        <div className="-mt-4 flex justify-end">
          <ShortcutModeExplainer />
        </div>
        <DictationRawShortcut entries={entries} />
        <DictationCleanupShortcut entries={entries} />
        <DictationMemoShortcut entries={entries} />
        <DictationCancelShortcut />
        <DictationMuteShortcut />
        <DesktopShortcutsNote shortcuts={shortcuts} failure />
        <DictationMicrophoneSettings />
        <DictationLanguageSettings />
        <SettingSwitchRow
          id="keep-microphone-ready"
          title={<Trans>Keep microphone ready</Trans>}
          description={
            <Trans>
              Keeps the microphone open while dictation is on, so each dictation
              also catches the moment before you press the shortcut. Your
              system's microphone indicator stays on the whole time. No audio is
              kept unless you dictate.
            </Trans>
          }
          checked={warmMicrophone}
          onChange={setWarmMicrophone}
        />
        {!warmMicrophone && <DictationKeepMicrophoneOpen />}
        <SettingSwitchRow
          id="live-preview"
          title={<Trans>Live transcript preview</Trans>}
          description={
            <Trans>
              Show words in the floating panel as you speak. Uses a live
              connection to your selected transcription provider when supported;
              an on-device model transcribes what you said again every second or
              so, which uses more of your computer. Text is inserted when you
              finish.
            </Trans>
          }
          checked={livePreview}
          onChange={setLivePreview}
        />
        {livePreview && platform() === "linux" && (
          <SettingSwitchRow
            id="live-typing"
            title={<Trans>Type live into the field (experimental)</Trans>}
            description={
              <Trans>
                Show the preview's words underlined in the field as you speak,
                then replace them with the finished text. On Wayland it needs a
                compositor such as Hyprland or Sway, or IBus, as GNOME has.
                Elsewhere it works in GTK apps, and other apps get the text when
                you finish.
              </Trans>
            }
            checked={liveTyping}
            onChange={setLiveTyping}
          />
        )}
        <SettingSwitchRow
          id="faster-live-text"
          title={<Trans>Faster live text</Trans>}
          description={
            <Trans>
              Send your voice to the live connection in shorter pieces, so words
              show up sooner in the preview and for the stop phrase. Uses a
              little more network.
            </Trans>
          }
          checked={fasterLiveText}
          onChange={setFasterLiveText}
        />
        {entries.some((entry) => entry.mode !== "hold") && (
          <>
            <DictationStopPhraseSettings />
            <DictationSilenceStopSetting />
          </>
        )}
        <DictationWakeWordSettings />
        <DictationVadSettings />
        <DictationSoundSettings />
        <DictationIndicatorSetting />
        <DictationAudioSettings />
        <DictationVoiceFilterSettings />
        <DictationOutputSettings />
        <DictationInsertionSettings />
        <DictationOutputExtrasSettings />
        <DictationPasteLastSettings />
        <DictationActionShortcut
          setting="dictation_paste_raw_shortcut"
          id="paste-raw-shortcut"
          title={<Trans>Paste last dictation as heard</Trans>}
          description={
            <Trans>
              Pastes your last dictation into the focused app exactly as it was
              heard, before cleanup, prompts, replacements or spoken commands.
            </Trans>
          }
          captureLabel={t`New shortcut to paste the last dictation as heard`}
        />
        <DictationActionShortcut
          setting="dictation_repeat_shortcut"
          id="repeat-dictation-shortcut"
          title={<Trans>Repeat last dictation</Trans>}
          description={
            <Trans>
              Processes the words of your last dictation again with your
              settings, prompt and the mode of the app in front now, and types
              the result. Useful after switching prompts or apps.
            </Trans>
          }
          captureLabel={t`New shortcut to repeat the last dictation`}
        />
        <DictationActionShortcut
          setting="dictation_scratchpad_shortcut"
          id="scratchpad-shortcut"
          title={<Trans>Scratchpad</Trans>}
          description={
            <Trans>
              Opens a small notes window that stays in front of other apps, with
              tabs, and puts it away when pressed again. Dictate into it like
              any field. Notes stay on this computer.
            </Trans>
          }
          captureLabel={t`New shortcut to open the scratchpad`}
        />
        <DictationActionShortcut
          setting="dictation_undo_shortcut"
          id="undo-dictation-shortcut"
          title={<Trans>Undo last dictation</Trans>}
          description={
            <Trans>
              Erases the text your last dictation typed, as long as it is still
              right before the cursor and you haven't typed after it. Works
              where Librelog can read the field.
            </Trans>
          }
          captureLabel={t`New shortcut to undo the last dictation`}
        />
        <DictationTypedTextSettings />
        <DictationPresetSettings />
        <DictationSendSettings />
        <DictationSendPhraseSettings />
        <DictationSpokenSettings />
        <DictationWritingSettings />
        <DictationAiSettings />
        <AutocompleteSettings />
        <DictationCleanupPromptSettings />
        <DictationScriptSettings />
        <DictationModeSettings />
        {status.lastTranscript && (
          <div className="flex flex-col gap-3">
            <h3 className="text-sm font-medium">
              <Trans>Last dictation</Trans>
            </h3>
            <p className="border-border rounded-lg border p-4 text-sm whitespace-pre-wrap">
              {status.lastTranscript}
            </p>
            <Button
              className="self-start"
              variant="outline"
              disabled={copy.isPending}
              onClick={() => copy.mutate(status.lastTranscript)}
            >
              {copy.isSuccess && copy.variables === status.lastTranscript ? (
                <Trans>Copied</Trans>
              ) : (
                <Trans>Copy last dictation</Trans>
              )}
            </Button>
            {copy.isError && (
              <p role="alert" className="text-destructive text-sm">
                <Trans>
                  Could not copy the transcript. Select the text above to copy
                  it.
                </Trans>
              </p>
            )}
          </div>
        )}
        <p className="text-muted-foreground text-xs">
          {platform() === "linux" ? (
            <Trans>
              On Wayland, your desktop asks you to approve each new shortcut and
              may let you choose other keys; Librelog shows the keys it uses.
              Use Control + Alt + period to cancel a dictation. On X11, press
              the cancel shortcut. Where a field doesn't take text through
              accessibility, Librelog pastes it through the clipboard; on
              Wayland your desktop asks once to allow Librelog to control the
              keyboard for that.
            </Trans>
          ) : (
            <Trans>
              The cancel shortcut cancels only the dictation you're recording;
              earlier ones still finish. Let go of a held shortcut to finish, or
              use the indicator to cancel.
            </Trans>
          )}
        </p>
        <div className="flex flex-wrap gap-2">
          <Button
            variant="outline"
            onClick={() =>
              openNew({ type: "settings", state: { tab: "permissions" } })
            }
          >
            <Trans>Permissions</Trans>
          </Button>
          <Button
            variant="outline"
            onClick={() =>
              openNew({ type: "settings", state: { tab: "transcription" } })
            }
          >
            <Trans>Language & transcription</Trans>
          </Button>
          <Button
            variant="outline"
            onClick={() =>
              openNew({ type: "settings", state: { tab: "dictionary" } })
            }
          >
            <Trans>Dictionary</Trans>
          </Button>
          <Button
            variant="outline"
            onClick={() =>
              openNew({
                type: "settings",
                state: { tab: "dictation-history" },
              })
            }
          >
            <Trans>History</Trans>
          </Button>
        </div>
        {enabled && (
          <div className="border-border rounded-lg border p-4" role="status">
            <p className="text-sm">
              {status.phase === "recording"
                ? t`Listening…`
                : status.phase === "transcribing"
                  ? t`Transcribing…`
                  : status.phase === "starting"
                    ? t`Starting microphone…`
                    : status.ready
                      ? t`Ready to dictate`
                      : t`Setting up dictation…`}
            </p>
            {status.error && (
              <p className="text-destructive mt-2 text-sm" role="alert">
                {status.error}
              </p>
            )}
            {status.error && (
              <Button
                className="mt-2"
                variant="outline"
                onClick={() =>
                  useDictationStatus.setState({ retry: status.retry + 1 })
                }
              >
                <Trans>Retry setup</Trans>
              </Button>
            )}
            {status.phase !== "idle" && (
              <Button
                className="mt-2"
                variant="outline"
                onClick={() => status.cancel?.()}
              >
                <Trans>Cancel dictation</Trans>
              </Button>
            )}
          </div>
        )}
        <label className="flex flex-col gap-2 text-sm">
          <span>
            <Trans>Try dictation</Trans>
          </span>
          <Textarea
            placeholder={t`Click here, then use a dictation shortcut.`}
          />
        </label>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Dictation uses your microphone, transcription provider, languages,
            and dictionary. Your history keeps dictations on this computer for
            as long as you choose, and their recordings only if you turn on Keep
            dictation audio; otherwise each recording is deleted after
            transcription. With history off, only your last dictation is kept,
            in memory, until dictation is turned off or Librelog closes.
          </Trans>
        </p>
      </div>
    </div>
  );
}
