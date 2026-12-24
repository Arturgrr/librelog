import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useState } from "react";

import { PencilSimple, Plus, Trash } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import { Textarea } from "@anlg/ui/components/ui/textarea";

import { MAX_ABOUT_ME_LENGTH, MAX_ROLE_LENGTH } from "~/ai/about-me";
import {
  MAX_PROMPT_NAME_LENGTH,
  MAX_PROMPT_TEXT_LENGTH,
  normalizePromptName,
  type SavedPrompt,
  useSavedPrompts,
} from "~/chat/saved-prompts";
import { ChatSkills } from "~/settings/chat-skills";
import { openSettingsPage } from "~/settings/links";
import { McpServers } from "~/settings/mcp-servers";
import { WritingModelSetting } from "~/settings/model-select";
import { SettingsPage, SettingsSection } from "~/settings/page";
import { useSetSettingValue, useSetSettingValues } from "~/settings/queries";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { SettingToggle } from "~/settings/toggle";
import { isAppStoreBuild } from "~/shared/app-store";
import { useConfigValues } from "~/shared/config";
import { RowCard } from "~/shared/ui/page";
import { id } from "~/shared/utils";
import { ShortcutRow } from "~/shortcuts/row";

export function SettingsAssistant() {
  return (
    <SettingsPage title={<Trans>Assistant</Trans>}>
      <SettingsSection title={<Trans>Model</Trans>}>
        <WritingModelSetting
          feature="assistant"
          title={<Trans>Assistant model</Trans>}
          description={
            <Trans>
              Answers in the chat and by voice. It can be different from the one
              that writes summaries.
            </Trans>
          }
        />
        <SettingRow
          title={<Trans>Search by meaning</Trans>}
          description={
            <Trans>
              Finds meetings by what they were about, with a model on this
              computer.
            </Trans>
          }
          controlWidth="content"
        >
          {() => (
            <Button
              variant="outline"
              onClick={() => openSettingsPage("other-models")}
            >
              <Trans>Set up</Trans>
            </Button>
          )}
        </SettingRow>
      </SettingsSection>
      <SettingsSection title={<Trans>Changes to summaries</Trans>}>
        <SettingToggle
          setting="chat_review_summary_edits"
          id="chat-review-summary-edits"
          title={<Trans>Review changes first</Trans>}
          description={
            <Trans>
              See what the chat would change in a summary and accept it. When
              off, changes are made at once, highlighted in the note, and can be
              undone.
            </Trans>
          }
        />
      </SettingsSection>
      <VoiceChat />
      <AboutYou />
      <SavedPrompts />
      <ChatSkills />
      {/* The App Store sandbox can't start other programs. */}
      {isAppStoreBuild() ? null : <McpServers />}
    </SettingsPage>
  );
}

function AboutYou() {
  const { t } = useLingui();
  const stored = useConfigValues(["profile_role", "profile_about_me"] as const);
  const setValues = useSetSettingValues();
  const form = useForm({
    defaultValues: {
      role: stored.profile_role,
      aboutMe: stored.profile_about_me,
    },
    onSubmit: ({ value }) => {
      const role = value.role.trim();
      const aboutMe = value.aboutMe.trim();
      if (role !== stored.profile_role || aboutMe !== stored.profile_about_me) {
        setValues({ profile_role: role, profile_about_me: aboutMe });
      }
    },
  });
  const save = () => void form.handleSubmit();

  return (
    <section className="flex flex-col gap-4">
      <div>
        <h2 className="font-sans text-lg font-semibold">
          <Trans>About you</Trans>
        </h2>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Every summary and chat answer takes this into account, so they're
            written from your point of view. It's sent to your AI model with
            them.
          </Trans>
        </p>
      </div>
      <form.Field name="role">
        {(field) => (
          <SettingRow id="profile-role" title={<Trans>Your role</Trans>}>
            {(labelProps) => (
              <Input
                {...labelProps}
                className={SETTING_CONTROL_CLASS}
                value={field.state.value}
                maxLength={MAX_ROLE_LENGTH}
                placeholder={t`For example: Product manager`}
                onChange={(event) => field.handleChange(event.target.value)}
                onBlur={save}
              />
            )}
          </SettingRow>
        )}
      </form.Field>
      <form.Field name="aboutMe">
        {(field) => (
          <div className="flex flex-col gap-2" data-setting-id="about-me">
            <label className="text-sm font-medium" htmlFor="about-me">
              <Trans>About me</Trans>
            </label>
            <Textarea
              id="about-me"
              value={field.state.value}
              maxLength={MAX_ABOUT_ME_LENGTH}
              placeholder={t`For example: I lead the mobile team at Acme. In summaries, focus on decisions and on what I need to do.`}
              onChange={(event) => field.handleChange(event.target.value)}
              onBlur={save}
            />
            <span className="text-muted-foreground text-xs">
              {field.state.value.length} / {MAX_ABOUT_ME_LENGTH}
            </span>
          </div>
        )}
      </form.Field>
    </section>
  );
}

