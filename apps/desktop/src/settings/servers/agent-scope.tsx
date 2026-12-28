import { Trans, useLingui } from "@lingui/react/macro";
import { type ReactNode, useId, useState } from "react";

import { Plus, X } from "@anlg/ui/components/icons";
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

import { Segmented } from "./ui";

import { useLiveQuery } from "~/db";
import { SettingSwitchRow } from "~/settings/setting-row";

/** What an agent reads and writes, on this computer or through a server. */
export type AgentAccess = {
  allMeetings: boolean;
  folders: string[];
  /** Those of `folders` that include every note filed in them. */
  wholeFolders: string[];
  /** Given before tags became folders: the notes that had them. */
  tags: string[];
  annotations: boolean;
  writeNotes: boolean;
  /** Only on this computer: a server records nothing. */
  controlRecording?: boolean;
  /** Given from a note: reads this meeting alone, and is not edited. */
  onlyMeeting?: string;
};

export const NO_ACCESS: AgentAccess = {
  allMeetings: false,
  folders: [],
  wholeFolders: [],
  tags: [],
  annotations: false,
  writeNotes: false,
};

/** Every connection must say what it reads; this is what both sides accept. */
export function accessIsComplete(access: AgentAccess) {
  return (
    access.allMeetings ||
    access.folders.length > 0 ||
    access.tags.length > 0 ||
    access.annotations
  );
}

export function useAccessSummary() {
  const { t } = useLingui();
  return (access: AgentAccess | null) => {
    if (!access) return t`Reads nothing until you choose its access`;
    if (access.onlyMeeting)
      return t`Only this meeting. May propose its first summary`;
    const parts: string[] = [];
    if (access.allMeetings) parts.push(t`All meetings`);
    else {
      const folders = [...access.folders, ...access.tags.map(tagLabel)];
      if (folders.length > 0) parts.push(t`Folders: ${folders.join(", ")}`);
    }
    if (access.annotations) parts.push(t`Annotations`);
    if (access.writeNotes) parts.push(t`Writes notes`);
    if (access.controlRecording) parts.push(t`Controls the recording`);
    return parts.join(" · ");
  };
}

const tagLabel = (tag: string) => `#${tag}`;

type TagFolderRow = { name: string; folder_path: string };

type MeetingMode = "all" | "some" | "none";

export function AgentAccessEditor({
  value,
  onChange,
}: {
  value: AgentAccess;
  onChange: (value: AgentAccess) => void;
}) {
  const { t } = useLingui();
  const [mode, setMode] = useState<MeetingMode>(
    value.allMeetings
      ? "all"
      : value.folders.length + value.tags.length > 0 || !value.annotations
        ? "some"
        : "none",
  );
  const { data: folders = [] } = useLiveQuery<{ path: string }, string[]>({
    sql: "SELECT path FROM folders WHERE deleted_at IS NULL AND path <> '' ORDER BY path",
    params: [],
    mapRows: (rows) => rows.map((row) => row.path),
  });

  const { data: tagFolders = [] } = useLiveQuery<TagFolderRow, TagFolderRow[]>({
    sql: "SELECT name, folder_path FROM tags WHERE deleted_at IS NULL AND folder_path IS NOT NULL ORDER BY folder_path",
    params: [],
    enabled: value.tags.length > 0,
  });
  const foldersOfTag = (tag: string) =>
    tagFolders
      .filter(
        ({ name }) => name.trim().toLowerCase() === tag.trim().toLowerCase(),
      )
      .map((row) => row.folder_path);
  const wholeFolders = value.folders.filter((path) =>
    value.wholeFolders.includes(path),
  );
  const earlierFolders = value.folders.filter(
    (path) => !value.wholeFolders.includes(path),
  );
  const canWiden =
    earlierFolders.length > 0 ||
    value.tags.some((tag) => foldersOfTag(tag).length > 0);
  const widen = () => {
    const all = [
      ...new Set([...value.folders, ...value.tags.flatMap(foldersOfTag)]),
    ];
    onChange({
      ...value,
      folders: all,
      wholeFolders: all,
      tags: value.tags.filter((tag) => foldersOfTag(tag).length === 0),
    });
  };

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col gap-2">
        <span className="text-sm font-medium">
          <Trans>Meetings and notes</Trans>
        </span>
        <Segmented
          value={mode}
          onChange={(next) => {
            setMode(next);
            onChange({
              ...value,
              allMeetings: next === "all",
              ...(next === "some"
                ? {}
                : { folders: [], wholeFolders: [], tags: [] }),
              ...(next === "none" ? { writeNotes: false } : {}),
            });
          }}
          options={[
            { value: "some", label: t`Folders` },
            { value: "all", label: t`All` },
            { value: "none", label: t`None` },
          ]}
        />
        {mode === "some" && (
          <div className="flex flex-col gap-3">
            <NameList
              label={<Trans>Folders, with their subfolders</Trans>}
              placeholder={t`Add a folder…`}
              known={folders}
              value={wholeFolders}
              onChange={(next) =>
                onChange({
                  ...value,
                  folders: [...new Set([...earlierFolders, ...next])],
                  wholeFolders: next,
                })
              }
            />
            {earlierFolders.length + value.tags.length > 0 && (
              <div className="flex flex-col items-start gap-1.5">
                <NamePills
                  names={[...earlierFolders, ...value.tags.map(tagLabel)]}
                  onRemove={(index) =>
                    onChange({
                      ...value,
                      folders: value.folders.filter(
                        (path) => path !== earlierFolders[index],
                      ),
                      tags: value.tags.filter(
                        (_, at) => at !== index - earlierFolders.length,
                      ),
                    })
                  }
                />
                <p className="text-muted-foreground text-xs">
                  <Trans>
                    Chosen before tags became folders. The agent still reads
                    only what it could then, so some notes in them stay out.
                  </Trans>
                </p>
                {canWiden && (
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={widen}
                  >
                    <Trans>Include every note in these folders</Trans>
                  </Button>
                )}
              </div>
            )}
          </div>
        )}
      </div>
      <SettingSwitchRow
        title={<Trans>Annotations</Trans>}
        description={
          <Trans>
            Your screen annotations with their video, frames and narration. It
            can reply to them and mark them resolved. Screenshots and recordings
            are shared only when you attach them to a meeting it reads.
          </Trans>
        }
        checked={value.annotations}
        onChange={(annotations) => onChange({ ...value, annotations })}
      />
      <SettingSwitchRow
        title={<Trans>Create and edit notes</Trans>}
        description={
          <Trans>
            Also rename them, move them between folders and propose items in a
            live meeting. Only in the folders above. Every change is in the
            history, and changes to notes can be undone.
          </Trans>
        }
        checked={value.writeNotes}
        disabled={mode === "none"}
        onChange={(writeNotes) => onChange({ ...value, writeNotes })}
      />
      {value.controlRecording !== undefined && (
        <SettingSwitchRow
          title={<Trans>Control the recording</Trans>}
          description={
            <Trans>
              Start, pause, resume and stop a meeting recording, which captures
              your microphone and the computer's sound. Librelog says when it
              does. Needs the local API below turned on.
            </Trans>
          }
          checked={value.controlRecording}
          onChange={(controlRecording) =>
            onChange({ ...value, controlRecording })
          }
        />
      )}
    </div>
  );
}

