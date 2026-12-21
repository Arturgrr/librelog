import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { platform } from "@tauri-apps/plugin-os";

import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import { Textarea } from "@anlg/ui/components/ui/textarea";

import {
  useDictationCleanupRunsLocally,
  useLanguageModel,
} from "~/ai/hooks/useLLMConnection";
import { voicePromptPhraseProblem } from "~/dictation/refine";
import {
  CleanupModel,
  DictationCleanupSettings,
} from "~/settings/dictation-cleanup";
import { DictationAssistantNameSetting } from "~/settings/dictation-phrases";
import {
  DictationAnswerPanelSetting,
  DictationTranslationSetting,
} from "~/settings/dictation-translate";
import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { useTabs } from "~/store/zustand/tabs";

const MAX_EXCLUSIONS = 200;

/** Optional dictation features, each off until turned on. */
export function DictationAiSettings() {
  const cleanup = useConfigValue("dictation_cleanup");
  const setCleanup = useSetSettingValue("dictation_cleanup");
  const voiceEdit = useConfigValue("dictation_voice_edit");
  const setVoiceEdit = useSetSettingValue("dictation_voice_edit");
  const neutralVoice = useConfigValue("dictation_neutral_voice");
  const setNeutralVoice = useSetSettingValue("dictation_neutral_voice");
  const local = useDictationCleanupRunsLocally();
  const voicePrompt = useConfigValue("dictation_voice_prompt");
  const setVoicePrompt = useSetSettingValue("dictation_voice_prompt");
  const context = useConfigValue("dictation_context");
  const setContext = useSetSettingValue("dictation_context");
  const screenVocabulary = useConfigValue("dictation_screen_vocabulary");
  const setScreenVocabulary = useSetSettingValue("dictation_screen_vocabulary");
  const learning = useConfigValue("dictation_learning");
  const setLearning = useSetSettingValue("dictation_learning");
  const model = useLanguageModel();
  const openNew = useTabs((state) => state.openNew);

  return (
    <div className="flex flex-col gap-6">
      <SettingSwitchRow
        id="clean-up-with-ai"
        title={<Trans>Clean up with AI</Trans>}
        description={
          <Trans>
            Removes filler words, fixes punctuation and applies the corrections
            you say ("no, I mean Friday") using your selected AI model. If the
            model is slow or fails, your words are typed as you said them.
          </Trans>
        }
        checked={cleanup}
        onChange={setCleanup}
      />
      {cleanup && <DictationCleanupSettings />}
      <SettingSwitchRow
        id="neutral-voice"
        title={<Trans>Neutral voice</Trans>}
        description={
          <Trans>
            Rewrites each dictation in plain, standard wording with the same
            meaning, so your word choice and speaking habits don't show in what
            you type. It runs in place of cleanup, and only with a model on this
            computer (Built-in, Apple Intelligence, Ollama, LM Studio or
            Unsloth). If the rewrite changes a number, a negation, a quote, a
            link or code, your words are typed as you said them.
          </Trans>
        }
        checked={neutralVoice}
        onChange={setNeutralVoice}
      />
      {neutralVoice && (!cleanup || !local) && (
        <div className="border-border flex flex-col gap-3 border-l-2 pl-4">
          {!cleanup && <CleanupModel />}
          {!local && (
            <p className="text-muted-foreground text-xs" role="status">
              <Trans>
                Your cleanup model doesn't run on this computer, so Neutral
                voice is paused and dictation is written as before. Choose a
                model on this computer as your cleanup model to use it.
              </Trans>
            </p>
          )}
        </div>
      )}
      <SettingSwitchRow
        id="rewrite-by-voice"
        title={<Trans>Rewrite by voice</Trans>}
        description={
          <Trans>
            End a dictation with "rewrite this" ("reescreva isto" in Portuguese)
            and say how to change it, such as "we ship Friday, rewrite this,
            make it formal". Your AI model rewrites only that dictation, in
            place of cleanup. If it is slow or fails, the words before the
            phrase are typed.
          </Trans>
        }
        checked={voicePrompt}
        onChange={setVoicePrompt}
      />
      {voicePrompt && <VoicePromptPhrase />}
      <DictationAssistantNameSetting />
      <DictationAnswerPanelSetting />
      <DictationTranslationSetting />
      <SettingSwitchRow
        id="edit-selection-by-voice"
        title={<Trans>Edit selected text by voice</Trans>}
        description={
          platform() === "windows" ? (
            <Trans>
              Select text, then dictate an instruction such as "make this
              shorter" to rewrite it with your selected AI model. Not available
              on Windows yet.
            </Trans>
          ) : (
            <Trans>
              Select text, then dictate an instruction such as "make this
              shorter" to rewrite it with your selected AI model. If the edit
              fails, the selection is left unchanged.
            </Trans>
          )
        }
        checked={voiceEdit}
        onChange={setVoiceEdit}
      />
      {voiceEdit && <VoiceEditPreviewSetting />}
      <SettingSwitchRow
        id="use-screen"
        title={<Trans>Use what's on screen</Trans>}
        description={
          <Trans>
            Reads text from the window you dictate into so AI cleanup and edits
            spell its names and terms correctly. Password fields, password
            managers, private windows and the apps and websites below are never
            read, and nothing read is kept.
          </Trans>
        }
        checked={context}
        onChange={setContext}
      />
      <SettingSwitchRow
        title={<Trans>Hear the names on screen</Trans>}
        description={
          <Trans>
            Reads the window you dictate into, under the same rules as above,
            and gives up to 24 of its names and technical terms to your
            transcription model as vocabulary for that dictation only. With a
            cloud provider they are sent along with your audio. Nothing read is
            kept. Dictations with names on screen are transcribed from the whole
            recording when you finish, which can take a moment longer.
          </Trans>
        }
        checked={screenVocabulary}
        onChange={setScreenVocabulary}
      />
      <SettingSwitchRow
        id="learn-from-corrections"
        title={<Trans>Learn from your corrections</Trans>}
        description={
          <Trans>
            Gives the words you dictate most a better chance of being heard
            right, and suggests Dictionary words when you fix a dictated word in
            the field. What it learns stays on this computer.
          </Trans>
        }
        checked={learning}
        onChange={setLearning}
      />
      <ContextExclusions />
      {(cleanup || voiceEdit || voicePrompt || neutralVoice) && !model && (
        <div className="flex flex-col items-start gap-2" role="status">
          <p className="text-muted-foreground text-xs">
            <Trans>
              No AI model is selected, so dictation is typed as you said it.
            </Trans>
          </p>
          <Button
            variant="outline"
            size="sm"
            onClick={() =>
              openNew({ type: "settings", state: { tab: "intelligence" } })
            }
          >
            <Trans>Choose an AI model</Trans>
          </Button>
        </div>
      )}
    </div>
  );
}

function VoicePromptPhrase() {
  const { t } = useLingui();
  const stored = useConfigValue("dictation_voice_prompt_phrase");
  const setStored = useSetSettingValue("dictation_voice_prompt_phrase");
  const form = useForm({
    defaultValues: { phrase: stored },
    onSubmit: ({ value }) => {
      const next = value.phrase.trim();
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
        name="phrase"
        validators={{
          onChange: ({ value }) => voicePromptPhraseProblem(value) ?? undefined,
        }}
      >
        {(field) => (
          <label className="flex flex-col gap-2 text-sm">
            <span>
              <Trans>Your rewrite phrase</Trans>
            </span>
            <span className="text-muted-foreground text-xs">
              <Trans>
                Leave it empty to use "rewrite this" and, in Portuguese,
                "reescreva isto" or "reescreve isso". Your own phrase replaces
                them.
              </Trans>
            </span>
            <Input
              value={field.state.value}
              placeholder={t`rewrite this`}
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

function ContextExclusions() {
  const { t } = useLingui();
  const stored = useConfigValue("dictation_context_exclusions");
  const setStored = useSetSettingValue("dictation_context_exclusions");
  const form = useForm({
    defaultValues: {
      apps: (stored?.apps ?? []).join("\n"),
      websites: (stored?.websites ?? []).join("\n"),
    },
    onSubmit: ({ value }) => {
      const next = JSON.stringify({
        apps: lines(value.apps),
        websites: lines(value.websites),
      });
      setStored(next);
    },
  });
  const save = () => void form.handleSubmit();

  return (
    <form
      className="flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        save();
      }}
    >
      <div>
        <h3 className="mb-1 text-sm font-medium">
          <Trans>Apps and websites dictation never reads</Trans>
        </h3>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Dictation reads the text around the cursor to fit what it types, and
            reads fields and windows for the options above. It never reads the
            apps and websites listed here.
          </Trans>
        </p>
      </div>
      {stored === null && (
        <p role="alert" className="text-destructive text-xs">
          <Trans>
            Your exclusions could not be read, so no window is read until you
            save them again.
          </Trans>
        </p>
      )}
      <form.Field name="apps">
        {(field) => (
          <label className="flex flex-col gap-2 text-sm">
            <span>
              <Trans>Never read these apps</Trans>
            </span>
            <Textarea
              value={field.state.value}
              placeholder={t`One app name or bundle ID per line`}
              onChange={(event) => field.handleChange(event.target.value)}
              onBlur={() => {
                field.handleBlur();
                save();
              }}
            />
          </label>
        )}
      </form.Field>
      <form.Field name="websites">
        {(field) => (
          <label className="flex flex-col gap-2 text-sm">
            <span>
              <Trans>Never read these websites</Trans>
            </span>
            <Textarea
              value={field.state.value}
              placeholder={t`One domain per line, like bank.example`}
              onChange={(event) => field.handleChange(event.target.value)}
              onBlur={() => {
                field.handleBlur();
                save();
              }}
            />
          </label>
        )}
      </form.Field>
    </form>
  );
}

function lines(value: string) {
  return value
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean)
    .slice(0, MAX_EXCLUSIONS);
}

function VoiceEditPreviewSetting() {
  const checked = useConfigValue("dictation_voice_edit_preview");
  const setChecked = useSetSettingValue("dictation_voice_edit_preview");
  return (
    <SettingSwitchRow
      id="voice-edit-preview"
      title={<Trans>Preview edits by voice</Trans>}
      description={
        <Trans>
          Show the edited text in a floating panel first. Dictate or type more
          changes, then choose Insert to write it over your selection.
          Experimental.
        </Trans>
      }
      checked={checked}
      onChange={setChecked}
    />
  );
}
