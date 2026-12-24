import { Trans, useLingui } from "@lingui/react/macro";
import { type ReactNode, useState } from "react";

import { Plus } from "@anlg/ui/components/icons";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@anlg/ui/components/ui/popover";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { normalizeTagName } from "./names";
import { useTagTree } from "./queries";
import { TagName, TagPill } from "./tag";

import { SearchBox } from "~/shared/ui/search-box";

const MAX_OPTIONS = 8;

/** Finds a tag or makes one, for whatever can have tags. */
export function TagPicker({
  selected,
  children,
  onPick,
}: {
  selected: readonly string[];
  children: ReactNode;
  onPick: (tag: string) => void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>{children}</PopoverTrigger>
      <PopoverContent align="start" className="flex w-72 flex-col gap-1 p-1.5">
        <TagOptions selected={selected} onPick={onPick} />
      </PopoverContent>
    </Popover>
  );
}

function TagOptions({
  selected,
  onPick,
}: {
  selected: readonly string[];
  onPick: (tag: string) => void;
}) {
  const { t } = useLingui();
  const tree = useTagTree();
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const wanted = query.trim().toLowerCase().replace(/^#/, "");
  const created = normalizeTagName(query);
  const options = [
    ...tree
      .filter(({ path }) => !selected.includes(path) && path.includes(wanted))
      .slice(0, MAX_OPTIONS)
      .map(({ path, count }) => ({ tag: path, count: count as number | null })),
    ...(created &&
    !selected.includes(created) &&
    !tree.some(({ path }) => path === created)
      ? [{ tag: created, count: null }]
      : []),
  ];
  const current = Math.min(active, options.length - 1);
  const pick = (tag: string) => {
    onPick(tag);
    setQuery("");
    setActive(0);
  };

  return (
    <div
      className="flex flex-col gap-1"
      onKeyDown={(event) => {
        const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
        if (step && options.length) {
          event.preventDefault();
          setActive((current + step + options.length) % options.length);
        } else if (event.key === "Enter" && options[current]) {
          event.preventDefault();
          pick(options[current].tag);
        }
      }}
    >
      <SearchBox
        value={query}
        placeholder={t`Find or create a tag...`}
        onChange={(value) => {
          setQuery(value);
          setActive(0);
        }}
      />
      <div role="listbox" aria-label={t`Tags`} className="flex flex-col">
        {options.map(({ tag, count }, index) => (
          <button
            key={tag}
            type="button"
            role="option"
            tabIndex={-1}
            aria-selected={index === current}
            onClick={() => pick(tag)}
            onMouseEnter={() => setActive(index)}
            className={cn([
              "text-ui flex h-7 items-center justify-between gap-2 rounded-md px-2 text-left",
              index === current && "bg-hover",
            ])}
          >
            {count === null ? (
              <span className="flex min-w-0 items-center gap-2">
                <Plus size={13} className="shrink-0" />
                <span className="truncate">
                  <Trans>Create #{tag}</Trans>
                </span>
              </span>
            ) : (
              <>
                <TagName tag={tag} />
                <span className="text-faint text-xs">{count}</span>
              </>
            )}
          </button>
        ))}
      </div>
      <p className="text-faint border-border-muted border-t px-2 pt-1.5 text-xs">
        <Trans>Use / to make a subtag, like project/checkout.</Trans>
      </p>
    </div>
  );
}

/** The tags of something, each one removable, and the field to add more. */
export function TagRow({
  label,
  tags,
  onAdd,
  onRemove,
}: {
  label: string;
  tags: readonly string[];
  onAdd: (tag: string) => void;
  onRemove: (tag: string) => void;
}) {
  return (
    <div
      role="group"
      aria-label={label}
      className="flex flex-wrap items-center gap-1"
    >
      {tags.map((tag) => (
        <TagPill key={tag} tag={tag} onRemove={() => onRemove(tag)} />
      ))}
      <TagPicker selected={tags} onPick={onAdd}>
        <button
          type="button"
          className={cn([
            "text-muted-foreground hover:bg-hover hover:text-foreground flex h-6 items-center gap-1 rounded-sm px-1.5 text-xs",
            focusRingClassName,
          ])}
        >
          <Plus size={12} />
          {tags.length ? <Trans>Tag</Trans> : <Trans>Add tag</Trans>}
        </button>
      </TagPicker>
    </div>
  );
}
