import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useState } from "react";

import { commands as shortcutCommands } from "@anlg/plugin-shortcut";
import { Pencil, Plus, Trash } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@anlg/ui/components/ui/dropdown-menu";
import { Input } from "@anlg/ui/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { Textarea } from "@anlg/ui/components/ui/textarea";

import { CleanupModel } from "./dictation-cleanup";
import {
  ShortcutSettingRow,
  useShortcutsTakenFromActions,
} from "./dictation-shortcut-extra";

import { useActionShortcutsStatus } from "~/dictation/action-shortcuts";
import {
  type CleanupPrompt,
  cleanupPromptName,
  cleanupPromptTemplates,
  MAX_CLEANUP_PROMPT_LENGTH,
  MAX_CLEANUP_PROMPTS,
  useCleanupPrompts,
} from "~/dictation/cleanup-prompts";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { setSettingValue, setSettingValues } from "~/settings/queries";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

const NONE = "none";

const saveAll = (prompts: CleanupPrompt[]) =>
  setSettingValue("dictation_cleanup_prompts", JSON.stringify(prompts));

/**
 * Named prompts a dictation is rewritten with in place of cleanup. One is
 * active at a time, chosen here, by its shortcut or by a mode.
 */
export function DictationCleanupPromptSettings() {
  const { t } = useLingui();
  const prompts = useCleanupPrompts();
  const active = useConfigValue("dictation_cleanup_prompt");
  const cleanup = useConfigValue("dictation_cleanup");
  const [editing, setEditing] = useState<CleanupPrompt | null>(null);
  const chosen = prompts.some((prompt) => prompt.id === active) ? active : NONE;
  const add = (template: { name: string; prompt: string }) =>
    setEditing({ id: crypto.randomUUID(), shortcut: "", ...template });

  return (
    <div className="flex flex-col gap-3">
      <SettingRow
        id="cleanup-prompts"
        title={<Trans>Cleanup prompts</Trans>}
        description={
          <Trans>
            Your AI model rewrites each dictation as the active prompt says, in
            place of cleanup, even with Clean up with AI off. Switch prompts
            here, with a prompt's shortcut, even while you dictate, or give a
            mode its own. If the model is slow or fails, your words are typed as
            you said them.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select
            value={chosen}
            onValueChange={(value) =>
              void setSettingValues({
                dictation_cleanup_prompt: value === NONE ? "" : value,
              })
            }
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={NONE}>
                {t({ message: "None", context: "cleanup prompt" })}
              </SelectItem>
              {prompts.map((prompt) => (
                <SelectItem key={prompt.id} value={prompt.id}>
                  {cleanupPromptName(prompt)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      {prompts.length > 0 && (
        <ul className="flex flex-col gap-2">
          {prompts.map((prompt) => (
            <li
              key={prompt.id}
              className="border-border flex flex-col gap-3 rounded-lg border px-3 py-2"
            >
              <div className="flex items-center gap-2">
                <div className="min-w-0 flex-1">
                  <p className="truncate text-sm">
                    {cleanupPromptName(prompt)}
                  </p>
                  <p className="text-muted-foreground truncate text-xs">
                    {prompt.prompt.trim() || t`No prompt yet`}
                  </p>
                </div>
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label={t`Edit ${cleanupPromptName(prompt)}`}
                  onClick={() => setEditing(prompt)}
                >
                  <Pencil className="size-4" />
                </Button>
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label={t`Remove ${cleanupPromptName(prompt)}`}
                  onClick={() =>
                    void saveAll(
                      prompts.filter((entry) => entry.id !== prompt.id),
                    )
                  }
                >
                  <Trash className="size-4" />
                </Button>
              </div>
              <CleanupPromptShortcut prompt={prompt} prompts={prompts} />
            </li>
          ))}
        </ul>
      )}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            className="self-start"
            variant="outline"
            size="sm"
            disabled={prompts.length >= MAX_CLEANUP_PROMPTS}
          >
            <Plus className="size-4" />
            <Trans>Add prompt</Trans>
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start">
          <DropdownMenuItem onSelect={() => add({ name: "", prompt: "" })}>
            <Trans>Blank prompt</Trans>
          </DropdownMenuItem>
          {cleanupPromptTemplates().map((template) => (
            <DropdownMenuItem
              key={template.name}
              onSelect={() => add(template)}
            >
              {template.name}
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>
      {!cleanup && chosen !== NONE && <CleanupModel />}
      <Dialog
        open={editing !== null}
        onOpenChange={(open) => {
          if (!open) setEditing(null);
        }}
      >
        {editing && (
          <PromptEditor
            key={editing.id}
            prompt={editing}
            onSave={(next) => {
              const known = prompts.some((entry) => entry.id === next.id);
              void saveAll(
                known
                  ? prompts.map((entry) =>
                      entry.id === next.id ? next : entry,
                    )
                  : [...prompts, next],
              );
              setEditing(null);
            }}
            onCancel={() => setEditing(null)}
          />
        )}
      </Dialog>
    </div>
  );
}

function CleanupPromptShortcut({
  prompt,
  prompts,
}: {
  prompt: CleanupPrompt;
  prompts: CleanupPrompt[];
}) {
  const { t } = useLingui();
  const taken = useShortcutsTakenFromActions(prompt.shortcut);
  const status = useActionShortcutsStatus((state) => state.error);
  const name = cleanupPromptName(prompt);
  return (
    <ShortcutSettingRow
      title={<Trans>Shortcut</Trans>}
      description={
        <Trans>Makes {name} the active prompt, or turns it off.</Trans>
      }
      value={prompt.shortcut}
      emptyLabel={<Trans>Add shortcut</Trans>}
      captureLabel={t`New shortcut for ${name}`}
      validate={async (next) => {
        const result = await shortcutCommands.validateAction(next, taken);
        return result.status === "error"
          ? localizeExternalMessage(result.error)
          : null;
      }}
      save={(next) =>
        saveAll(
          prompts.map((entry) =>
            entry.id === prompt.id ? { ...entry, shortcut: next } : entry,
          ),
        )
      }
      reset={
        prompt.shortcut ? { label: <Trans>Remove</Trans>, value: "" } : null
      }
      status={prompt.shortcut ? status : null}
    />
  );
}

function PromptEditor({
  prompt,
  onSave,
  onCancel,
}: {
  prompt: CleanupPrompt;
  onSave: (prompt: CleanupPrompt) => void;
  onCancel: () => void;
}) {
  const { t } = useLingui();
  const form = useForm({
    defaultValues: { name: prompt.name, prompt: prompt.prompt },
    onSubmit: ({ value }) =>
      onSave({
        ...prompt,
        name: value.name.trim(),
        prompt: value.prompt.trim().slice(0, MAX_CLEANUP_PROMPT_LENGTH),
      }),
  });

  return (
    <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-lg">
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          event.stopPropagation();
          void form.handleSubmit();
        }}
      >
        <DialogHeader>
          <DialogTitle>
            <Trans>Cleanup prompt</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              Say what to do with each dictation, such as "Write this as an
              email". Your Dictionary and Writing style still apply.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        <form.Field name="name">
          {(field) => (
            <label className="flex flex-col gap-2 text-sm">
              <span>
                <Trans>Name</Trans>
              </span>
              <Input
                value={field.state.value}
                placeholder={t`Email`}
                onChange={(event) => field.handleChange(event.target.value)}
              />
            </label>
          )}
        </form.Field>
        <form.Field name="prompt">
          {(field) => (
            <label className="flex flex-col gap-2 text-sm">
              <span>
                <Trans>Prompt</Trans>
              </span>
              <Textarea
                className="min-h-32"
                value={field.state.value}
                maxLength={MAX_CLEANUP_PROMPT_LENGTH}
                placeholder={t`What your AI model does with each dictation`}
                onChange={(event) => field.handleChange(event.target.value)}
              />
              <span className="text-muted-foreground text-xs">
                <Trans>
                  Write <code>{"{{vocabulary}}"}</code> where your Dictionary's
                  terms should go. Without it, they are listed after your
                  prompt.
                </Trans>
              </span>
            </label>
          )}
        </form.Field>
        <DialogFooter>
          <Button type="button" variant="outline" onClick={onCancel}>
            <Trans>Cancel</Trans>
          </Button>
          <Button type="submit">
            <Trans>Save</Trans>
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  );
}
