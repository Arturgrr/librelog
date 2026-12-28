import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { type ReactNode, useEffect, useRef, useState } from "react";

import { Check, Plus } from "@anlg/ui/components/icons";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@anlg/ui/components/ui/popover";
import { toast } from "@anlg/ui/components/ui/toast";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { isUnderFolder } from "./names";
import { FolderGlyph, FolderPill } from "./pill";

import { createNamedFolder } from "~/session/folder-catalog";
import { folderDisplayName, normalizeFolderPath } from "~/session/folders";
import { useFolderPaths } from "~/session/queries/folders";
import { SearchBox } from "~/shared/ui/search-box";

type FolderListProps = {
  selected: readonly string[];
  /** Folders that can't be picked, with everything in them. */
  without?: string;
  /** Picking a folder stands for its subfolders too. */
  withSubfolders?: boolean;
  /** Offers to make the folder that was searched and doesn't exist. */
  canCreate?: boolean;
  /** An option above the folders, such as the top level. */
  first?: { label: string; selected: boolean; onPick: () => void };
  onPick: (path: string) => void;
};

/** The tree of folders to pick from, with a search. */
export function FolderList({
  selected,
  without,
  withSubfolders = false,
  canCreate = false,
  first,
  onPick,
}: FolderListProps) {
  const { t } = useLingui();
  const paths = useFolderPaths();
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);
  const create = useMutation({
    mutationFn: createNamedFolder,
    onSuccess: onPick,
    onError: () => toast.error(t`Could not create the folder.`),
  });

  const wanted = query.trim().replace(/^#/, "").toLowerCase();
  const typed = normalizeFolderPath(query.trim().replace(/^#/, ""));
  const options: {
    key: string;
    depth: number;
    content: ReactNode;
    title?: string;
    checked: boolean;
    covered?: boolean;
    pick: () => void;
  }[] = [
    ...(first && !wanted
      ? [
          {
            key: "/",
            depth: 0,
            content: <span className="truncate">{first.label}</span>,
            checked: first.selected,
            pick: first.onPick,
          },
        ]
      : []),
    ...paths
      .filter(
        (path) =>
          path.toLowerCase().includes(wanted) &&
          !(without && isUnderFolder(path, without)),
      )
      .map((path) => ({
        key: path,
        depth: wanted ? 0 : path.split("/").length - 1,
        title: path,
        content: (
          <>
            <FolderGlyph path={path} />
            <span className="truncate">
              {wanted ? path.split("/").join(" / ") : folderDisplayName(path)}
            </span>
          </>
        ),
        checked: selected.includes(path),
        covered:
          withSubfolders &&
          selected.some(
            (other) => other !== path && isUnderFolder(path, other),
          ),
        pick: () => onPick(path),
      })),
    ...(canCreate &&
    typed &&
    !paths.some((path) => path.toLowerCase() === typed.toLowerCase())
      ? [
          {
            key: "/create",
            depth: 0,
            content: (
              <>
                <Plus size={14} className="shrink-0" />
                <span className="truncate">
                  <Trans>Create “{typed}”</Trans>
                </span>
              </>
            ),
            checked: false,
            pick: () => create.mutate(typed),
          },
        ]
      : []),
  ];
  const current = Math.min(active, options.length - 1);

  useEffect(() => {
    listRef.current
      ?.querySelector('[data-active="true"]')
      ?.scrollIntoView?.({ block: "nearest" });
  }, [current]);

  return (
    <div
      className="flex flex-col gap-1"
      onKeyDown={(event) => {
        // A menu around the list would search its own items by the letters.
        if (event.key !== "Escape" && event.key !== "Tab") {
          event.stopPropagation();
        }
        const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
        if (step && options.length) {
          event.preventDefault();
          setActive((current + step + options.length) % options.length);
        } else if (event.key === "Enter" && options[current]) {
          event.preventDefault();
          options[current].pick();
        }
      }}
    >
      <SearchBox
        value={query}
        placeholder={
          canCreate ? t`Find or create a folder...` : t`Find a folder...`
        }
        onChange={(value) => {
          setQuery(value);
          setActive(0);
        }}
      />
      {options.length ? (
        <div
          ref={listRef}
          role="listbox"
          aria-label={t`Folders`}
          aria-multiselectable={selected.length > 1 || undefined}
          className="flex max-h-64 flex-col overflow-y-auto"
        >
          {options.map((option, index) => (
            <button
              key={option.key}
              type="button"
              role="option"
              tabIndex={-1}
              title={option.title}
              aria-selected={option.checked}
              data-active={index === current}
              disabled={create.isPending}
              onClick={option.pick}
              onMouseMove={() => setActive(index)}
              style={{ paddingLeft: 8 + option.depth * 14 }}
              className={cn([
                "text-ui flex h-7 shrink-0 items-center gap-2 rounded-md pr-2 text-left",
                index === current && "bg-hover",
              ])}
            >
              <span className="flex min-w-0 flex-1 items-center gap-2">
                {option.content}
              </span>
              {option.checked || option.covered ? (
                <Check
                  size={14}
                  aria-hidden
                  className={cn([
                    "shrink-0",
                    !option.checked && "text-icon-faint",
                  ])}
                />
              ) : null}
            </button>
          ))}
        </div>
      ) : (
        <p className="text-muted-foreground px-2 py-1.5 text-xs">
          {wanted ? (
            <Trans>No folder with this name.</Trans>
          ) : (
            <Trans>No folders yet.</Trans>
          )}
        </p>
      )}
      {canCreate ? (
        <p className="text-faint border-border-muted border-t px-2 pt-1.5 text-xs">
          <Trans>Use / to make a subfolder, like project/checkout.</Trans>
        </p>
      ) : null}
    </div>
  );
}

/** Opens the folder list under `children`, and closes it when one is enough. */
export function FolderPopover({
  children,
  closeOnPick = false,
  align = "start",
  onPick,
  ...list
}: FolderListProps & {
  children: ReactNode;
  closeOnPick?: boolean;
  align?: "start" | "end";
}) {
  const [open, setOpen] = useState(false);
  const { first } = list;
  const close = () => closeOnPick && setOpen(false);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>{children}</PopoverTrigger>
      <PopoverContent align={align} className="w-72 p-1.5">
        <FolderList
          {...list}
          first={
            first && {
              ...first,
              onPick: () => {
                first.onPick();
                close();
              },
            }
          }
          onPick={(path) => {
            onPick(path);
            close();
          }}
        />
      </PopoverContent>
    </Popover>
  );
}

/** The folders something is in, each one removable, and the way into more. */
export function FolderPills({
  label,
  folders,
  onAdd,
  onRemove,
  onOpen,
}: {
  label: string;
  folders: readonly string[];
  onAdd: (path: string) => void;
  onRemove: (path: string) => void;
  onOpen?: (path: string) => void;
}) {
  return (
    <div
      role="group"
      aria-label={label}
      className="flex flex-wrap items-center gap-1"
    >
      {folders.map((path) => (
        <FolderPill
          key={path}
          path={path}
          onOpen={onOpen}
          onRemove={() => onRemove(path)}
        />
      ))}
      <FolderPopover
        canCreate
        selected={folders}
        onPick={(path) =>
          folders.includes(path) ? onRemove(path) : onAdd(path)
        }
      >
        <button
          type="button"
          className={cn([
            "text-muted-foreground hover:bg-hover hover:text-foreground flex h-6 items-center gap-1 rounded-sm px-1.5 text-xs",
            focusRingClassName,
          ])}
        >
          <Plus size={12} />
          {folders.length ? <Trans>Folder</Trans> : <Trans>Add folder</Trans>}
        </button>
      </FolderPopover>
    </div>
  );
}