function VoiceChat() {
  return (
    <section className="flex flex-col gap-4">
      <div>
        <h2 className="font-sans text-lg font-semibold">
          <Trans>Voice chat</Trans>
        </h2>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Talk with the chat and hear its answers in this computer's own
            voice. Start it with the button beside the chat's microphone. Your
            transcription model turns what you say into text, and the audio
            isn't kept.
          </Trans>
        </p>
      </div>
      <RowCard>
        <ShortcutRow shortcut="voice_chat_shortcut" />
      </RowCard>
    </section>
  );
}

function SavedPrompts() {
  const prompts = useSavedPrompts();
  const setStored = useSetSettingValue("chat_saved_prompts");
  // The prompt being edited, or "new" for one being added.
  const [editing, setEditing] = useState<string | null>(null);
  const store = (next: SavedPrompt[]) => setStored(JSON.stringify(next));

  return (
    <section className="flex flex-col gap-4" data-setting-id="saved-prompts">
      <div>
        <h2 className="font-sans text-lg font-semibold">
          <Trans>Saved prompts</Trans>
        </h2>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Run one in the chat by typing / and its name, such as /tldr. They're
            kept on this computer.
          </Trans>
        </p>
      </div>
      <ul className="flex flex-col gap-2">
        {prompts.map((prompt) =>
          editing === prompt.id ? (
            <li key={prompt.id}>
              <PromptForm
                prompt={prompt}
                others={prompts.filter(({ id }) => id !== prompt.id)}
                onCancel={() => setEditing(null)}
                onSave={(saved) => {
                  store(
                    prompts.map((candidate) =>
                      candidate.id === saved.id ? saved : candidate,
                    ),
                  );
                  setEditing(null);
                }}
              />
            </li>
          ) : (
            <li
              key={prompt.id}
              className="border-border flex items-start gap-2 rounded-md border px-3 py-2"
            >
              <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="text-sm font-medium">/{prompt.name}</span>
                <span className="text-muted-foreground line-clamp-2 text-xs whitespace-pre-wrap">
                  {prompt.text}
                </span>
              </div>
              <PromptRowActions
                name={prompt.name}
                onEdit={() => setEditing(prompt.id)}
                onDelete={() =>
                  store(prompts.filter(({ id }) => id !== prompt.id))
                }
              />
            </li>
          ),
        )}
      </ul>
      {editing === "new" ? (
        <PromptForm
          others={prompts}
          onCancel={() => setEditing(null)}
          onSave={(saved) => {
            store([...prompts, saved]);
            setEditing(null);
          }}
        />
      ) : (
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="self-start"
          onClick={() => setEditing("new")}
        >
          <Plus className="size-3.5" aria-hidden="true" />
          <Trans>New prompt</Trans>
        </Button>
      )}
    </section>
  );
}

