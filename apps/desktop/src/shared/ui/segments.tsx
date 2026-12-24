import type { ReactNode } from "react";

import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

export function Segments<T extends string>({
  label,
  items,
  value,
  fill = false,
  className,
  onChange,
}: {
  label: string;
  items: readonly { value: T; label: ReactNode }[];
  value: T;
  fill?: boolean;
  className?: string;
  onChange: (value: T) => void;
}) {
  return (
    <div
      role="group"
      aria-label={label}
      className={cn([
        "bg-muted scrollbar-hide flex max-w-full shrink-0 overflow-x-auto rounded-md p-0.5",
        fill ? "w-full" : "w-fit",
        className,
      ])}
    >
      {items.map((item) => (
        <button
          key={item.value}
          type="button"
          aria-pressed={item.value === value}
          onClick={() => onChange(item.value)}
          className={cn([
            "text-ui rounded-sm px-3 py-1 whitespace-nowrap",
            fill ? "flex-1" : "shrink-0",
            focusRingClassName,
            item.value === value
              ? "bg-button-neutral shadow-button-neutral text-foreground"
              : "text-muted-foreground hover:text-foreground",
          ])}
        >
          {item.label}
        </button>
      ))}
    </div>
  );
}
