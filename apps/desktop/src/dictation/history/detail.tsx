import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { convertFileSrc } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useId, useState } from "react";

import { commands as dictation } from "@anlg/plugin-dictation";
import {
  ArrowClockwise,
  ArrowCounterClockwise,
  Check,
  CircleNotch,
  Copy,
  NotePencil,
  PushPin,
  Trash,
  Warning,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import { saveVoiceMemo } from "../memo";
import { CleanUpAgain, CompareVersions } from "./compare";
import { useRetranscribe, useRetranscriptionModels } from "./queries";
import {
  type DictationEntry,
  isFailedDictation,
  restoreDictationVersion,
  setDictationPinned,
} from "./store";

import {
  addItemFolder,
  removeItemFolder,
  useItemFolders,
} from "~/folders/membership";
import { FolderPills } from "~/folders/picker";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { displayModelLabel } from "~/settings/ai/stt/shared";
import {
  CORE_TRANSCRIPTION_LANGUAGE_CODES,
  getBaseLanguageDisplayName,
} from "~/settings/general/language";
import { SearchableSelect } from "~/settings/general/searchable-select";
import { useConfigValue, useConfigValues } from "~/shared/config";
import { IconButton } from "~/shared/ui/icon-button";
import { Notice, Page, PageHeader } from "~/shared/ui/page";
import { Segments } from "~/shared/ui/segments";
import { useTabs } from "~/store/zustand/tabs";
import { getTranscriptionLanguages } from "~/stt/capabilities";

function formatTime(format: Intl.DateTimeFormat, value: string) {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : format.format(date);
}

function formatMs(ms: number) {
  return ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`;
}

function KeptAudio({ fileName }: { fileName: string }) {
  const { t } = useLingui();
  const source = useQuery({
    queryKey: ["dictation-history-audio", fileName],
    queryFn: async () => {
      const path = await dictation.historyAudioPath(fileName);
      if (path.status === "error") throw new Error(path.error);
      return convertFileSrc(path.data);
    },
    staleTime: Number.POSITIVE_INFINITY,
  });
  const [unplayable, setUnplayable] = useState(false);

  if (source.isError || unplayable) {
    return (
      <p className="text-muted-foreground text-xs">
        <Trans>The audio of this dictation is no longer available.</Trans>
      </p>
    );
  }
  if (!source.data) return null;
  return (
    <audio
      controls
      preload="metadata"
      src={source.data}
      aria-label={t`Dictation audio`}
      className="h-8 w-full max-w-md"
      onError={() => setUnplayable(true)}
    />
  );
}

/** Puts the kept recording on the clipboard as a file, to paste into another app. */
function CopyAudio({ fileName }: { fileName: string }) {
  const copy = useMutation({
    mutationFn: async () => {
      const copied = await dictation.copyHistoryAudio(fileName);
      if (copied.status === "error") throw new Error(copied.error);
    },
  });

  return (
    <div className="flex flex-col gap-1">
      <Button
        variant="outline"
        size="sm"
        className="self-start"
        disabled={copy.isPending}
        onClick={() => copy.mutate()}
      >
        {copy.isSuccess ? (
          <Check className="size-3.5" aria-hidden="true" />
        ) : (
          <Copy className="size-3.5" aria-hidden="true" />
        )}
        {copy.isSuccess ? (
          <Trans>Audio copied</Trans>
        ) : (
          <Trans>Copy audio</Trans>
        )}
      </Button>
      {copy.isError && (
        <p role="alert" className="text-destructive text-xs">
          <Trans>Could not copy the audio of this dictation.</Trans>
        </p>
      )}
    </div>
  );
}

/** Transcribes a failed dictation again with the selected model, then hands its text on. */
function RetryFailed({
  entry,
  onRecovered,
}: {
  entry: DictationEntry;
  onRecovered: (text: string) => void;
}) {
  const { t } = useLingui();
  const { models, isLoading } = useRetranscriptionModels();
  const retranscribe = useRetranscribe();
  const [model] = models;

  return (
    <div className="flex flex-col items-end gap-1">
      <Button
        variant="outline"
        size="sm"
        disabled={!model || retranscribe.isPending}
        title={
          !model && !isLoading
            ? t`No installed or selected transcription model supports your languages.`
            : undefined
        }
        onClick={() =>
          model &&
          retranscribe.mutate(
            { entry, model },
            { onSuccess: (text) => onRecovered(text) },
          )
        }
      >
        {retranscribe.isPending ? (
          <CircleNotch className="size-3.5 animate-spin" aria-hidden="true" />
        ) : (
          <ArrowClockwise className="size-3.5" aria-hidden="true" />
        )}
        <Trans>Retry</Trans>
      </Button>
      {retranscribe.isError && (
        <p role="alert" className="text-destructive max-w-48 text-xs">
          {localizeExternalMessage(retranscribe.error.message)}
        </p>
      )}
    </div>
  );
}

function TranscribeAgain({ entry }: { entry: DictationEntry }) {
  const { t, i18n } = useLingui();
  const [language, setLanguage] = useState("");
  const { models, isLoading } = useRetranscriptionModels(language || undefined);
  const retranscribe = useRetranscribe();
  const { ai_language, spoken_languages } = useConfigValues([
    "ai_language",
    "spoken_languages",
  ] as const);
  const languages = [
    ...new Set([
      ...getTranscriptionLanguages(ai_language, spoken_languages),
      ...CORE_TRANSCRIPTION_LANGUAGE_CODES,
    ]),
  ];
  const languageLabelId = useId();
  const languageOptions = [
    { value: "", label: t`Your languages` },
    ...languages.map((code) => ({
      value: code,
      label: getBaseLanguageDisplayName(code, i18n.locale),
    })),
  ];
  const [selected, setSelected] = useState<string | null>(null);
  const key = (model: { provider: string; model: string }) =>
    `${model.provider}:${model.model}`;
  const choice =
    models.find((model) => key(model) === selected) ??
    models.find((model) => model.model !== entry.model) ??
    models[0];

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <Select
          value={choice ? key(choice) : ""}
          onValueChange={setSelected}
          disabled={!choice || retranscribe.isPending}
        >
          <SelectTrigger
            className="h-7 w-56 max-w-full"
            aria-label={t`Model to transcribe with`}
          >
            <SelectValue
              placeholder={isLoading ? t`Checking models…` : t`No model`}
            />
          </SelectTrigger>
          <SelectContent>
            {models.map((model) => (
              <SelectItem key={key(model)} value={key(model)}>
                {model.label}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <SearchableSelect
          value={language}
          onChange={setLanguage}
          options={languageOptions}
          className="h-7 w-44 max-w-full"
          searchPlaceholder={t`Search languages`}
          aria-labelledby={languageLabelId}
        />
        <span id={languageLabelId} className="sr-only">
          <Trans>Language to transcribe in</Trans>
        </span>
        <Button
          variant="outline"
          size="sm"
          disabled={!choice || retranscribe.isPending}
          onClick={() =>
            choice &&
            retranscribe.mutate({
              entry,
              model: choice,
              language: language || undefined,
            })
          }
        >
          {retranscribe.isPending ? (
            <CircleNotch className="size-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <ArrowClockwise className="size-3.5" aria-hidden="true" />
          )}
          <Trans>Transcribe again</Trans>
        </Button>
      </div>
      {retranscribe.isError ? (
        <p role="alert" className="text-destructive text-xs">
          {localizeExternalMessage(retranscribe.error.message)}
        </p>
      ) : !isLoading && models.length === 0 ? (
        <p className="text-muted-foreground text-xs">
          {language ? (
            <Trans>
              No installed or selected transcription model supports this
              language.
            </Trans>
          ) : (
            <Trans>
              No installed or selected transcription model supports your
              languages. Choose one in Settings, Transcription.
            </Trans>
          )}
        </p>
      ) : null}
    </div>
  );
}

function Versions({
  entry,
  formatDate,
}: {
  entry: DictationEntry;
  formatDate: Intl.DateTimeFormat;
}) {
  const { t } = useLingui();
  const restore = useMutation({
    mutationFn: (index: number) => restoreDictationVersion(entry.id, index),
  });

  return (
    <div className="flex flex-col gap-2">
      <h4 className="text-xs font-medium">
        <Trans>Earlier versions</Trans>
      </h4>
      <ol className="flex flex-col gap-2">
        {entry.versions.map((version, index) => (
          <li
            key={`${version.createdAt}:${index}`}
            className="bg-muted/40 flex items-start gap-2 rounded-md p-2"
          >
            <div className="flex min-w-0 flex-1 flex-col gap-1">
              <span className="text-muted-foreground flex flex-wrap gap-x-3 text-xs">
                <span>
                  {version.model
                    ? displayModelLabel(version.model)
                    : t`Unknown model`}
                </span>
                <time dateTime={version.createdAt}>
                  {formatTime(formatDate, version.createdAt)}
                </time>
              </span>
              <p className="text-sm break-words whitespace-pre-wrap">
                {version.finalText}
              </p>
            </div>
            <Button
              variant="ghost"
              size="sm"
              disabled={restore.isPending}
              onClick={() => restore.mutate(index)}
            >
              <ArrowCounterClockwise className="size-3.5" aria-hidden="true" />
              <Trans>Restore</Trans>
            </Button>
          </li>
        ))}
      </ol>
      {restore.isError && (
        <p role="alert" className="text-destructive text-xs">
          {restore.error.message}
        </p>
      )}
    </div>
  );
}

/** One dictation, with everything that can be done to it again. */
export function DictationDetail({
  entry,
  onDelete,
}: {
  entry: DictationEntry;
  onDelete: () => void;
}) {
  const { t, i18n } = useLingui();
  const [version, setVersion] = useState<"final" | "raw">("final");
  const showFolders = useConfigValue("tag_captures_and_dictations");
  const folders = useItemFolders("dictation").get(entry.id) ?? [];
  const copy = useMutation({
    mutationFn: (text: string) => writeText(text),
    onSuccess: () => toast.success(t`Dictation copied`),
    onError: () =>
      toast.error(t`Could not copy the dictation. Select the text to copy it.`),
  });
  const pin = useMutation({
    mutationFn: () => setDictationPinned(entry.id, !entry.pinned),
  });
  const saveAsNote = useMutation({
    mutationFn: () => saveVoiceMemo(entry.finalText || entry.rawText),
    onSuccess: (id) => useTabs.getState().openNew({ type: "sessions", id }),
    onError: () => toast.error(t`Could not create the note.`),
  });
  const failed = isFailedDictation(entry);
  const formatDate = new Intl.DateTimeFormat(i18n.locale, {
    dateStyle: "medium",
    timeStyle: "short",
    hour12: !useConfigValue("use_24_hour_time"),
  });
  const text = entry.finalText || entry.rawText;
  const hasVersions = !!entry.finalText && entry.finalText !== entry.rawText;
  const details = [
    formatTime(formatDate, entry.createdAt),
    entry.model && displayModelLabel(entry.model),
    entry.raw && t`Without processing`,
    entry.transcribeMs !== null &&
      t`Transcribed in ${formatMs(entry.transcribeMs)}`,
    entry.refineMs !== null && t`Processed in ${formatMs(entry.refineMs)}`,
    !entry.inserted && !failed && t`Not inserted`,
  ].filter(Boolean);

  return (
    <Page>
      <PageHeader
        title={entry.targetAppName ?? t`Unknown app`}
        description={details.join(" · ")}
      >
        {failed ? null : (
          <Button
            variant="outline"
            disabled={copy.isPending}
            onClick={() =>
              copy.mutate(version === "raw" ? entry.rawText : text)
            }
          >
            <Copy size={14} aria-hidden />
            <Trans>Copy</Trans>
          </Button>
        )}
        <IconButton
          label={entry.pinned ? t`Unpin dictation` : t`Pin dictation`}
          pressed={entry.pinned}
          disabled={pin.isPending}
          onClick={() => pin.mutate()}
        >
          <PushPin size={15} className={cn([entry.pinned && "fill-current"])} />
        </IconButton>
        <IconButton label={t`Delete dictation`} onClick={onDelete}>
          <Trash size={15} />
        </IconButton>
      </PageHeader>
      {showFolders ? (
        <FolderPills
          label={t`Folders of the dictation`}
          folders={folders}
          onAdd={(path) => void addItemFolder("dictation", entry.id, path)}
          onRemove={(path) =>
            void removeItemFolder("dictation", entry.id, path)
          }
        />
      ) : null}
      {failed ? (
        <Notice
          danger
          icon={Warning}
          action={
            <RetryFailed
              entry={entry}
              onRecovered={(recovered) => copy.mutate(recovered)}
            />
          }
        >
          {entry.cancelled ? (
            <Trans>
              You cancelled this dictation. Transcribe it within 24 hours,
              before it is deleted.
            </Trans>
          ) : (
            <Trans>
              This dictation could not be transcribed. Retry it within 24 hours,
              before it is deleted.
            </Trans>
          )}
        </Notice>
      ) : (
        <>
          {hasVersions ? (
            <Segments
              label={t`Version`}
              items={[
                { value: "final", label: t`Final text` },
                { value: "raw", label: t`As it was heard` },
              ]}
              value={version}
              onChange={setVersion}
            />
          ) : null}
          <p className="text-sm leading-relaxed break-words whitespace-pre-wrap select-text">
            {hasVersions && version === "raw" ? entry.rawText : text}
          </p>
        </>
      )}
      {entry.audioPath ? <KeptAudio fileName={entry.audioPath} /> : null}
      <div className="flex flex-wrap items-start gap-2">
        {failed ? null : (
          <Button
            variant="outline"
            size="sm"
            disabled={saveAsNote.isPending}
            onClick={() => saveAsNote.mutate()}
          >
            <NotePencil className="size-3.5" aria-hidden />
            <Trans>Save as note</Trans>
          </Button>
        )}
        {entry.audioPath ? <CopyAudio fileName={entry.audioPath} /> : null}
      </div>
      {failed ? null : <CompareVersions entry={entry} />}
      {failed ? null : <CleanUpAgain entry={entry} />}
      {entry.audioPath ? <TranscribeAgain entry={entry} /> : null}
      {entry.versions.length ? (
        <Versions entry={entry} formatDate={formatDate} />
      ) : null}
    </Page>
  );
}
