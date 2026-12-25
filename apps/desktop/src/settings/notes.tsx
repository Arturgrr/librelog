import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";
import { useState } from "react";

import { commands as listenerCommands } from "@anlg/plugin-transcription";
import { Hash } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import {
  AudioDeviceRow,
  AudioRetentionRow,
  TranscriptRetentionRow,
} from "./general/audio-settings";
import {
  AutoRecordAppsSetting,
  ForgotToRecordSetting,
} from "./general/auto-record-apps";
import { BrowserExtensionSettings } from "./general/browser-extension";
import { ContactSuggestionsSetting } from "./general/contact-suggestions";
import { ImportAppsSettings } from "./general/import-apps";
import { ImportRecordingsSettings } from "./general/import-recordings";
import { KnownVoices } from "./general/known-voices";
import { MeetingAppLogSetting } from "./general/meeting-app-log";
import {
  ExcludeDictationSetting,
  MeetingAudioSourceSetting,
  MeetingOwnVoiceSetting,
  NoiseCleanupSetting,
  PauseMediaSetting,
  SpeakerNamesSetting,
  SystemAudioCaptureSetting,
} from "./general/meeting-audio";
import { MeetingAutoStopSettings } from "./general/meeting-auto-stop";
import {
  MeetingChatSettings,
  SharedScreenSettings,
} from "./general/meeting-settings";
import { MeetingWordRadarSetting } from "./general/meeting-word-radar";
import { MicrophonePrioritySetting } from "./general/microphone-priority";
import { SampleMeetingsSetting } from "./general/sample-meetings";
import { SoundCheckSetting } from "./general/sound-check";
import { WatchedFolderSettings } from "./general/watched-folder";
import {
  SummaryFallbackSetting,
  TranscriptionModelSetting,
  WritingModelSetting,
} from "./model-select";
import { SettingsPage, SettingsSection } from "./page";
import { SettingToggle } from "./toggle";

import { useFoldersWithDefaults } from "~/folders/defaults";
import { EditFolderDialog } from "~/folders/edit-dialog";
import { folderDisplayName } from "~/session/folders";
import { useSetSettingValue } from "~/settings/queries";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { RowButton, RowCard } from "~/shared/ui/page";
import { ShortcutGroup } from "~/shortcuts/group";
import { useTabs } from "~/store/zustand/tabs";
import { useTagDialog } from "~/tags/dialogs";
import { TagName } from "~/tags/tag";
import { useUserTemplates } from "~/templates/queries";

/** Everything about meetings and notes, from the models to where audio goes. */
export function SettingsNotes() {
  const { t } = useLingui();
  return (
    <SettingsPage
      title={<Trans>AI notes</Trans>}
      lead={<Trans>From the recording to the summary, tags and tasks.</Trans>}
      sections={[
        {
          id: "models",
          label: t`Models and summary`,
          content: <ModelsAndSummary />,
        },
        {
          id: "folders-and-tags",
          label: t`Folders and tags`,
          content: <FoldersAndTags />,
        },
        { id: "recording", label: t`Recording`, content: <Recording /> },
        {
          id: "start-and-stop",
          label: t`Start and stop`,
          content: <StartAndStop />,
        },
        { id: "voices", label: t`Voices`, content: <Voices /> },
        { id: "files", label: t`Files`, content: <Files /> },
      ]}
    />
  );
}

function ModelsAndSummary() {
  return (
    <>
      <SettingsSection title={<Trans>Models</Trans>}>
        <TranscriptionModelSetting
          feature="notes"
          description={
            <Trans>
              Used for meetings and files you transcribe. Dictation and Annotate
              can have their own.
            </Trans>
          }
        />
        <WritingModelSetting
          feature="notes"
          title={<Trans>Summary model</Trans>}
          description={
            <Trans>Writes summaries, titles, chapters and suggestions.</Trans>
          }
        />
        <SummaryFallbackSetting id="summary-fallback-model" />
      </SettingsSection>
      <SettingsSection title={<Trans>Summary</Trans>}>
        <SettingToggle
          setting="auto_summary"
          id="auto-summary"
          title={<Trans>Summarize automatically</Trans>}
          description={
            <Trans>
              Write the summary as soon as a meeting ends or a recording is
              transcribed. When off, choose Generate summary in the note's
              Summary tab.
            </Trans>
          }
        />
        <DefaultTemplateSetting />
        <SettingToggle
          setting="meeting_live_chapters"
          id="live-chapters"
          title={<Trans>Live chapters</Trans>}
          description={
            <Trans>
              Split the transcript into topics while you record, using your
              Intelligence model. Sends new transcript to it about every three
              minutes.
            </Trans>
          }
        />
      </SettingsSection>
      <SettingsSection title={<Trans>Note text</Trans>}>
        <SettingToggle
          setting="note_full_width"
          id="note-full-width"
          title={<Trans>Full-width notes</Trans>}
          description={
            <Trans>
              Let the text fill the window. When off, wide windows center it at
              a comfortable reading width.
            </Trans>
          }
        />
      </SettingsSection>
    </>
  );
}

