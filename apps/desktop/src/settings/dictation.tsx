import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { platform } from "@tauri-apps/plugin-os";
import { useShallow } from "zustand/react/shallow";

import { Button } from "@anlg/ui/components/ui/button";
import { Textarea } from "@anlg/ui/components/ui/textarea";

import { AutocompleteSettings } from "./autocomplete";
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
import { DictationClipboardSettings } from "./dictation-paste-last";
import {
  DictationOutputExtrasSettings,
  DictationSendPhraseSettings,
  DictationSilenceStopSetting,
  DictationStopPhraseSettings,
} from "./dictation-phrases";
import { DictationPresetSettings } from "./dictation-presets";
import { DictationScriptSettings } from "./dictation-scripts";
import { DictationSendSettings } from "./dictation-send";
import { DictationSoundSettings } from "./dictation-sounds";
import { DictationSpokenSettings } from "./dictation-spoken";
import { DictationVoiceFilterSettings } from "./dictation-voice-filter";
import { DictationWakeWordSettings } from "./dictation-wake-word";
import { DictationWritingSettings } from "./dictation-writing";
import { TranscriptionModelSetting } from "./model-select";
import { SettingsPage, SettingsSection } from "./page";
import { SettingToggle } from "./toggle";

import { DictationHistorySettings } from "~/dictation/history/settings";
import { useDictationShortcutEntries } from "~/dictation/shortcut-modes";
import { useDictationStatus } from "~/dictation/state";
import { DictationVadSettings } from "~/settings/dictation-vad";
import { useConfigValue } from "~/shared/config";
import { ShortcutGroup } from "~/shortcuts/group";
import { useTabs } from "~/store/zustand/tabs";

export function SettingsDictation() {
  const { t } = useLingui();
  const openNew = useTabs((state) => state.openNew);
  return (
    <SettingsPage
      title={<Trans>Dictation</Trans>}
      lead={
        <Trans>
          Speak into the focused text field in your apps. Your transcript
          appears when you finish. You can start the next dictation while
          earlier ones are transcribed; they're inserted in order.
        </Trans>
      }
      sections={[
        { id: "general", label: t`General`, content: <General /> },
        {
          id: "sound",
          label: t`Microphone and sound`,
          content: <MicrophoneAndSound />,
        },
        { id: "text", label: t`Text`, content: <Text /> },
        {
          id: "ai",
          label: t`AI`,
          content: (
            <div className="flex flex-col gap-6">
              <DictationAiSettings />
              <DictationCleanupPromptSettings />
            </div>
          ),
        },
        {
          id: "autocomplete",
          label: t`Autocomplete`,
          content: (
            <div className="flex flex-col gap-6">
              <AutocompleteSettings />
            </div>
          ),
        },
        {
          id: "modes",
          label: t`Modes`,
          content: (
            <div className="flex flex-col gap-6">
              <DictationPresetSettings />
              <DictationModeSettings />
            </div>
          ),
        },
        {
          id: "history",
          label: t`History`,
          content: (
            <SettingsSection
              title={<Trans>History</Trans>}
              description={
                <Trans>
                  Dictation uses your microphone, transcription provider,
                  languages, and dictionary. Your history keeps dictations on
                  this computer for as long as you choose, and their recordings
                  only if you turn on Keep dictation audio; otherwise each
                  recording is deleted after transcription. With history off,
                  only your last dictation is kept, in memory, until dictation
                  is turned off or Librelog closes.
                </Trans>
              }
              action={
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => openNew({ type: "dictations" })}
                >
                  <Trans>Open history</Trans>
                </Button>
              }
            >
              <DictationHistorySettings />
            </SettingsSection>
          ),
        },
      ]}
    />
  );
}

