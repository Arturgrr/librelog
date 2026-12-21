import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { convertFileSrc } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useId, useState } from "react";
import { useDebounceValue } from "usehooks-ts";

import { commands as dictation } from "@anlg/plugin-dictation";
import {
  ArrowClockwise,
  ArrowCounterClockwise,
  Check,
  CircleNotch,
  Copy,
  MagnifyingGlass,
  PushPin,
  Trash,
  Warning,
  X,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Checkbox } from "@anlg/ui/components/ui/checkbox";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { cn } from "@anlg/utils";

import { AnnotationItem } from "./annotation-item";
import { DictationAudioLimits } from "./audio-limits";
import { CleanUpAgain, CompareVersions } from "./compare";
import {
  useDictationHistory,
  useRetranscribe,
  useRetranscriptionModels,
} from "./queries";
import {
  EMPTY_SELECTION,
  joinedDictationText,
  selectDictation,
} from "./selection";
import {
  clearDictations,
  deleteDictations,
  type DictationEntry,
  DICTATION_HISTORY_RETENTIONS,
  type DictationHistoryRetention,
  isFailedDictation,
  normalizeRetention,
  restoreDictationVersion,
  setDictationPinned,
} from "./store";
import {
  type HistoryFilter,
  mergeHistory,
  useAnnotationHistory,
} from "./unified";

import { localizeExternalMessage } from "~/i18n/external-messages";
import { displayModelLabel } from "~/settings/ai/stt/shared";
import { AppList } from "~/settings/dictation-insertion";
import {
  CORE_TRANSCRIPTION_LANGUAGE_CODES,
  getBaseLanguageDisplayName,
} from "~/settings/general/language";
import { SearchableSelect } from "~/settings/general/searchable-select";
import { SettingsPageTitle } from "~/settings/page-title";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { DictationStatsStrip } from "~/settings/stats/dictation-section";
import { useConfigValue, useConfigValues } from "~/shared/config";
import { DestructiveConfirmationDialog } from "~/shared/ui/destructive-confirmation-dialog";
import { getTranscriptionLanguages } from "~/stt/capabilities";

const PAGE_SIZE = 50;

function formatTime(format: Intl.DateTimeFormat, value: string) {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : format.format(date);
}

export function SettingsDictationHistory() {
  const retention = normalizeRetention(
    useConfigValue("dictation_history_retention"),
  );
  const setRetention = useSetSettingValue("dictation_history_retention");
  const keepAudio = useConfigValue("dictation_history_keep_audio");
  const setKeepAudio = useSetSettingValue("dictation_history_keep_audio");
  const keepCancelled = useConfigValue("dictation_history_keep_cancelled");
  const setKeepCancelled = useSetSettingValue(
    "dictation_history_keep_cancelled",
  );

  return (
    <div className="flex flex-col gap-8">
      <SettingsPageTitle title={<Trans>Dictation history</Trans>} />
      <div className="flex flex-col gap-6">
        <p className="text-muted-foreground text-sm">
          <Trans>
            Each dictation is saved on this computer with its date, the app it
            went to, the model that transcribed it, and its text. Your history
            never leaves this computer.
          </Trans>
        </p>
        <p className="text-muted-foreground text-sm">
          <Trans>
            A dictation that could not be transcribed is kept with its audio for
            24 hours, so you can retry it.
          </Trans>
        </p>
        <RetentionRow value={retention} onChange={setRetention} />
        <MaxCountRow disabled={retention === "off"} />
        <SettingSwitchRow
          id="keep-audio"
          title={<Trans>Keep dictation audio</Trans>}
          description={
            <Trans>
              Also save each dictation's recording on this computer, so you can
              transcribe it again with another model. Audio is deleted with its
              dictation. Turning this off stops saving audio; audio already
              saved stays until its dictation is deleted or expires.
            </Trans>
          }
          checked={keepAudio}
          onChange={setKeepAudio}
          disabled={retention === "off"}
        />
        {keepAudio && retention !== "off" && <DictationAudioLimits />}
        <SettingSwitchRow
          id="keep-cancelled-dictations"
          title={<Trans>Keep cancelled dictations</Trans>}
          description={
            <Trans>
              Save the recording of a dictation you cancel here for 24 hours, so
              you can still transcribe it.
            </Trans>
          }
          checked={keepCancelled}
          onChange={setKeepCancelled}
          disabled={retention === "off"}
        />
        <ExcludedApps />
        <DictationStatsStrip />
        <History retention={retention} />
      </div>
    </div>
  );
}

