import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { Plus, Sparkle, X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import { useTagSuggestions } from "~/session/suggested-tags";
import {
  addSessionTags,
  removeSessionTag,
  useSessionTags,
} from "~/tags/queries";
import { TagName } from "~/tags/tag";
import { TagRow } from "~/tags/tag-picker";

const NONE: string[] = [];

/** The note's tags, and the ones the model suggested after the summary. */
export function NoteTags({ sessionId }: { sessionId: string }) {
  const { t } = useLingui();
  const tags = useSessionTags(sessionId);
  const suggested = useTagSuggestions(
    (state) => state.suggestions[sessionId] ?? NONE,
  ).filter((tag) => !tags.includes(tag));
  const suggest = useTagSuggestions((state) => state.suggest);
  const onError = () => toast.error(t`Could not change the tag.`);
  const add = useMutation({
    mutationFn: (added: string[]) => addSessionTags(sessionId, added),
    onError,
  });
  const remove = useMutation({
    mutationFn: (tag: string) => removeSessionTag(sessionId, tag),
    onError,
  });

  return (
    <div className="note-column flex flex-col gap-1.5 pb-2 [--note-inset:0.25rem]">
      <TagRow
        label={t`Note tags`}
        tags={tags}
        onAdd={(tag) => add.mutate([tag])}
        onRemove={(tag) => remove.mutate(tag)}
      />
      {suggested.length ? (
        <div
          role="group"
          aria-label={t`Suggested tags`}
          className="flex flex-wrap items-center gap-1"
        >
          <span className="text-faint flex items-center gap-1 pr-0.5 text-xs">
            <Sparkle size={12} aria-hidden />
            <Trans>Suggested</Trans>
          </span>
          {suggested.map((tag) => (
            <span
              key={tag}
              className="border-border-std text-muted-foreground inline-flex h-6 max-w-full items-center rounded-sm border border-dashed text-xs"
            >
              <button
                type="button"
                title={t`Add #${tag}`}
                onClick={() => add.mutate([tag])}
                className={cn([
                  "hover:text-foreground flex h-6 min-w-0 items-center gap-1 rounded-sm pl-1.5",
                  focusRingClassName,
                ])}
              >
                <Plus size={11} className="shrink-0" />
                <TagName tag={tag} />
              </button>
              <button
                type="button"
                aria-label={t`Dismiss #${tag}`}
                onClick={() =>
                  suggest(
                    sessionId,
                    suggested.filter((item) => item !== tag),
                  )
                }
                className={cn([
                  "hover:text-foreground flex h-6 w-5 shrink-0 items-center justify-center rounded-sm",
                  focusRingClassName,
                ])}
              >
                <X size={11} />
              </button>
            </span>
          ))}
          <Button
            size="sm"
            variant="ghost"
            onClick={() => add.mutate(suggested)}
          >
            <Trans>Accept all</Trans>
          </Button>
        </div>
      ) : null}
    </div>
  );
}