function General() {
  const { t } = useLingui();
  const enabled = useConfigValue("dictation_enabled");
  const entries = useDictationShortcutEntries();
  const livePreview = useConfigValue("dictation_live_preview");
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
  const copy = useMutation({
    mutationFn: (transcript: string) => writeText(transcript),
  });

  return (
    <>
      <div className="flex flex-col gap-6">
        <SettingToggle
          setting="dictation_enabled"
          id="enable-dictation"
          title={<Trans>Enable dictation</Trans>}
          description={
            <Trans>
              Keep Librelog running to use your dictation shortcuts in other
              apps.
            </Trans>
          }
        />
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
        <TranscriptionModelSetting
          feature="dictation"
          description={
            <Trans>
              Dictation can use a different model from notes, such as a faster
              one.
            </Trans>
          }
        />
        <DictationLanguageSettings />
      </div>
      <ShortcutGroup group="dictation" />
      <p className="text-muted-foreground text-xs">
        {platform() === "linux" ? (
          <Trans>
            On Wayland, your desktop asks you to approve each new shortcut and
            may let you choose other keys; Librelog shows the keys it uses. Use
            Control + Alt + period to cancel a dictation. On X11, press the
            cancel shortcut. Where a field doesn't take text through
            accessibility, Librelog pastes it through the clipboard; on Wayland
            your desktop asks once to allow Librelog to control the keyboard for
            that.
          </Trans>
        ) : (
          <Trans>
            The cancel shortcut cancels the dictation you're recording, or else
            the last one still being transcribed. Let go of a held shortcut to
            finish, or use the indicator to cancel.
          </Trans>
        )}
      </p>
      <SettingsSection title={<Trans>Live text</Trans>}>
        <SettingToggle
          setting="dictation_live_preview"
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
        />
        {livePreview && platform() === "linux" && (
          <SettingToggle
            setting="dictation_live_typing"
            id="live-typing"
            title={<Trans>Type live into the field (experimental)</Trans>}
            description={
              <Trans>
                Show the preview's words underlined in the field as you speak,
                then replace them with the finished text. On Wayland it needs a
                compositor such as Hyprland or Sway, or IBus, as GNOME has.
                Elsewhere it works in GTK apps and, on X11, in Google Docs, Word
                on the web, Zoho Writer and ONLYOFFICE. Other apps get the text
                when you finish.
              </Trans>
            }
          />
        )}
        {livePreview && platform() === "macos" && (
          <SettingToggle
            setting="dictation_live_typing_canvas"
            id="live-typing-canvas"
            title={<Trans>Type live into web documents</Trans>}
            description={
              <Trans>
                Experimental. In Google Docs, Word on the web, Zoho Writer and
                ONLYOFFICE, types the preview's words as you speak and corrects
                them until the finished text replaces them. If you type or click
                meanwhile, it stops and adds only what is missing.
              </Trans>
            }
          />
        )}
        <SettingToggle
          setting="dictation_faster_live_text"
          id="faster-live-text"
          title={<Trans>Faster live text</Trans>}
          description={
            <Trans>
              Send your voice to the live connection in shorter pieces, so words
              show up sooner in the preview and for the stop phrase. Uses a
              little more network.
            </Trans>
          }
        />
      </SettingsSection>
      <SettingsSection title={<Trans>By voice</Trans>}>
        {entries.some((entry) => entry.mode !== "hold") && (
          <>
            <DictationStopPhraseSettings />
            <DictationSilenceStopSetting />
          </>
        )}
        <DictationWakeWordSettings />
      </SettingsSection>
      <SettingsSection title={<Trans>Try it</Trans>}>
        <label className="flex flex-col gap-2 text-sm">
          <span>
            <Trans>Try dictation</Trans>
          </span>
          <Textarea
            placeholder={t`Click here, then use a dictation shortcut.`}
          />
        </label>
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
      </SettingsSection>
    </>
  );
}

function MicrophoneAndSound() {
  const warmMicrophone = useConfigValue("dictation_warm_microphone");
  return (
    <>
      <SettingsSection title={<Trans>Microphone</Trans>}>
        <DictationMicrophoneSettings />
        <SettingToggle
          setting="dictation_warm_microphone"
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
        />
        {!warmMicrophone && <DictationKeepMicrophoneOpen />}
        <DictationVoiceFilterSettings />
        <DictationVadSettings />
      </SettingsSection>
      <SettingsSection title={<Trans>Sounds and indicator</Trans>}>
        <DictationSoundSettings />
        <DictationIndicatorSetting />
        <DictationAudioSettings />
      </SettingsSection>
    </>
  );
}

function Text() {
  return (
    <>
      <SettingsSection title={<Trans>Where it goes</Trans>}>
        <DictationOutputSettings />
        <DictationInsertionSettings />
        <DictationOutputExtrasSettings />
        <DictationClipboardSettings />
      </SettingsSection>
      <SettingsSection title={<Trans>Sending</Trans>}>
        <DictationSendSettings />
        <DictationSendPhraseSettings />
      </SettingsSection>
      <SettingsSection title={<Trans>How it is written</Trans>}>
        <DictationSpokenSettings />
        <DictationWritingSettings />
        <DictationScriptSettings />
      </SettingsSection>
    </>
  );
}
