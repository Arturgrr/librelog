import type { MouseEvent, ReactNode } from "react";

import type { Icon } from "@anlg/ui/components/icons";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

/** An item of a library list: what it is, and one quiet line about it. */
export function ListRow({
  title,
  detail,
  icon: RowIcon,
  media,
  selected,
  marked = false,
  onClick,
  onContextMenu,
}: {
  title: ReactNode;
  detail: ReactNode;
  icon?: Icon;
  media?: ReactNode;
  selected: boolean;
  marked?: boolean;
  onClick: (event: MouseEvent<HTMLElement>) => void;
  onContextMenu?: (event: MouseEvent<HTMLElement>) => void;
}) {
  return (
    <button
      type="button"
      aria-current={selected ? "true" : undefined}
      onClick={onClick}
      onContextMenu={onContextMenu}
      className={cn([
        "flex w-full items-center gap-2.5 rounded-md px-3 py-2 text-left",
        focusRingClassName,
        "focus-visible:-outline-offset-2",
        selected || marked ? "bg-layer-2" : "hover:bg-hover active:bg-pressed",
        marked && "ring-ring ring-1 ring-inset",
      ])}
    >
      {media ??
        (RowIcon ? (
          <RowIcon size={15} className="text-icon-muted shrink-0" aria-hidden />
        ) : null)}
      <span className="min-w-0 flex-1">
        <span className="font-ui-medium block truncate text-sm">{title}</span>
        <span className="text-muted-foreground flex min-w-0 gap-2 text-xs">
          {detail}
        </span>
      </span>
    </button>
  );
}

export function ListEmpty({ children }: { children: ReactNode }) {
  return (
    <p className="text-muted-foreground px-3 py-6 text-center text-sm">
      {children}
    </p>
  );
}
