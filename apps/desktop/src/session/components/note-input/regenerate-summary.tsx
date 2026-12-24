import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useCallback, useState } from "react";

import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { Textarea } from "@anlg/ui/components/ui/textarea";
import { cn } from "@anlg/utils";

import { useEnhancedNoteActions } from "./enhanced-actions";
import type { TemplateSelection } from "./template-picker";

import { getEnhancerService, type LlmChoice } from "~/services/enhancer";
import { useSummaryFreshness } from "~/session/queries/summary-freshness";
import {
  setSessionSummaryLanguage,
  useSessionSummaryLanguage,
} from "~/session/summary-language";
import { useConfiguredLlmModels } from "~/settings/ai/llm/configured-models";
import { displayLlmModelId } from "~/settings/ai/shared/model-display";
import {
  CORE_TRANSCRIPTION_LANGUAGE_CODES,
  getBaseLanguageDisplayName,
} from "~/settings/general/language";

// Radix Select can't hold an empty value, so the configured model and the
// language from the settings have their own.
const CONFIGURED_MODEL = "configured";
const SETTINGS_LANGUAGE = "settings";
const MAX_INSTRUCTION_LENGTH = 500;

type RegenerateOptions = { instruction?: string; model?: LlmChoice };

/**
 * Regenerating a summary: at once, or through a dialog that takes a one-off
 * instruction and model, and that confirms first when the summary was edited.
 */
export function useRegenerateSummary({
  sessionId,
  enhancedNoteId,
  onSelectNote,
}: {
  sessionId: string;
  enhancedNoteId: string;
  onSelectNote?: (enhancedNoteId: string) => void;
}) {
  const actions = useEnhancedNoteActions({ sessionId, enhancedNoteId });
  const freshness = useSummaryFreshness(sessionId, enhancedNoteId);
  const summaryLanguage = useSessionSummaryLanguage(sessionId);
  // `template` is set when the dialog confirms switching templates.
  const [dialog, setDialog] = useState<{
    template: TemplateSelection | null;
  } | null>(null);
  const { isGenerating, onRegenerate } = actions;

  const applyTemplate = useCallback(
    (selection: TemplateSelection, options: RegenerateOptions = {}) => {
      const service = getEnhancerService();
      if (isGenerating || !service) return;

      onSelectNote?.(enhancedNoteId);
      void Promise.resolve(
        service.enhance(sessionId, {
          templateId: selection.templateId,
          targetNoteId: enhancedNoteId,
          templateTitle: selection.templateId ? selection.title : undefined,
          ...options,
        }),
      )
        .then((result) => {
          if (
            (result.type === "started" || result.type === "already_active") &&
            result.noteId !== enhancedNoteId
          ) {
            onSelectNote?.(result.noteId);
          }
        })
        .catch((error) => {
          console.error("[enhancer] failed to replace summary template", error);
        });
    },
    [enhancedNoteId, isGenerating, onSelectNote, sessionId],
  );

  const regenerate = useCallback(() => {
    if (freshness.edited) {
      setDialog({ template: null });
      return;
    }
    void onRegenerate(null);
  }, [freshness.edited, onRegenerate]);

  const selectTemplate = useCallback(
    (selection: TemplateSelection) => {
      if (freshness.edited) {
        setDialog({ template: selection });
        return;
      }
      applyTemplate(selection);
    },
    [applyTemplate, freshness.edited],
  );

  const regenerateWithOptions = useCallback(() => {
    setDialog({ template: null });
  }, []);

  return {
    ...actions,
    transcriptChanged: freshness.transcriptChanged,
    fallbackModel: freshness.fallbackModel,
    regenerate,
    regenerateWithOptions,
    selectTemplate,
    dialog: (
      <Dialog
        open={dialog !== null}
        onOpenChange={(open) => {
          if (!open) setDialog(null);
        }}
      >
        {dialog ? (
          <RegenerateSummaryForm
            edited={freshness.edited}
            language={summaryLanguage}
            onCancel={() => setDialog(null)}
            onSubmit={({ language, ...options }) => {
              const template = dialog.template;
              setDialog(null);
              void (
                language === summaryLanguage
                  ? Promise.resolve()
                  : setSessionSummaryLanguage(sessionId, language)
              )
                .catch((error) => {
                  console.error(
                    "[enhancer] failed to save the summary language",
                    error,
                  );
                })
                .then(() => {
                  if (template) applyTemplate(template, options);
                  else void onRegenerate(null, options);
                });
            }}
          />
        ) : null}
      </Dialog>
    ),
  };
}

