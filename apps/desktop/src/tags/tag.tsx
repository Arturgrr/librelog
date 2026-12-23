import { useLingui } from "@lingui/react/macro";

import { X } from "@anlg/ui/components/icons";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { splitTagName } from "./names";
import { openTag } from "./open";

/** The path stays quiet and the subtag stands out: `project/checkout`. */
export function TagName({ tag }: { tag: string }) {
  const { path, name } = splitTagName(tag);
  return (
    <span className="min-w-0 truncate">
      <span className="text-faint">#{path}</span>
      {name}
    </span>
  );
}

export function TagPill({
  tag,
  onClick = () => openTag(tag),
  onRemove,
}: {
  tag: string;
  onClick?: () => void;
  onRemove?: () => void;
}) {
  const { t } = useLingui();
  return (
    <span className="bg-layer-2 text-foreground inline-flex h-6 max-w-full items-center rounded-sm text-xs">
      <button
        type="button"
        title={t`See everything with #${tag}`}
        onClick={onClick}
        className={cn([
          "hover:bg-hover flex h-6 min-w-0 items-center rounded-sm px-1.5",
          focusRingClassName,
        ])}
      >
        <TagName tag={tag} />
      </button>
      {onRemove ? (
        <button
          type="button"
          aria-label={t`Remove #${tag}`}
          onClick={onRemove}
          className={cn([
            "text-icon-muted hover:text-icon -ml-1 flex h-6 w-5 shrink-0 items-center justify-center rounded-sm",
            focusRingClassName,
          ])}
        >
          <X size={11} />
        </button>
      ) : null}
    </span>
  );
}

export function TagLine({
  tags,
  max = 2,
  className,
}: {
  tags: readonly string[];
  max?: number;
  className?: string;
}) {
  if (tags.length === 0) return null;
  return (
    <span
      className={cn([
        "text-muted-foreground flex min-w-0 gap-1.5 text-[11px] leading-4",
        className,
      ])}
    >
      {tags.slice(0, max).map((tag) => (
        <span key={tag} className="min-w-0 truncate">
          #{tag}
        </span>
      ))}
      {tags.length > max ? (
        <span className="text-faint shrink-0">+{tags.length - max}</span>
      ) : null}
    </span>
  );
}