function PromptRowActions({
  name,
  onEdit,
  onDelete,
}: {
  name: string;
  onEdit: () => void;
  onDelete: () => void;
}) {
  const { t } = useLingui();
  return (
    <div className="flex shrink-0 gap-1">
      <Button
        type="button"
        variant="ghost"
        size="icon"
        className="size-7"
        aria-label={t`Edit /${name}`}
        onClick={onEdit}
      >
        <PencilSimple className="size-3.5" />
      </Button>
      <Button
        type="button"
        variant="ghost"
        size="icon"
        className="size-7"
        aria-label={t`Delete /${name}`}
        onClick={onDelete}
      >
        <Trash className="size-3.5" />
      </Button>
    </div>
  );
}

function PromptForm({
  prompt,
  others,
  onSave,
  onCancel,
}: {
  prompt?: SavedPrompt;
  others: SavedPrompt[];
  onSave: (prompt: SavedPrompt) => void;
  onCancel: () => void;
}) {
  const { t } = useLingui();
  const nameProblem = (value: string) => {
    const name = normalizePromptName(value);
    if (!name) return t`Give it a name.`;
    if (others.some((other) => normalizePromptName(other.name) === name))
      return t`Another prompt is named /${name}.`;
    return undefined;
  };
  const textProblem = (value: string) =>
    value.trim() ? undefined : t`Write the prompt.`;
  const form = useForm({
    defaultValues: { name: prompt?.name ?? "", text: prompt?.text ?? "" },
    onSubmit: ({ value }) =>
      onSave({
        id: prompt?.id ?? id(),
        name: normalizePromptName(value.name),
        text: value.text.trim(),
      }),
  });

  return (
    <form
      className="border-border flex flex-col gap-3 rounded-md border p-3"
      onSubmit={(event) => {
        event.preventDefault();
        event.stopPropagation();
        void form.handleSubmit();
      }}
    >
      <form.Field
        name="name"
        validators={{
          onChange: ({ value }) => nameProblem(value),
          onSubmit: ({ value }) => nameProblem(value),
        }}
      >
        {(field) => (
          <label className="flex flex-col gap-1">
            <span className="text-xs font-medium">
              <Trans>Name</Trans>
            </span>
            <div className="flex items-center gap-1">
              <span className="text-muted-foreground text-sm">/</span>
              <Input
                autoFocus
                value={field.state.value}
                maxLength={MAX_PROMPT_NAME_LENGTH}
                placeholder={t`tldr`}
                onChange={(event) => field.handleChange(event.target.value)}
                className="h-7"
              />
            </div>
            {field.state.meta.isTouched && field.state.meta.errors[0] ? (
              <span role="alert" className="text-danger text-xs">
                {field.state.meta.errors[0]}
              </span>
            ) : null}
          </label>
        )}
      </form.Field>
      <form.Field
        name="text"
        validators={{
          onChange: ({ value }) => textProblem(value),
          onSubmit: ({ value }) => textProblem(value),
        }}
      >
        {(field) => (
          <label className="flex flex-col gap-1">
            <span className="text-xs font-medium">
              <Trans>Prompt</Trans>
            </span>
            <Textarea
              value={field.state.value}
              maxLength={MAX_PROMPT_TEXT_LENGTH}
              placeholder={t`For example: Give me a TL;DR of this meeting in three bullet points.`}
              onChange={(event) => field.handleChange(event.target.value)}
            />
            {field.state.meta.isTouched && field.state.meta.errors[0] ? (
              <span role="alert" className="text-danger text-xs">
                {field.state.meta.errors[0]}
              </span>
            ) : null}
          </label>
        )}
      </form.Field>
      <form.Subscribe selector={(state) => state.canSubmit}>
        {(canSubmit) => (
          <div className="flex justify-end gap-2">
            <Button type="button" variant="ghost" size="sm" onClick={onCancel}>
              <Trans>Cancel</Trans>
            </Button>
            <Button type="submit" size="sm" disabled={!canSubmit}>
              <Trans>Save prompt</Trans>
            </Button>
          </div>
        )}
      </form.Subscribe>
    </form>
  );
}