function RegenerateSummaryForm({
  edited,
  language,
  onCancel,
  onSubmit,
}: {
  edited: boolean;
  language: string;
  onCancel: () => void;
  onSubmit: (options: RegenerateOptions & { language: string }) => void;
}) {
  const { t, i18n } = useLingui();
  const groups = useConfiguredLlmModels();
  const languages = [
    ...new Set([
      ...(language ? [language] : []),
      ...CORE_TRANSCRIPTION_LANGUAGE_CODES,
    ]),
  ];
  const form = useForm({
    defaultValues: {
      instruction: "",
      model: CONFIGURED_MODEL,
      language: language || SETTINGS_LANGUAGE,
    },
    onSubmit: ({ value }) => {
      const [provider, model] =
        value.model === CONFIGURED_MODEL
          ? []
          : (JSON.parse(value.model) as [string, string]);
      onSubmit({
        instruction: value.instruction.trim() || undefined,
        model: provider && model ? { provider, model } : undefined,
        language: value.language === SETTINGS_LANGUAGE ? "" : value.language,
      });
    },
  });

  return (
    <DialogContent className="max-w-md">
      <form
        className="flex min-w-0 flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          event.stopPropagation();
          void form.handleSubmit();
        }}
      >
        <div className="flex flex-col gap-1 pr-6">
          <DialogTitle className="text-base leading-normal font-semibold">
            <Trans>Regenerate summary</Trans>
          </DialogTitle>
          <DialogDescription
            role={edited ? "alert" : undefined}
            className={cn(["text-sm", edited && "text-danger"])}
          >
            {edited ? (
              <Trans>
                You edited this summary. Regenerating replaces it, and your
                edits will be lost.
              </Trans>
            ) : (
              <Trans>The new summary replaces this one.</Trans>
            )}
          </DialogDescription>
        </div>

        <form.Field name="instruction">
          {(field) => (
            <label className="flex flex-col gap-1.5">
              <span className="text-sm font-medium">
                <Trans>Instructions for this time</Trans>
              </span>
              <Textarea
                autoFocus
                value={field.state.value}
                maxLength={MAX_INSTRUCTION_LENGTH}
                placeholder={t`Optional. For example: shorter, or in Spanish`}
                onChange={(event) => field.handleChange(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && (event.metaKey || event.ctrlKey))
                    void form.handleSubmit();
                }}
              />
            </label>
          )}
        </form.Field>

        <form.Field name="model">
          {(field) => (
            <div className="flex flex-col gap-1.5">
              <span id="regenerate-model-label" className="text-sm font-medium">
                <Trans>Model</Trans>
              </span>
              <Select
                value={field.state.value}
                onValueChange={field.handleChange}
              >
                <SelectTrigger aria-labelledby="regenerate-model-label">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={CONFIGURED_MODEL}>
                    {t`Your AI model`}
                  </SelectItem>
                  {groups.map((group) => (
                    <SelectGroup key={group.provider.id}>
                      <SelectLabel>{group.label}</SelectLabel>
                      {group.shown.map((id) => (
                        <SelectItem
                          key={id}
                          value={JSON.stringify([group.provider.id, id])}
                        >
                          {displayLlmModelId(id)}
                        </SelectItem>
                      ))}
                    </SelectGroup>
                  ))}
                </SelectContent>
              </Select>
            </div>
          )}
        </form.Field>

        <form.Field name="language">
          {(field) => (
            <div className="flex flex-col gap-1.5">
              <span
                id="regenerate-language-label"
                className="text-sm font-medium"
              >
                <Trans>Language</Trans>
              </span>
              <Select
                value={field.state.value}
                onValueChange={field.handleChange}
              >
                <SelectTrigger aria-labelledby="regenerate-language-label">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={SETTINGS_LANGUAGE}>
                    {t`As in Settings`}
                  </SelectItem>
                  {languages.map((code) => (
                    <SelectItem key={code} value={code}>
                      {getBaseLanguageDisplayName(code, i18n.locale)}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <span className="text-muted-foreground text-xs">
                <Trans>Kept for this meeting's summaries.</Trans>
              </span>
            </div>
          )}
        </form.Field>

        <div className="flex justify-end gap-2">
          <Button type="button" variant="ghost" onClick={onCancel}>
            <Trans>Cancel</Trans>
          </Button>
          <Button type="submit" variant={edited ? "destructive" : "default"}>
            <Trans>Regenerate</Trans>
          </Button>
        </div>
      </form>
    </DialogContent>
  );
}
