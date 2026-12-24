import { useLingui } from "@lingui/react/macro";
import type { RefObject } from "react";

import { MagnifyingGlass, X } from "@anlg/ui/components/icons";
import { cn } from "@anlg/utils";

export function SearchBox({
  value,
  placeholder,
  inputRef,
  className,
  onChange,
}: {
  value: string;
  placeholder: string;
  inputRef?: RefObject<HTMLInputElement | null>;
  className?: string;
  onChange: (value: string) => void;
}) {
  const { t } = useLingui();
  return (
    <div
      className={cn([
        "bg-card shadow-button-neutral flex h-7 w-full shrink-0 items-center gap-2 rounded-md px-2",
        "focus-within:outline-ring transition-[box-shadow,outline-color] duration-200 ease-out focus-within:shadow-none focus-within:outline-1",
        className,
      ])}
    >
      <MagnifyingGlass className="text-icon-muted size-4 shrink-0" />
      <input
        ref={inputRef}
        type="text"
        aria-label={placeholder}
        value={value}
        placeholder={placeholder}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape" && value) {
            event.preventDefault();
            onChange("");
          }
        }}
        className="placeholder:text-faint text-ui-compact min-w-0 flex-1 bg-transparent focus:outline-hidden"
      />
      {value ? (
        <button
          type="button"
          aria-label={t`Clear search`}
          onClick={() => onChange("")}
          className="text-muted-foreground hover:text-foreground size-4 shrink-0 transition-colors"
        >
          <X className="size-4" />
        </button>
      ) : null}
    </div>
  );
}
