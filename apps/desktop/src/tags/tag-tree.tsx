import { useLingui } from "@lingui/react/macro";
import { useState } from "react";

import { CaretRight } from "@anlg/ui/components/icons";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { useTagDialog } from "./dialogs";
import { splitTagName, type TagNode } from "./names";
import { openTag } from "./open";
import { useTagTree } from "./queries";

import { useNativeContextMenu } from "~/shared/hooks/useNativeContextMenu";
import { NAV_INDENT_PX } from "~/shared/ui/nav-row";
import { useTabs } from "~/store/zustand/tabs";

export function TagTree({ query }: { query: string }) {
  const { t } = useLingui();
  const tree = useTagTree();
  const [closed, setClosed] = useState<string[]>([]);
  const openedTag = useTabs(({ currentTab }) =>
    currentTab?.type === "tag" ? currentTab.id : null,
  );
  const wanted = query.trim().toLowerCase().replace(/^#/, "");
  const visible = tree.filter(({ path }) =>
    wanted
      ? path.includes(wanted)
      : !closed.some((parent) => path.startsWith(`${parent}/`)),
  );

  if (visible.length === 0) {
    return (
      <p className="text-muted-foreground px-3 py-6 text-center text-sm">
        {wanted
          ? t`No tag with this name.`
          : t`Write # in a note to make the first tag.`}
      </p>
    );
  }

  return (
    <div role="tree" aria-label={t`Tags`} className="flex flex-col gap-0.5">
      {visible.map((node) => (
        <TagTreeRow
          key={node.path}
          node={node}
          flat={Boolean(wanted)}
          open={!closed.includes(node.path)}
          selected={node.path === openedTag}
          onToggle={() =>
            setClosed((paths) =>
              paths.includes(node.path)
                ? paths.filter((path) => path !== node.path)
                : [...paths, node.path],
            )
          }
        />
      ))}
    </div>
  );
}

function TagTreeRow({
  node: { path, count, hasChildren },
  flat,
  open,
  selected,
  onToggle,
}: {
  node: TagNode;
  flat: boolean;
  open: boolean;
  selected: boolean;
  onToggle: () => void;
}) {
  const { t } = useLingui();
  const showDialog = useTagDialog((state) => state.show);
  const depth = flat ? 0 : path.split("/").length - 1;
  const showMenu = useNativeContextMenu([
    { id: "open-tag", text: t`Open`, action: () => openTag(path) },
    {
      id: "edit-tag",
      text: t`Rename or move…`,
      action: () => showDialog({ kind: "edit", tag: path }),
    },
    {
      id: "merge-tag",
      text: t`Join with another…`,
      action: () => showDialog({ kind: "merge", tag: path }),
    },
    {
      id: "delete-tag",
      text: t`Delete tag…`,
      action: () => showDialog({ kind: "delete", tag: path }),
    },
  ]);

  return (
    <div className="relative">
      <button
        type="button"
        role="treeitem"
        aria-level={depth + 1}
        aria-selected={selected}
        aria-expanded={hasChildren && !flat ? open : undefined}
        onClick={() => openTag(path)}
        onContextMenu={(event) => void showMenu(event)}
        style={{ paddingLeft: 20 + depth * NAV_INDENT_PX }}
        className={cn([
          "text-ui flex h-7 w-full items-center gap-1.5 rounded-sm pr-2 text-left",
          focusRingClassName,
          selected
            ? "bg-layer-2 text-foreground"
            : "text-muted-foreground hover:bg-hover hover:text-foreground",
        ])}
      >
        <span className="text-faint">#</span>
        <span className="min-w-0 flex-1 truncate">
          {flat ? path : splitTagName(path).name}
        </span>
        <span className="text-faint text-small">{count}</span>
      </button>
      {hasChildren && !flat ? (
        <button
          type="button"
          tabIndex={-1}
          aria-label={open ? t`Collapse ${path}` : t`Expand ${path}`}
          onClick={onToggle}
          style={{ left: 3 + depth * NAV_INDENT_PX }}
          className="text-icon-muted hover:text-icon absolute top-1.5 flex size-4 items-center justify-center"
        >
          <CaretRight
            size={12}
            className={cn(["transition-transform", open && "rotate-90"])}
          />
        </button>
      ) : null}
    </div>
  );
}