function NamePills({
  names,
  onRemove,
}: {
  names: string[];
  onRemove: (index: number) => void;
}) {
  const { t } = useLingui();
  return (
    <ul className="flex flex-wrap gap-1">
      {names.map((name, index) => (
        <li
          key={name}
          className="bg-layer-2 flex items-center gap-1 rounded px-2 py-0.5 text-xs"
        >
          {name}
          <button
            type="button"
            aria-label={t`Remove ${name}`}
            onClick={() => onRemove(index)}
          >
            <X className="size-3" />
          </button>
        </li>
      ))}
    </ul>
  );
}

function NameList({
  label,
  placeholder,
  known,
  value,
  onChange,
}: {
  label: ReactNode;
  placeholder: string;
  known: string[];
  value: string[];
  onChange: (value: string[]) => void;
}) {
  const listId = useId();
  const [draft, setDraft] = useState("");
  const add = (name: string) => {
    const next = name.trim().replace(/^\/+|\/+$/g, "");
    if (next && !value.includes(next)) onChange([...value, next]);
    setDraft("");
  };

  return (
    <div className="flex flex-col gap-1.5">
      <span className="text-muted-foreground text-xs">{label}</span>
      {value.length > 0 && (
        <NamePills
          names={value}
          onRemove={(index) => onChange(value.filter((_, at) => at !== index))}
        />
      )}
      <div className="flex gap-1">
        <Input
          className="h-7"
          list={listId}
          placeholder={placeholder}
          value={draft}
          onChange={(event) => {
            // Picking a suggestion sends the whole name at once.
            const next = event.target.value;
            if (known.includes(next) && next.length - draft.length > 1)
              add(next);
            else setDraft(next);
          }}
          onKeyDown={(event) => {
            if (event.key !== "Enter") return;
            event.preventDefault();
            add(draft);
          }}
          onBlur={() => add(draft)}
        />
        <datalist id={listId}>
          {known
            .filter((name) => !value.includes(name))
            .map((name) => (
              <option key={name} value={name} />
            ))}
        </datalist>
        <Button
          type="button"
          variant="outline"
          size="icon"
          className="size-7 shrink-0"
          aria-label={placeholder}
          disabled={!draft.trim()}
          onClick={() => add(draft)}
        >
          <Plus className="size-3.5" />
        </Button>
      </div>
    </div>
  );
}

/** Changes what one agent already connected may do. */
export function AgentAccessDialog({
  name,
  access,
  saving,
  extra,
  complete = true,
  onSave,
  onClose,
}: {
  name: string;
  access: AgentAccess | null;
  saving: boolean;
  /** More to choose, such as the spaces of a server. */
  extra?: ReactNode;
  complete?: boolean;
  onSave: (access: AgentAccess) => void;
  onClose: () => void;
}) {
  const [value, setValue] = useState(access ?? NO_ACCESS);
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="max-h-[85vh] max-w-md overflow-y-auto">
        <DialogHeader>
          <DialogTitle>
            <Trans>What {name} can access</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              It never sees anything outside this choice, nor meetings marked
              sensitive.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        {extra}
        <AgentAccessEditor value={value} onChange={setValue} />
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            <Trans>Cancel</Trans>
          </Button>
          <Button
            disabled={saving || !complete || !accessIsComplete(value)}
            onClick={() => onSave(value)}
          >
            <Trans>Save</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
