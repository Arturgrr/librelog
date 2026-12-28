import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";

import {
  CaretDown,
  Check,
  FolderSimple,
  Note,
} from "@anlg/ui/components/icons";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@anlg/ui/components/ui/popover";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import type { TaskPlace } from "./queries";

import { FolderList } from "~/folders/picker";
import { SearchBox } from "~/shared/ui/search-box";
import { Segments } from "~/shared/ui/segments";
import { useTimelineSessionsTable } from "~/sidebar/timeline/queries";

const MAX_NOTES = 30;

/** Chooses the note or the folder a task is in. */
export function TaskPlacePicker({
  place,
  onChange,
}: {
  place: TaskPlace;
  onChange: (place: TaskPlace) => void;
}) {
  const { t } = useLingui();
  const [open, setOpen] = useState(false);
  const [kind, setKind] = useState<"folder" | "note">(place?.type ?? "folder");
  const pick = (next: TaskPlace) => {
    onChange(next);
    setOpen(false);
  };
  const PlaceIcon = place?.type === "note" ? Note : FolderSimple;

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          title={t`Choose a folder or a note`}
          className={cn([
            "text-muted-foreground hover:bg-hover hover:text-foreground flex h-7 max-w-56 shrink-0 items-center gap-1.5 rounded-md px-2 text-xs",
            focusRingClassName,
          ])}
        >
          <PlaceIcon size={13} className="shrink-0" aria-hidden />
          <span className="truncate">
            {place === null
              ? t`Folder or note`
              : place.type === "note"
                ? place.title || t`Untitled`
                : place.path.split("/").join(" / ")}
          </span>
          <CaretDown size={11} className="shrink-0" aria-hidden />
        </button>
      </PopoverTrigger>
      <PopoverContent align="end" className="flex w-72 flex-col gap-1.5 p-1.5">
        <Segments
          fill
          label={t`Where the task is`}
          items={[
            { value: "folder", label: t`Folder` },
            { value: "note", label: t`Note` },
          ]}
          value={kind}
          onChange={setKind}
        />
        {kind === "folder" ? (
          <FolderList
            canCreate
            selected={place?.type === "folder" ? [place.path] : []}
            first={{
              label: t`No folder or note`,
              selected: place === null,
              onPick: () => pick(null),
            }}
            onPick={(path) => pick({ type: "folder", path })}
          />
        ) : (
          <NoteList
            selected={place?.type === "note" ? place.id : null}
            onPick={(id, title) => pick({ type: "note", id, title })}
          />
        )}
      </PopoverContent>
    </Popover>
  );
}

function NoteList({
  selected,
  onPick,
}: {
  selected: string | null;
  onPick: (id: string, title: string) => void;
}) {
  const { t } = useLingui();
  const [query, setQuery] = useState("");
  const wanted = query.trim().toLocaleLowerCase();
  const notes = Object.entries(useTimelineSessionsTable() ?? {})
    .filter(([, note]) =>
      (note.title ?? "").toLocaleLowerCase().includes(wanted),
    )
    .sort(([, left], [, right]) =>
      String(right.created_at).localeCompare(String(left.created_at)),
    )
    .slice(0, MAX_NOTES);
  return (
    <div className="flex flex-col gap-1">
      <SearchBox
        value={query}
        placeholder={t`Find a note...`}
        onChange={setQuery}
      />
      {notes.length ? (
        <div className="flex max-h-64 flex-col overflow-y-auto">
          {notes.map(([id, note]) => (
            <button
              key={id}
              type="button"
              aria-pressed={id === selected}
              onClick={() => onPick(id, note.title ?? "")}
              className={cn([
                "text-ui hover:bg-hover flex h-7 shrink-0 items-center gap-2 rounded-md px-2 text-left",
                focusRingClassName,
              ])}
            >
              <span className="min-w-0 flex-1 truncate">
                {note.title || t`Untitled`}
              </span>
              {id === selected ? <Check size={14} aria-hidden /> : null}
            </button>
          ))}
        </div>
      ) : (
        <p className="text-muted-foreground px-2 py-1.5 text-xs">
          <Trans>No note with this name.</Trans>
        </p>
      )}
    </div>
  );
}