const AUTO_TEMPLATE = "auto";

function DefaultTemplateSetting() {
  const { t } = useLingui();
  const templates = useUserTemplates();
  const selected = useConfigValue("selected_template_id");
  const setSelected = useSetSettingValue("selected_template_id");
  const openNew = useTabs((state) => state.openNew);
  return (
    <div className="flex flex-col gap-1">
      <SettingRow
        title={<Trans>Default template</Trans>}
        description={
          <Trans>
            A folder or a tag can ask for another one, and you can change it in
            each note.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select
            value={selected || AUTO_TEMPLATE}
            onValueChange={(id) => setSelected(id === AUTO_TEMPLATE ? "" : id)}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={AUTO_TEMPLATE}>{t`Automatic`}</SelectItem>
              {templates.map((template) => (
                <SelectItem key={template.id} value={template.id}>
                  {template.title || t`Untitled`}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      <Button
        variant="link"
        className="h-auto self-end p-0 text-xs"
        onClick={() => openNew({ type: "templates" })}
      >
        <Trans>See all templates</Trans>
      </Button>
    </div>
  );
}

function FoldersAndTags() {
  const suggest = useConfigValue("summary_suggest_tags");
  const organize = useTagDialog((state) => state.show);
  const openNew = useTabs((state) => state.openNew);
  const folders = useFoldersWithDefaults().filter(
    ({ tags }) => tags.length > 0,
  );
  const [editing, setEditing] = useState<string | null>(null);

  return (
    <>
      <SettingsSection
        title={<Trans>Tags</Trans>}
        description={
          <Trans>
            Write # in a note or use the row under its title. A slash makes a
            subtag, as in project/checkout.
          </Trans>
        }
        action={
          <Button
            size="sm"
            variant="outline"
            onClick={() => organize({ kind: "organize" })}
          >
            <Hash size={14} />
            <Trans>Organize tags</Trans>
          </Button>
        }
      >
        <SettingToggle
          setting="summary_suggest_tags"
          id="suggest-tags"
          title={<Trans>Suggest tags for each note</Trans>}
          description={
            <Trans>
              After the summary, your Intelligence model picks tags that fit.
              You accept or dismiss each one.
            </Trans>
          }
        />
        {suggest ? (
          <>
            <SettingToggle
              setting="summary_suggest_new_tags"
              id="suggest-new-tags"
              title={<Trans>Suggest new tags too</Trans>}
              description={
                <Trans>
                  When off, only tags you already have are suggested.
                </Trans>
              }
            />
            <SettingToggle
              setting="summary_accept_tags"
              id="accept-suggested-tags"
              title={<Trans>Add suggested tags by itself</Trans>}
              description={
                <Trans>Skips asking you. You can still remove them.</Trans>
              }
            />
          </>
        ) : null}
        <SettingToggle
          setting="tasks_inherit_note_tags"
          id="tasks-inherit-tags"
          title={<Trans>Tasks take the tags of their note</Trans>}
          description={
            <Trans>
              A task shows its note's tags and is found by them. It can also
              have its own.
            </Trans>
          }
        />
        <SettingToggle
          setting="tag_captures_and_dictations"
          id="tag-captures-and-dictations"
          title={<Trans>Tags on captures and dictations</Trans>}
          description={
            <Trans>
              Tag them too, so a tag's page gathers everything about a subject.
            </Trans>
          }
        />
      </SettingsSection>
      <SettingsSection
        title={<Trans>Folders</Trans>}
        action={
          <Button
            size="sm"
            variant="outline"
            onClick={() => openNew({ type: "folders" })}
          >
            <Trans>See all folders</Trans>
          </Button>
        }
      >
        <SettingToggle
          setting="summary_suggest_folder"
          id="suggest-folder"
          title={<Trans>Suggest a folder</Trans>}
          description={
            <Trans>
              After the summary of a meeting in no folder, ask your Intelligence
              model which of your folders fits it, and offer to move it there.
            </Trans>
          }
        />
        <div className="flex flex-col gap-2">
          <h3 className="text-sm font-medium">
            <Trans>Tags of each folder</Trans>
          </h3>
          <p className="text-muted-foreground text-xs">
            <Trans>
              A new note in the folder starts with them. Choose them when you
              edit a folder.
            </Trans>
          </p>
          {folders.length > 0 ? (
            <RowCard>
              {folders.map(({ path, tags }) => (
                <RowButton key={path} onClick={() => setEditing(path)}>
                  <span className="min-w-0 flex-1 truncate">
                    {folderDisplayName(path)}
                  </span>
                  <span className="flex min-w-0 flex-wrap justify-end gap-1">
                    {tags.map((tag) => (
                      <span
                        key={tag}
                        className="bg-layer-2 text-foreground inline-flex h-6 max-w-full items-center rounded-sm px-1.5 text-xs"
                      >
                        <TagName tag={tag} />
                      </span>
                    ))}
                  </span>
                </RowButton>
              ))}
            </RowCard>
          ) : null}
        </div>
      </SettingsSection>
      {editing ? (
        <EditFolderDialog path={editing} onClose={() => setEditing(null)} />
      ) : null}
    </>
  );
}

function Recording() {
  const microphone = useConfigValue("microphone_device");
  const setMicrophone = useSetSettingValue("microphone_device");
  const devices = useQuery({
    queryKey: ["microphone-devices"],
    queryFn: async () => {
      const result = await listenerCommands.listMicrophoneDevices();
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
    refetchInterval: 3_000,
  });
  return (
    <>
      <SettingsSection title={<Trans>Audio</Trans>}>
        <AudioDeviceRow
          title={<Trans>Microphone</Trans>}
          description={
            <Trans>Choose the microphone that captures your voice.</Trans>
          }
          value={microphone}
          devices={devices.data ?? []}
          onChange={setMicrophone}
        />
        <MicrophonePrioritySetting />
        <MeetingAudioSourceSetting />
        {platform() === "macos" ? <SystemAudioCaptureSetting /> : null}
        <SoundCheckSetting />
        <PauseMediaSetting />
        <ExcludeDictationSetting />
        <NoiseCleanupSetting />
        <MeetingOwnVoiceSetting />
      </SettingsSection>
      <SettingsSection title={<Trans>While recording</Trans>}>
        <SettingToggle
          setting="show_floating_bar"
          id="floating-bar"
          title={<Trans>Show floating bar</Trans>}
          description={
            <Trans>Control listening without reopening Librelog.</Trans>
          }
        />
        <MeetingWordRadarSetting />
        <MeetingAppLogSetting />
        <MeetingChatSettings />
      </SettingsSection>
      <SettingsSection title={<Trans>Screen</Trans>}>
        <SharedScreenSettings />
      </SettingsSection>
      <ShortcutGroup group="notes" />
    </>
  );
}

function StartAndStop() {
  return (
    <>
      <SettingsSection title={<Trans>Start</Trans>}>
        <AutoRecordAppsSetting />
        <ForgotToRecordSetting />
      </SettingsSection>
      <SettingsSection title={<Trans>Stop</Trans>}>
        <SettingToggle
          setting="auto_stop_meetings"
          id="stop-when-meeting-ends"
          title={<Trans>Stop when meeting ends</Trans>}
          description={
            <Trans>
              Stop listening when your call ends. Recordings you started
              yourself ask first.
            </Trans>
          }
        />
        <MeetingAutoStopSettings />
      </SettingsSection>
      <SettingsSection title={<Trans>Google Meet</Trans>}>
        <BrowserExtensionSettings />
      </SettingsSection>
    </>
  );
}

function Voices() {
  return (
    <>
      <SettingsSection title={<Trans>Who said what</Trans>}>
        <SettingToggle
          setting="refine_speakers"
          id="separate-speakers"
          title={<Trans>Separate speakers after meetings</Trans>}
          description={
            <Trans>
              When a meeting is transcribed live on this Mac, tell apart the
              people who shared your microphone or your computer's audio once it
              ends. Needs saved audio and takes a few minutes after each
              meeting.
            </Trans>
          }
        />
        <SettingToggle
          setting="meeting_live_diarization"
          id="meeting-live-diarization"
          title={<Trans>Separate voices live (experimental)</Trans>}
          description={
            <Trans>
              While a meeting records with an on-device model, tell apart the
              people in the call, or around your microphone when there is no
              call, as they speak. Uses more of your computer, and stops on its
              own if it can't keep up.
            </Trans>
          }
        />
        <SpeakerNamesSetting />
        <ContactSuggestionsSetting />
        <SettingToggle
          setting="remember_speakers"
          id="remember-speakers"
          title={<Trans>Remember speakers</Trans>}
          description={
            <Trans>
              Build voiceprints from meeting audio so speakers you name in a
              transcript are recognized in later meetings. Voiceprints never
              leave this device, and unnamed ones are deleted after 45 days.
            </Trans>
          }
        />
      </SettingsSection>
      <KnownVoices />
    </>
  );
}

function Files() {
  return (
    <>
      <SettingsSection title={<Trans>Storage</Trans>}>
        <AudioRetentionRow />
        <TranscriptRetentionRow />
      </SettingsSection>
      <WatchedFolderSettings />
      <ImportRecordingsSettings />
      <ImportAppsSettings />
      <SampleMeetingsSetting />
    </>
  );
}
