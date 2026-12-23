import { Trans, useLingui } from "@lingui/react/macro";
import { type ReactNode, useCallback, useId, useState } from "react";

import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { useRegenerateTranscript } from "./actions";

import {
  CORE_TRANSCRIPTION_LANGUAGE_CODES,
  getBaseLanguageDisplayName,
} from "~/settings/general/language";
import { SearchableSelect } from "~/settings/general/searchable-select";
import { useConfigValues } from "~/shared/config";
import {
  GlassDialogCancelButton,
  GlassDialogContent,
} from "~/shared/ui/glass-dialog";
import { getTranscriptionLanguages } from "~/stt/capabilities";
import {
  targetKey,
  type TranscriptionChoice,
  useTranscriptionTargets,
} from "~/stt/transcription-targets";
import { useUploadFile } from "~/stt/useUploadFile";

/**
 * Picks the model and language one transcription of a recording uses,
 * without changing Settings.
 */
export function TranscribeOptionsDialog({
  sessionId,
  open,
  onOpenChange,
  title,
  description,
  confirmLabel,
  onConfirm,
}: {
  sessionId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: ReactNode;
  description: ReactNode;
  confirmLabel: ReactNode;
  onConfirm: (choice: TranscriptionChoice) => void;
}) {
  const { t, i18n } = useLingui();
  const [language, setLanguage] = useState("");
  const [selected, setSelected] = useState("");
  const { models, isLoading } = useTranscriptionTargets(
    language || undefined,
    sessionId,
  );
  const { ai_language, spoken_languages } = useConfigValues([
    "ai_language",
    "spoken_languages",
  ] as const);
  const languageLabelId = useId();
  const languageOptions = [
    { value: "", label: t`Your languages` },
    ...[
      ...new Set([
        ...getTranscriptionLanguages(ai_language, spoken_languages),
        ...CORE_TRANSCRIPTION_LANGUAGE_CODES,
      ]),
    ].map((code) => ({
      value: code,
      label: getBaseLanguageDisplayName(code, i18n.locale),
    })),
  ];
  const target = models.find((model) => targetKey(model) === selected);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <GlassDialogContent className="max-w-[420px]">
        <DialogHeader className="gap-1 text-left sm:text-left">
          <DialogTitle className="text-foreground text-[13px] leading-5 font-semibold tracking-normal">
            {title}
          </DialogTitle>
          <DialogDescription className="text-xs">
            {description}
          </DialogDescription>
        </DialogHeader>
        <div className="flex flex-col gap-3">
          <label className="flex flex-col gap-1 text-xs">
            <span className="text-muted-foreground">
              <Trans>Model to transcribe with</Trans>
            </span>
            <Select
              value={target ? selected : "settings"}
              onValueChange={(value) =>
                setSelected(value === "settings" ? "" : value)
              }
            >
              <SelectTrigger className="h-8">
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="settings">
                  <Trans>The model in Settings</Trans>
                </SelectItem>
                {models.map((model) => (
                  <SelectItem key={targetKey(model)} value={targetKey(model)}>
                    {model.label}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </label>
          <div className="flex flex-col gap-1 text-xs">
            <span id={languageLabelId} className="text-muted-foreground">
              <Trans>Language to transcribe in</Trans>
            </span>
            <SearchableSelect
              value={language}
              onChange={setLanguage}
              options={languageOptions}
              className="h-8"
              searchPlaceholder={t`Search languages`}
              aria-labelledby={languageLabelId}
            />
          </div>
          {!isLoading && language && models.length === 0 ? (
            <p className="text-muted-foreground text-xs">
              <Trans>
                No installed or selected transcription model supports this
                language.
              </Trans>
            </p>
          ) : null}
        </div>
        <DialogFooter>
          <GlassDialogCancelButton onClick={() => onOpenChange(false)}>
            <Trans>Cancel</Trans>
          </GlassDialogCancelButton>
          <Button
            size="sm"
            onClick={() => {
              onOpenChange(false);
              onConfirm({ target, language: language || undefined });
            }}
          >
            {confirmLabel}
          </Button>
        </DialogFooter>
      </GlassDialogContent>
    </Dialog>
  );
}

/**
 * Re-transcribing a note's recording and uploading audio to it, each after
 * picking the model and language for that run: the openers, and the dialog
 * to render.
 */
export function useTranscribeOptions(sessionId: string) {
  const { t } = useLingui();
  const regenerate = useRegenerateTranscript(sessionId);
  const { uploadAudio } = useUploadFile(sessionId);
  const [open, setOpen] = useState(false);
  const [mode, setMode] = useState<"retranscribe" | "upload">("retranscribe");
  const openRetranscribe = useCallback(() => {
    setMode("retranscribe");
    setOpen(true);
  }, []);
  const openUpload = useCallback(() => {
    setMode("upload");
    setOpen(true);
  }, []);

  return {
    openRetranscribe,
    openUpload,
    dialog: (
      <TranscribeOptionsDialog
        key={open ? mode : "closed"}
        sessionId={sessionId}
        open={open}
        onOpenChange={setOpen}
        title={mode === "upload" ? t`Upload audio` : t`Re-transcribe`}
        description={
          mode === "upload" ? (
            <Trans>
              Choose the model and language for this recording. Your settings
              stay as they are.
            </Trans>
          ) : (
            <Trans>
              Transcribe this recording again, with another model or language if
              you like. Your settings stay as they are.
            </Trans>
          )
        }
        confirmLabel={
          mode === "upload" ? <Trans>Choose file…</Trans> : t`Re-transcribe`
        }
        onConfirm={(choice) => {
          if (mode === "upload") uploadAudio(choice);
          else void regenerate(choice);
        }}
      />
    ),
  };
}
