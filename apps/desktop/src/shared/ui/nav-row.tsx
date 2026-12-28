import type { DragEvent, ReactNode } from "react";

import type { Icon } from "@anlg/ui/components/icons";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

export const NAV_INDENT_PX = 14;

export function NavRow({
  icon: RowIcon,
  iconNode,
  label,
  active = false,
  aside,
  indent = 0,
  collapsed = false,
  dropping = false,
  onClick,
  onContextMenu,
  onDragStart,
  onDragEnd,
  onDragOver,
  onDragLeave,
  onDrop,
}: {
  icon?: Icon;
  iconNode?: ReactNode;
  label: string;
  active?: boolean;
  aside?: ReactNode;
  indent?: number;
  collapsed?: boolean;
  dropping?: boolean;
  onClick: () => void;
  onContextMenu?: (event: React.MouseEvent<HTMLElement>) => void;
  onDragStart?: (event: DragEvent<HTMLElement>) => void;
  onDragEnd?: () => void;
  onDragOver?: (event: DragEvent<HTMLElement>) => void;
  onDragLeave?: () => void;
  onDrop?: (event: DragEvent<HTMLElement>) => void;
}) {
  return (
    <button
      type="button"
      data-tauri-drag-region="false"
      title={collapsed ? label : undefined}
      aria-label={collapsed ? label : undefined}
      aria-current={active ? "page" : undefined}
      onClick={onClick}
      onContextMenu={onContextMenu}
      draggable={onDragStart ? true : undefined}
      onDragStart={onDragStart}
      onDragEnd={onDragEnd}
      onDragOver={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
      style={{
        paddingLeft: collapsed ? undefined : 6 + indent * NAV_INDENT_PX,
      }}
      className={cn([
        "group/nav text-ui flex h-7 w-full shrink-0 items-center gap-2 rounded-sm px-1.5 text-left select-none",
        focusRingClassName,
        collapsed && "justify-center",
        active
          ? "bg-layer-2 text-foreground"
          : "text-muted-foreground hover:bg-hover active:bg-pressed hover:text-foreground",
        dropping && "outline-ring outline-1",
      ])}
    >
      <span
        className={cn([
          "flex shrink-0",
          active ? "text-icon" : "text-icon-muted group-hover/nav:text-icon",
        ])}
      >
        {iconNode ?? (RowIcon ? <RowIcon size={16} /> : null)}
      </span>
      {collapsed ? null : (
        <>
          <span className="min-w-0 flex-1 truncate">{label}</span>
          {aside}
        </>
      )}
    </button>
  );
}

export function NavLabel({
  children,
  action,
}: {
  children: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className="flex h-6 shrink-0 items-center justify-between pr-0.5 pl-1.5">
      <span className="text-faint text-small font-ui-medium min-w-0 truncate">
        {children}
      </span>
      {action}
    </div>
  );
}
