import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import {
  commands as dictationCommands,
  type DictationStyle,
} from "@anlg/plugin-dictation";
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
import { Input } from "@anlg/ui/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { Textarea } from "@anlg/ui/components/ui/textarea";

import { useLiveQuery } from "~/db";
import {
  cleanupPromptName,
  NO_CLEANUP_PROMPT,
  useCleanupPrompts,
} from "~/dictation/cleanup-prompts";
import {
  type DictationMode,
  MAX_MODE_ENTRIES,
  MAX_MODES,
  useDictationModes,
} from "~/dictation/modes";
import { parseDictationPresets, presetLabel } from "~/dictation/presets";
import { DICTATION_STYLES, MAX_CLEANUP_INSTRUCTIONS } from "~/dictation/refine";
import { setSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";

const KEEP = "keep";

export function DictationModeSettings() {
  const { t } = useLingui();
  const modes = useDictationModes();
  const [editing, setEditing] = useState<DictationMode | null>(null);
  const save = (next: DictationMode[]) =>
    void setSettingValue("dictation_modes", JSON.stringify(next));

  return (
    <div className="flex flex-col gap-3">
      <div>
        <h3 className="mb-1 text-sm font-medium">
          <Trans>Modes for apps and websites</Trans>
        </h3>
        <p className="text-muted-foreground text-xs">
          <Trans>
            A mode changes how dictation is processed in the apps and websites
            it lists: its own cleanup instructions, style and speech model. A
            website it lists wins over an app, and anywhere else your settings
            above apply. To tell the website, Librelog reads the address of the
            page in front, on this computer only, and only in a browser whose
            private windows it can tell apart: Firefox, and Chrome, Chromium and
            Edge on Windows and Linux. In other browsers, a mode for the browser
            app applies.
          </Trans>
        </p>
      </div>
      {modes.length > 0 && (
        <ul className="flex flex-col gap-2">
          {modes.map((mode) => (
            <li
              key={mode.id}
              className="border-border flex items-center gap-2 rounded-lg border px-3 py-2"
            >
              <div className="min-w-0 flex-1">
                <p className="truncate text-sm">
                  {mode.name.trim() || t`Untitled mode`}
                </p>
                <p className="text-muted-foreground truncate text-xs">
                  {[...mode.apps, ...mode.websites].join(", ") ||
                    t`No apps or websites yet`}
                </p>
              </div>
              <Button
                variant="ghost"
                size="icon"
                aria-label={t`Edit ${mode.name}`}
                onClick={() => setEditing(mode)}
              >
                <Pencil className="size-4" />
              </Button>
              <Button
                variant="ghost"
                size="icon"
                aria-label={t`Remove ${mode.name}`}
                onClick={() =>
                  save(modes.filter((entry) => entry.id !== mode.id))
                }
              >
                <Trash className="size-4" />
              </Button>
            </li>
          ))}
        </ul>
      )}
      <Button
        className="self-start"
        variant="outline"
        size="sm"
        disabled={modes.length >= MAX_MODES}
        onClick={() =>
          setEditing({
            id: crypto.randomUUID(),
            name: "",
            apps: [],
            websites: [],
            cleanup: null,
            instructions: "",
            style: null,
            voicePrompt: null,
            presetId: null,
            promptId: null,
            codeCommands: null,
          })
        }
      >
        <Plus className="size-4" />
        <Trans>Add mode</Trans>
      </Button>
      <Dialog
        open={editing !== null}
        onOpenChange={(open) => {
          if (!open) setEditing(null);
        }}
      >
        {editing && (
          <ModeEditor
            key={editing.id}
            mode={editing}
            onSave={(mode) => {
              const known = modes.some((entry) => entry.id === mode.id);
              save(
                known
                  ? modes.map((entry) => (entry.id === mode.id ? mode : entry))
                  : [...modes, mode],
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

const toChoice = (value: boolean | null) =>
  value === null ? KEEP : value ? "on" : "off";
const fromChoice = (value: string) => (value === KEEP ? null : value === "on");

function ModeEditor({
  mode,
  onSave,
  onCancel,
}: {
  mode: DictationMode;
  onSave: (mode: DictationMode) => void;
  onCancel: () => void;
}) {
  const { t } = useLingui();
  const presets = parseDictationPresets(useConfigValue("dictation_presets"));
  const prompts = useCleanupPrompts();
  const styleLabels: Record<DictationStyle, string> = {
    literal: t`Literal`,
    polished: t`Polished`,
    casual: t`Casual`,
    notes: t`Notes`,
  };
  const form = useForm({
    defaultValues: {
      name: mode.name,
      apps: mode.apps.join("\n"),
      websites: mode.websites.join("\n"),
      cleanup: toChoice(mode.cleanup),
      instructions: mode.instructions,
      style: mode.style ?? KEEP,
      voicePrompt: toChoice(mode.voicePrompt),
      presetId: mode.presetId ?? KEEP,
      promptId: mode.promptId ?? KEEP,
      codeCommands: toChoice(mode.codeCommands),
      trigger: mode.trigger ?? "",
    },
    onSubmit: ({ value }) =>
      onSave({
        id: mode.id,
        name: value.name.trim(),
        apps: lines(value.apps),
        websites: lines(value.websites),
        cleanup: fromChoice(value.cleanup),
        instructions: value.instructions.slice(0, MAX_CLEANUP_INSTRUCTIONS),
        style: DICTATION_STYLES.find((style) => style === value.style) ?? null,
        voicePrompt: fromChoice(value.voicePrompt),
        presetId: value.presetId === KEEP ? null : value.presetId,
        promptId: value.promptId === KEEP ? null : value.promptId,
        codeCommands: fromChoice(value.codeCommands),
        trigger: value.trigger.trim(),
      }),
  });
  const choices = [
    { value: KEEP, label: t`As in your settings` },
    { value: "on", label: t`On` },
    { value: "off", label: t`Off` },
  ];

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
            <Trans>Dictation mode</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              Anything left as in your settings keeps what you chose for
              dictation.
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
                placeholder={t`Chat`}
                onChange={(event) => field.handleChange(event.target.value)}
              />
            </label>
          )}
        </form.Field>
        <form.Field name="trigger">
          {(field) => (
            <label className="flex flex-col gap-2 text-sm">
              <span>
                <Trans>Spoken word</Trans>
              </span>
              <span className="text-muted-foreground text-xs">
                <Trans>
                  With "Choose a mode by voice" on, starting a dictation with
                  this word uses this mode for it, in any app.
                </Trans>
              </span>
              <Input
                value={field.state.value}
                placeholder={t`email`}
                onChange={(event) => field.handleChange(event.target.value)}
              />
            </label>
          )}
        </form.Field>
        <form.Field name="apps">
          {(field) => (
            <div className="flex flex-col gap-2 text-sm">
              <label className="flex flex-col gap-2">
                <span>
                  <Trans>Apps</Trans>
                </span>
                <Textarea
                  value={field.state.value}
                  placeholder={t`One app name or bundle ID per line`}
                  onChange={(event) => field.handleChange(event.target.value)}
                />
              </label>
              <AppPicker
                onPick={(app) => {
                  const listed = lines(field.state.value);
                  if (
                    !listed.some(
                      (entry) => entry.toLowerCase() === app.toLowerCase(),
                    )
                  )
                    field.handleChange([...listed, app].join("\n"));
                }}
              />
            </div>
          )}
        </form.Field>
        <form.Field name="websites">
          {(field) => (
            <label className="flex flex-col gap-2 text-sm">
              <span>
                <Trans>Websites</Trans>
              </span>
              <Textarea
                value={field.state.value}
                placeholder={t`One domain per line, like mail.google.com`}
                onChange={(event) => field.handleChange(event.target.value)}
              />
            </label>
          )}
        </form.Field>
        <form.Field name="cleanup">
          {(field) => (
            <ChoiceRow
              label={t`Clean up with AI`}
              value={field.state.value}
              options={choices}
              onChange={field.handleChange}
            />
          )}
        </form.Field>
        <form.Field name="instructions">
          {(field) => (
            <label className="flex flex-col gap-2 text-sm">
              <span>
                <Trans>Cleanup instructions</Trans>
              </span>
              <Textarea
                value={field.state.value}
                maxLength={MAX_CLEANUP_INSTRUCTIONS}
                placeholder={t`Empty keeps your own instructions`}
                onChange={(event) => field.handleChange(event.target.value)}
              />
            </label>
          )}
        </form.Field>
        <form.Field name="style">
          {(field) => (
            <ChoiceRow
              label={t`Writing style`}
              value={field.state.value}
              options={[
                choices[0],
                ...DICTATION_STYLES.map((style) => ({
                  value: style,
                  label: styleLabels[style],
                })),
              ]}
              onChange={field.handleChange}
            />
          )}
        </form.Field>
        <form.Field name="voicePrompt">
          {(field) => (
            <ChoiceRow
              label={t`Rewrite by voice`}
              value={field.state.value}
              options={choices}
              onChange={field.handleChange}
            />
          )}
        </form.Field>
        <form.Field name="promptId">
          {(field) => (
            <ChoiceRow
              label={t`Cleanup prompt`}
              value={field.state.value}
              options={[
                choices[0],
                { value: NO_CLEANUP_PROMPT, label: t`None` },
                ...prompts.map((prompt) => ({
                  value: prompt.id,
                  label: cleanupPromptName(prompt),
                })),
              ]}
              onChange={field.handleChange}
            />
          )}
        </form.Field>
        <form.Field name="codeCommands">
          {(field) => (
            <ChoiceRow
              label={t`Slash commands and file mentions`}
              value={field.state.value}
              options={choices}
              onChange={field.handleChange}
            />
          )}
        </form.Field>
        <form.Field name="presetId">
          {(field) => (
            <div className="flex flex-col gap-2">
              <ChoiceRow
                label={t`Language and speech model`}
                value={field.state.value}
                options={[
                  { value: KEEP, label: t`The ones in use` },
                  ...presets.map((preset) => ({
                    value: preset.id,
                    label: presetLabel(preset),
                  })),
                ]}
                onChange={field.handleChange}
              />
              <p className="text-muted-foreground text-xs">
                {presets.length === 0 ? (
                  <Trans>
                    Add a dictation preset above to give this mode its own
                    language and speech model.
                  </Trans>
                ) : (
                  <Trans>
                    Switched to when you start dictating here, and back to the
                    one you had when you dictate where no mode sets one. Not
                    while an earlier dictation is still being transcribed or a
                    meeting records.
                  </Trans>
                )}
              </p>
            </div>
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

function ChoiceRow({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: string;
  options: { value: string; label: string }[];
  onChange: (value: string) => void;
}) {
  return (
    <div className="flex items-center justify-between gap-4 text-sm">
      <span>{label}</span>
      <Select value={value} onValueChange={onChange}>
        <SelectTrigger className="h-8 w-56" aria-label={label}>
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {options.map((option) => (
            <SelectItem key={option.value} value={option.value}>
              {option.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
}

/** Running apps first, then the ones you dictated into lately. */
function AppPicker({ onPick }: { onPick: (app: string) => void }) {
  const { t } = useLingui();
  const running = useQuery({
    queryKey: ["dictation", "running-apps"],
    queryFn: () => dictationCommands.runningApps(),
    staleTime: 5_000,
  });
  const { data: recent } = useLiveQuery<{ target_app_name: string }, string[]>({
    sql: `SELECT target_app_name FROM dictation_history
      WHERE target_app_name IS NOT NULL AND target_app_name <> ''
      GROUP BY target_app_name
      ORDER BY MAX(created_at) DESC
      LIMIT 12`,
    params: [],
    mapRows: (rows) => rows.map((row) => row.target_app_name),
  });
  const names = [
    ...new Set([
      ...(running.data ?? []).map((app) => app.name),
      ...(recent ?? []),
    ]),
  ];
  if (names.length === 0) return null;
  return (
    <Select value="" onValueChange={onPick}>
      <SelectTrigger className="h-8 w-56" aria-label={t`Add an app`}>
        <SelectValue placeholder={t`Add an open or recent app`} />
      </SelectTrigger>
      <SelectContent>
        {names.map((name) => (
          <SelectItem key={name} value={name}>
            {name}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}

function lines(value: string) {
  return [
    ...new Set(
      value
        .split("\n")
        .map((line) => line.trim())
        .filter(Boolean),
    ),
  ].slice(0, MAX_MODE_ENTRIES);
}
