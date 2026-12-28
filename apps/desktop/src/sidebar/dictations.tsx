import { Plural, Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useState } from "react";
import { useDebounceValue } from "usehooks-ts";

import { Copy, Gear, PushPin, Trash, Warning } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import { useLibrarySelection } from "./library-selection";
import { ListHeader } from "./list-header";

import { useDictationHistory } from "~/dictation/history/queries";
import {
  EMPTY_SELECTION,
  joinedDictationText,
  selectDictation,
} from "~/dictation/history/selection";
import {
  clearDictations,
  deleteDictations,
  type DictationEntry,
  isFailedDictation,
  normalizeRetention,
} from "~/dictation/history/store";
import { useItemFolders } from "~/folders/membership";
import { FolderLine } from "~/folders/pill";
import { openSettingsPage } from "~/settings/links";
import { useConfigValue } from "~/shared/config";
import { useTimeText } from "~/shared/hooks/useDateTimeText";
import { useDayGroups } from "~/shared/hooks/useDayGroups";
import { DestructiveConfirmationDialog } from "~/shared/ui/destructive-confirmation-dialog";
import { IconButton } from "~/shared/ui/icon-button";
import { ListEmpty, ListRow } from "~/shared/ui/list-row";
import { NavLabel } from "~/shared/ui/nav-row";
import { SearchBox } from "~/shared/ui/search-box";

const PAGE_SIZE = 50;

export function DictationsNav() {
  const { t } = useLingui();
  const timeText = useTimeText();
  const [search, setSearch] = useState("");
  const [query] = useDebounceValue(search, 200);
  const [limit, setLimit] = useState(PAGE_SIZE);
  const [selection, setSelection] = useState(EMPTY_SELECTION);
  const [deleting, setDeleting] = useState<DictationEntry[] | "all" | null>(
    null,
  );
  const { entries, hasMore, isLoading } = useDictationHistory(query, limit);
  const showFolders = useConfigValue("tag_captures_and_dictations");
  const folders = useItemFolders("dictation");
  const openedId = useLibrarySelection((state) => state.dictationId);
  const retention = normalizeRetention(
    useConfigValue("dictation_history_retention"),
  );
  const pinned = entries.filter((entry) => entry.pinned);
  const days = useDayGroups(
    entries.filter((entry) => !entry.pinned),
    (entry) => Date.parse(entry.createdAt) || 0,
  );
  const groups = pinned.length
    ? [{ label: t`Pinned`, items: pinned }, ...days]
    : days;
  const selected = entries.filter((entry) => selection.ids.includes(entry.id));
  const selectedText = joinedDictationText(selected);
  const copy = useMutation({
    mutationFn: () => writeText(selectedText),
    onSuccess: () => toast.success(t`Dictations copied`),
    onError: () => toast.error(t`Could not copy the dictations.`),
  });

  return (
    <div className="flex h-full min-h-0 flex-col">
      <ListHeader title={t`Dictations`}>
        <IconButton
          label={t`Clear all`}
          disabled={entries.length === 0}
          onClick={() => setDeleting("all")}
        >
          <Trash size={15} />
        </IconButton>
        <IconButton
          label={t`Dictation history settings`}
          onClick={() => openSettingsPage("dictation", "history")}
        >
          <Gear size={15} />
        </IconButton>
      </ListHeader>
      <div className="flex flex-col gap-2 px-px pb-2">
        <SearchBox
          value={search}
          placeholder={t`Search dictations...`}
          onChange={(value) => {
            setSearch(value);
            setLimit(PAGE_SIZE);
            setSelection(EMPTY_SELECTION);
          }}
        />
        {selected.length ? (
          <div
            role="toolbar"
            aria-label={t`Selected dictations`}
            className="bg-layer-2 flex items-center gap-0.5 rounded-md pr-0.5 pl-2"
          >
            <span className="min-w-0 flex-1 truncate text-xs">
              <Plural
                value={selected.length}
                one="# selected"
                other="# selected"
              />
            </span>
            <IconButton
              label={t`Copy`}
              disabled={!selectedText || copy.isPending}
              onClick={() => copy.mutate()}
            >
              <Copy size={14} />
            </IconButton>
            <IconButton label={t`Delete`} onClick={() => setDeleting(selected)}>
              <Trash size={14} />
            </IconButton>
            <Button
              variant="ghost"
              size="sm"
              onClick={() => setSelection(EMPTY_SELECTION)}
            >
              <Trans>Deselect all</Trans>
            </Button>
          </div>
        ) : null}
      </div>
      <div className="scrollbar-hide flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto pb-4">
        {groups.map((group) => (
          <section key={group.label} className="flex flex-col gap-0.5">
            <NavLabel>{group.label}</NavLabel>
            {group.items.map((entry) => {
              const failed = isFailedDictation(entry);
              return (
                <ListRow
                  key={entry.id}
                  title={
                    failed
                      ? entry.cancelled
                        ? t`Cancelled`
                        : t`Not transcribed`
                      : entry.finalText || entry.rawText
                  }
                  icon={failed ? Warning : entry.pinned ? PushPin : undefined}
                  detail={
                    <>
                      <span className="truncate">
                        {entry.targetAppName ?? t`Unknown app`}
                      </span>
                      <span className="shrink-0 font-mono">
                        {timeText(entry.createdAt)}
                      </span>
                      {showFolders ? (
                        <FolderLine
                          folders={folders.get(entry.id) ?? []}
                          max={1}
                          className="leading-[inherit]"
                        />
                      ) : null}
                    </>
                  }
                  selected={entry.id === openedId}
                  marked={selection.ids.includes(entry.id)}
                  onClick={(event) => {
                    if (event.shiftKey || event.metaKey || event.ctrlKey) {
                      setSelection((current) =>
                        selectDictation(
                          current,
                          entry.id,
                          { range: event.shiftKey },
                          groups.flatMap(({ items }) =>
                            items.map((item) => item.id),
                          ),
                        ),
                      );
                      return;
                    }
                    setSelection(EMPTY_SELECTION);
                    useLibrarySelection.setState({ dictationId: entry.id });
                  }}
                />
              );
            })}
          </section>
        ))}
        {entries.length === 0 && !isLoading ? (
          <ListEmpty>
            {query.trim() ? (
              <Trans>No dictations match your search.</Trans>
            ) : retention === "off" ? (
              <Trans>
                Dictation history is off. Choose how long to keep dictations to
                start saving them.
              </Trans>
            ) : (
              <Trans>No dictations yet. Dictations you make appear here.</Trans>
            )}
          </ListEmpty>
        ) : null}
        {hasMore ? (
          <Button
            variant="ghost"
            size="sm"
            className="self-center"
            onClick={() => setLimit(limit + PAGE_SIZE)}
          >
            <Trans>Show more</Trans>
          </Button>
        ) : null}
      </div>
      <DeleteDictationsDialog
        target={deleting}
        onClose={() => setDeleting(null)}
        onDeleted={() => setSelection(EMPTY_SELECTION)}
      />
    </div>
  );
}

