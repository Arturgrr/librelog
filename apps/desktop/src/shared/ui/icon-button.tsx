import type { ReactNode } from "react";

import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

export function IconButton({
  label,
  children,
  className,
  disabled,
  pressed,
  onClick,
}: {
  label: string;
  children: ReactNode;
  className?: string;
  disabled?: boolean;
  pressed?: boolean;
  onClick?: () => void;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      aria-pressed={pressed}
      title={label}
      data-tauri-drag-region="false"
      disabled={disabled}
      onClick={onClick}
      className={cn([
        "text-icon-muted hover:bg-hover hover:text-icon active:bg-pressed",
        "flex size-7 shrink-0 items-center justify-center rounded-md",
        "disabled:text-icon-faint disabled:hover:bg-transparent",
        focusRingClassName,
        className,
      ])}
    >
      {children}
    </button>
  );
}
