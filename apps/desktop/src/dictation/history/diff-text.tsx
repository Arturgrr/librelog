import { Trans } from "@lingui/react/macro";

import { cn } from "@anlg/utils";

import { type DiffPart, diffWords, hasChanges } from "./diff";

/** `after` with what changed from `before` marked word by word. */
export function CompareTexts({
  before,
  after,
}: {
  before: string;
  after: string;
}) {
  return <DiffText parts={diffWords(before, after)} />;
}

export function DiffText({ parts }: { parts: DiffPart[] }) {
  if (!hasChanges(parts)) {
    return (
      <p className="text-muted-foreground text-xs">
        <Trans>The two texts are the same.</Trans>
      </p>
    );
  }
  return (
    <p className="bg-muted/40 rounded-md p-2 text-sm break-words whitespace-pre-wrap">
      {parts.map((part, index) =>
        part.kind === "same" ? (
          <span key={index}>{part.text}</span>
        ) : part.kind === "removed" ? (
          <del
            key={index}
            className={cn([
              "bg-destructive/15 text-destructive rounded-sm",
              "line-through decoration-1",
            ])}
          >
            {part.text}
          </del>
        ) : (
          <ins
            key={index}
            className="rounded-sm bg-emerald-500/15 text-emerald-700 no-underline dark:text-emerald-300"
          >
            {part.text}
          </ins>
        ),
      )}
    </p>
  );
}