export function DeleteDictationsDialog({
  target,
  onClose,
  onDeleted,
}: {
  target: DictationEntry[] | "all" | null;
  onClose: () => void;
  onDeleted?: () => void;
}) {
  const remove = useMutation({
    mutationFn: async () => {
      if (target === "all") await clearDictations();
      else if (target) await deleteDictations(target.map((entry) => entry.id));
    },
    onSuccess: () => {
      onDeleted?.();
      onClose();
    },
  });
  const all = target === "all";
  const count = all ? 0 : (target?.length ?? 0);
  return (
    <DestructiveConfirmationDialog
      open={target !== null}
      onOpenChange={(open) => {
        if (open) return;
        remove.reset();
        onClose();
      }}
      title={
        all ? (
          <Trans>Clear dictation history?</Trans>
        ) : (
          <Plural
            value={count}
            one="Delete this dictation?"
            other="Delete # dictations?"
          />
        )
      }
      description={
        remove.isError ? (
          <Trans>Could not delete the dictation. Please try again.</Trans>
        ) : all ? (
          <Trans>
            Every saved dictation and its audio are deleted from this computer.
            This cannot be undone.
          </Trans>
        ) : (
          <Plural
            value={count}
            one="The dictation and its kept audio are deleted from this computer. This cannot be undone."
            other="The # dictations and their kept audio are deleted from this computer. This cannot be undone."
          />
        )
      }
      confirmLabel={all ? <Trans>Clear all</Trans> : <Trans>Delete</Trans>}
      isPending={remove.isPending}
      onConfirm={() => remove.mutate()}
    />
  );
}
