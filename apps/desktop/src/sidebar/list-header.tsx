import type { ReactNode } from "react";

/** The first row of every list: what it lists, and what can be done to it. */
export function ListHeader({
  title,
  icon,
  children,
}: {
  title: ReactNode;
  icon?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div
      data-tauri-drag-region
      className="flex h-12 shrink-0 items-center justify-between gap-2 pl-1.5"
    >
      <h2
        data-tauri-drag-region
        className="font-ui-medium flex min-w-0 items-center gap-2 text-sm"
      >
        {icon}
        <span className="pointer-events-none truncate">{title}</span>
      </h2>
      {children ? (
        <div
          data-tauri-drag-region="false"
          className="flex shrink-0 items-center"
        >
          {children}
        </div>
      ) : null}
    </div>
  );
}