function ExcludedApps() {
  const { t } = useLingui();
  return (
    <div
      className="flex flex-col gap-2"
      data-setting-id="history-excluded-apps"
    >
      <AppList
        settingKey="dictation_history_excluded_apps"
        label={<Trans>Never save dictations from</Trans>}
        placeholder={t`One app per line, like 1Password or Bitwarden`}
      />
      <p className="text-muted-foreground text-xs">
        <Trans>
          Dictations into these apps, such as your password manager, are
          inserted as usual but never saved to your history, with or without
          their audio.
        </Trans>
      </p>
    </div>
  );
}

function RetentionRow({
  value,
  onChange,
}: {
  value: DictationHistoryRetention;
  onChange: (value: DictationHistoryRetention) => void;
}) {
  const { t } = useLingui();
  const labels: Record<DictationHistoryRetention, string> = {
    off: t`Off`,
    day: t`1 day`,
    week: t`7 days`,
    month: t`30 days`,
    forever: t`Forever`,
  };

  return (
    <SettingRow
      id="dictation-retention"
      title={<Trans>Keep dictations for</Trans>}
      description={
        value === "off" ? (
          <Trans>
            New dictations are not saved. Dictations already saved stay until
            you delete them.
          </Trans>
        ) : (
          <Trans>
            Older dictations and their audio are deleted automatically.
          </Trans>
        )
      }
    >
      {(labelProps) => (
        <Select
          value={value}
          onValueChange={(next) => onChange(normalizeRetention(next))}
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {DICTATION_HISTORY_RETENTIONS.map((option) => (
              <SelectItem key={option} value={option}>
                {labels[option]}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

const MAX_COUNT_OPTIONS = [0, 100, 500, 1000, 5000] as const;

function MaxCountRow({ disabled }: { disabled: boolean }) {
  const { t } = useLingui();
  const value = useConfigValue("dictation_history_max_count");
  const setValue = useSetSettingValue("dictation_history_max_count");
  const current = MAX_COUNT_OPTIONS.includes(
    value as (typeof MAX_COUNT_OPTIONS)[number],
  )
    ? value
    : 0;

  return (
    <SettingRow
      id="dictation-history-max-count"
      title={<Trans>Keep at most</Trans>}
      description={
        <Trans>
          When the history grows past this many dictations, the oldest are
          deleted. Pinned dictations are always kept.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select
          value={String(current)}
          disabled={disabled}
          onValueChange={(next) => setValue(Number(next))}
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {MAX_COUNT_OPTIONS.map((option) => (
              <SelectItem key={option} value={String(option)}>
                {option === 0 ? t`No limit` : t`${option} dictations`}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

function formatMs(ms: number) {
  return ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`;
}

function History({ retention }: { retention: DictationHistoryRetention }) {
  const { t, i18n } = useLingui();
  const [search, setSearch] = useState("");
  const [query] = useDebounceValue(search, 200);
  const [limit, setLimit] = useState(PAGE_SIZE);
  const [expanded, setExpanded] = useState<string | null>(null);
  const [confirmingClear, setConfirmingClear] = useState(false);
  const [selection, setSelection] = useState(EMPTY_SELECTION);
  const [deleting, setDeleting] = useState<DictationEntry[] | null>(null);
  const { entries, hasMore, isLoading } = useDictationHistory(query, limit);
  const [filter, setFilter] = useState<HistoryFilter>("all");
  const annotations = useAnnotationHistory(true);
  const items = mergeHistory({
    dictations: entries,
    annotations,
    hasMoreDictations: hasMore,
    filter: annotations.length > 0 ? filter : "all",
    search: query,
  });
  const clear = useMutation({
    mutationFn: clearDictations,
    onSuccess: () => {
      setConfirmingClear(false);
      setSelection(EMPTY_SELECTION);
    },
  });
  const remove = useMutation({
    mutationFn: (ids: string[]) => deleteDictations(ids),
    onSuccess: (_, ids) => {
      setDeleting(null);
      setSelection((current) => ({
        ids: current.ids.filter((id) => !ids.includes(id)),
        anchor:
          current.anchor && ids.includes(current.anchor)
            ? null
            : current.anchor,
      }));
    },
  });
  const copy = useMutation({ mutationFn: (text: string) => writeText(text) });
  const searching = query.trim() !== "";
  const formatDate = new Intl.DateTimeFormat(i18n.locale, {
    dateStyle: "medium",
    timeStyle: "short",
  });
  const selected = entries.filter((entry) => selection.ids.includes(entry.id));
  const selectedText = joinedDictationText(selected);
  const askToDelete = (targets: DictationEntry[]) => {
    remove.reset();
    setDeleting(targets);
  };

  return (
    <section className="flex flex-col gap-3" aria-label={t`Dictations`}>
      <div className="flex items-center justify-between gap-2">
        <SearchBox
          value={search}
          onChange={(value) => {
            setSearch(value);
            setLimit(PAGE_SIZE);
            setSelection(EMPTY_SELECTION);
          }}
        />
        {annotations.length > 0 && (
          <Select
            value={filter}
            onValueChange={(value) => {
              setFilter(value as HistoryFilter);
              setSelection(EMPTY_SELECTION);
            }}
          >
            <SelectTrigger
              className="h-8 w-auto text-xs"
              aria-label={t`Show in history`}
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">
                <Trans>Everything</Trans>
              </SelectItem>
              <SelectItem value="dictations">
                <Trans>Dictations</Trans>
              </SelectItem>
              <SelectItem value="annotations">
                <Trans>Annotations</Trans>
              </SelectItem>
            </SelectContent>
          </Select>
        )}
        <Button
          variant="outline"
          size="sm"
          disabled={entries.length === 0 && !searching}
          onClick={() => {
            clear.reset();
            setConfirmingClear(true);
          }}
        >
          <Trans>Clear all</Trans>
        </Button>
      </div>
      {selected.length > 0 && (
        <div
          role="toolbar"
          aria-label={t`Selected dictations`}
          className="bg-muted/40 flex flex-wrap items-center gap-2 rounded-lg px-3 py-2"
        >
          <span className="flex-1 text-sm">
            <Plural
              value={selected.length}
              one="# dictation selected"
              other="# dictations selected"
            />
          </span>
          <Button
            variant="outline"
            size="sm"
            disabled={!selectedText || copy.isPending}
            onClick={() => copy.mutate(selectedText)}
          >
            {copy.isSuccess && copy.variables === selectedText ? (
              <Check className="size-3.5" aria-hidden="true" />
            ) : (
              <Copy className="size-3.5" aria-hidden="true" />
            )}
            <Trans>Copy</Trans>
          </Button>
          <Button
            variant="outline"
            size="sm"
            onClick={() => askToDelete(selected)}
          >
            <Trash className="size-3.5" aria-hidden="true" />
            <Trans>Delete</Trans>
          </Button>
          <Button
            variant="ghost"
            size="sm"
            onClick={() => setSelection(EMPTY_SELECTION)}
          >
            <Trans>Deselect all</Trans>
          </Button>
          {copy.isError && (
            <p role="alert" className="text-destructive w-full text-xs">
              <Trans>
                Could not copy the dictations. Select the text to copy it.
              </Trans>
            </p>
          )}
        </div>
      )}
      {items.length > 0 ? (
        <ul className="flex flex-col gap-2">
          {items.map(({ kind, entry }) =>
            kind === "annotation" ? (
              <AnnotationItem
                key={`annotation:${entry.id}`}
                annotation={entry}
                formatDate={formatDate}
              />
            ) : (
              <HistoryItem
                key={entry.id}
                entry={entry}
                formatDate={formatDate}
                expanded={expanded === entry.id}
                onToggle={() =>
                  setExpanded(expanded === entry.id ? null : entry.id)
                }
                selected={selection.ids.includes(entry.id)}
                onSelect={(range) =>
                  setSelection((current) =>
                    selectDictation(
                      current,
                      entry.id,
                      { range },
                      entries.map((item) => item.id),
                    ),
                  )
                }
                onDelete={() => askToDelete([entry])}
              />
            ),
          )}
        </ul>
      ) : isLoading ? null : (
        <p className="border-border text-muted-foreground rounded-lg border border-dashed p-6 text-center text-sm">
          {searching ? (
            <Trans>No dictations match your search.</Trans>
          ) : retention === "off" ? (
            <Trans>
              Dictation history is off. Choose how long to keep dictations to
              start saving them.
            </Trans>
          ) : (
            <Trans>No dictations yet. Dictations you make appear here.</Trans>
          )}
        </p>
      )}
      {hasMore && filter !== "annotations" && (
        <Button
          variant="outline"
          size="sm"
          className="self-center"
          onClick={() => setLimit(limit + PAGE_SIZE)}
        >
          <Trans>Show more</Trans>
        </Button>
      )}
      <DestructiveConfirmationDialog
        open={confirmingClear}
        onOpenChange={setConfirmingClear}
        title={<Trans>Clear dictation history?</Trans>}
        description={
          clear.isError ? (
            <Trans>Could not clear your history. Please try again.</Trans>
          ) : (
            <Trans>
              Every saved dictation and its audio are deleted from this
              computer. This cannot be undone.
            </Trans>
          )
        }
        confirmLabel={<Trans>Clear all</Trans>}
        isPending={clear.isPending}
        onConfirm={() => clear.mutate()}
      />
      <DestructiveConfirmationDialog
        open={deleting !== null}
        onOpenChange={(open) => {
          if (!open) setDeleting(null);
        }}
        title={
          <Plural
            value={deleting?.length ?? 0}
            one="Delete this dictation?"
            other="Delete # dictations?"
          />
        }
        description={
          remove.isError ? (
            <Trans>Could not delete the dictation. Please try again.</Trans>
          ) : deleting?.some((entry) => entry.audioPath) ? (
            <Plural
              value={deleting.length}
              one="The dictation and its kept audio are deleted from this computer. This cannot be undone."
              other="The # dictations and their kept audio are deleted from this computer. This cannot be undone."
            />
          ) : (
            <Plural
              value={deleting?.length ?? 0}
              one="The dictation is deleted from this computer. This cannot be undone."
              other="The # dictations are deleted from this computer. This cannot be undone."
            />
          )
        }
        confirmLabel={<Trans>Delete</Trans>}
        isPending={remove.isPending}
        onConfirm={() =>
          deleting && remove.mutate(deleting.map((entry) => entry.id))
        }
      />
    </section>
  );
}

function SearchBox({
  value,
  onChange,
}: {
  value: string;
  onChange: (value: string) => void;
}) {
  const { t } = useLingui();

  return (
    <div className="bg-card shadow-button-neutral focus-within:outline-ring flex h-7 w-64 max-w-full items-center gap-2 rounded-md px-2 focus-within:outline focus-within:outline-1">
      <MagnifyingGlass
        className="text-muted-foreground size-3.5 shrink-0"
        aria-hidden="true"
      />
      <input
        type="search"
        value={value}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape") onChange("");
        }}
        placeholder={t`Search dictations`}
        aria-label={t`Search dictations`}
        className="placeholder:text-muted-foreground min-w-0 flex-1 bg-transparent text-sm focus:outline-hidden [&::-webkit-search-cancel-button]:hidden"
      />
      {value ? (
        <button
          type="button"
          onClick={() => onChange("")}
          className="text-muted-foreground hover:text-foreground shrink-0 transition-colors"
          aria-label={t`Clear search`}
        >
          <X className="size-3.5" aria-hidden="true" />
        </button>
      ) : null}
    </div>
  );
}

function HistoryItem({
  entry,
  formatDate,
  expanded,
  onToggle,
  selected,
  onSelect,
  onDelete,
}: {
  entry: DictationEntry;
  formatDate: Intl.DateTimeFormat;
  expanded: boolean;
  onToggle: () => void;
  selected: boolean;
  onSelect: (range: boolean) => void;
  onDelete: () => void;
}) {
  const { t } = useLingui();
  const detailsId = useId();
  const copy = useMutation({ mutationFn: (text: string) => writeText(text) });
  const pin = useMutation({
    mutationFn: (pinned: boolean) => setDictationPinned(entry.id, pinned),
  });
  const text = entry.finalText || entry.rawText;
  const failed = isFailedDictation(entry);

  return (
    <li
      className={cn([
        "rounded-lg border",
        selected ? "border-ring bg-muted/30" : "border-border",
      ])}
    >
      <div className="flex items-start gap-1 p-3">
        <Checkbox
          className="mt-0.5 mr-2"
          checked={selected}
          aria-label={t`Select dictation`}
          onClick={(event) => {
            event.preventDefault();
            onSelect(event.shiftKey);
          }}
        />
        <button
          type="button"
          className="flex min-w-0 flex-1 flex-col gap-1 text-left"
          aria-expanded={expanded}
          aria-controls={detailsId}
          onClick={(event) => {
            if (event.shiftKey || event.metaKey || event.ctrlKey) {
              onSelect(event.shiftKey);
            } else {
              onToggle();
            }
          }}
        >
          <span className="text-muted-foreground flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
            <time dateTime={entry.createdAt}>
              {formatTime(formatDate, entry.createdAt)}
            </time>
            <span>{entry.targetAppName ?? t`Unknown app`}</span>
            {entry.model && <span>{displayModelLabel(entry.model)}</span>}
            {entry.raw && <Trans>Without processing</Trans>}
            {entry.pinned && (
              <span className="inline-flex items-center gap-1">
                <PushPin className="size-3" aria-hidden="true" />
                <Trans>Pinned</Trans>
              </span>
            )}
            {entry.transcribeMs !== null && (
              <span title={t`Time to transcribe`}>
                <Trans>Transcribed in {formatMs(entry.transcribeMs)}</Trans>
              </span>
            )}
            {entry.refineMs !== null && (
              <span title={t`Time to process the text`}>
                <Trans>Processed in {formatMs(entry.refineMs)}</Trans>
              </span>
            )}
            {!entry.inserted && (
              <span className="text-destructive inline-flex items-center gap-1">
                <Warning className="size-3" aria-hidden="true" />
                {entry.cancelled ? (
                  <Trans>Cancelled</Trans>
                ) : failed ? (
                  <Trans>Not transcribed</Trans>
                ) : (
                  <Trans>Not inserted</Trans>
                )}
              </span>
            )}
          </span>
          <span
            className={cn([
              "text-sm break-words whitespace-pre-wrap",
              !expanded && "line-clamp-2",
              failed && "text-muted-foreground",
            ])}
          >
            {failed && entry.cancelled ? (
              <Trans>
                You cancelled this dictation. Transcribe it within 24 hours,
                before it is deleted.
              </Trans>
            ) : failed ? (
              <Trans>
                This dictation could not be transcribed. Retry it within 24
                hours, before it is deleted.
              </Trans>
            ) : (
              text
            )}
          </span>
        </button>
        {failed ? (
          <RetryFailed
            entry={entry}
            onRecovered={(next) => copy.mutate(next)}
          />
        ) : (
          <Button
            variant="ghost"
            size="icon"
            aria-label={t`Copy dictation`}
            disabled={copy.isPending}
            onClick={() => copy.mutate(text)}
          >
            {copy.isSuccess ? (
              <Check className="size-3.5" aria-hidden="true" />
            ) : (
              <Copy className="size-3.5" aria-hidden="true" />
            )}
          </Button>
        )}
        <Button
          variant="ghost"
          size="icon"
          aria-label={entry.pinned ? t`Unpin dictation` : t`Pin dictation`}
          aria-pressed={entry.pinned}
          disabled={pin.isPending}
          onClick={() => pin.mutate(!entry.pinned)}
        >
          <PushPin
            className={cn(["size-3.5", entry.pinned && "fill-current"])}
            aria-hidden="true"
          />
        </Button>
        <Button
          variant="ghost"
          size="icon"
          aria-label={t`Delete dictation`}
          onClick={onDelete}
        >
          <Trash className="size-3.5" aria-hidden="true" />
        </Button>
      </div>
      {copy.isError && (
        <p role="alert" className="text-destructive px-3 pb-3 text-xs">
          <Trans>
            Could not copy the dictation. Select the text to copy it.
          </Trans>
        </p>
      )}
      {expanded && (
        <div
          id={detailsId}
          className="border-border flex flex-col gap-4 border-t p-3"
        >
          {entry.finalText && entry.rawText !== entry.finalText && (
            <dl className="flex flex-col gap-3 text-sm">
              <div className="flex flex-col gap-1">
                <dt className="text-muted-foreground text-xs">
                  <Trans>Transcript</Trans>
                </dt>
                <dd className="break-words whitespace-pre-wrap">
                  {entry.rawText}
                </dd>
              </div>
              <div className="flex flex-col gap-1">
                <dt className="text-muted-foreground text-xs">
                  <Trans>Final text</Trans>
                </dt>
                <dd className="break-words whitespace-pre-wrap">
                  {entry.finalText}
                </dd>
              </div>
            </dl>
          )}
          {!failed && <CompareVersions entry={entry} />}
          {!failed && <CleanUpAgain entry={entry} />}
          {entry.audioPath && <KeptAudio fileName={entry.audioPath} />}
          {entry.audioPath && <CopyAudio fileName={entry.audioPath} />}
          {entry.audioPath && <TranscribeAgain entry={entry} />}
          {entry.versions.length > 0 && (
            <Versions entry={entry} formatDate={formatDate} />
          )}
        </div>
      )}
    </li>
  );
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
