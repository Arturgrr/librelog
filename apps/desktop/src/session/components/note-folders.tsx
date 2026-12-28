import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { Plus, Sparkle, X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import {
  addSessionFolders,
  removeSessionFolder,
  useSessionFolders,
} from "~/folders/membership";
import { inFolder } from "~/folders/names";
import { openFolderInMain } from "~/folders/open";
import { FolderPills } from "~/folders/picker";
import { useFolderSuggestions } from "~/session/suggested-folders";

const NONE: string[] = [];

/** The note's folders, and the ones the model suggested after the summary. */
export function NoteFolders({ sessionId }: { sessionId: string }) {
  const { t } = useLingui();
  const folders = useSessionFolders(sessionId);
  const suggested = useFolderSuggestions(
    (state) => state.suggestions[sessionId] ?? NONE,
  ).filter((path) => !inFolder(folders, path));
  const suggest = useFolderSuggestions((state) => state.suggest);
  const onError = () => toast.error(t`Could not change the folder.`);
  const add = useMutation({
    mutationFn: (added: string[]) => addSessionFolders(sessionId, added),
    onError,
  });
  const remove = useMutation({
    mutationFn: (path: string) => removeSessionFolder(sessionId, path),
    onError,
  });

  return (
    <div className="note-column flex flex-col gap-1.5 pb-2 [--note-inset:0.25rem]">
      <FolderPills
        label={t`Folders`}
        folders={folders}
        onAdd={(path) => add.mutate([path])}
        onRemove={(path) => remove.mutate(path)}
        onOpen={(path) => void openFolderInMain(path)}
      />
      {suggested.length ? (
        <div
          role="group"
          aria-label={t`Suggested folders`}
          className="flex flex-wrap items-center gap-1"
        >
          <span className="text-faint flex items-center gap-1 pr-0.5 text-xs">
            <Sparkle size={12} aria-hidden />
            <Trans>Suggested</Trans>
          </span>
          {suggested.map((path) => (
            <span
              key={path}
              className="border-border-std text-muted-foreground inline-flex h-6 max-w-full items-center rounded-sm border border-dashed text-xs"
            >
              <button
                type="button"
                title={t`Put in ${path}`}
                onClick={() => add.mutate([path])}
                className={cn([
                  "hover:text-foreground flex h-6 min-w-0 items-center gap-1 rounded-sm pl-1.5",
                  focusRingClassName,
                ])}
              >
                <Plus size={11} className="shrink-0" />
                <span className="truncate">{path.split("/").join(" / ")}</span>
              </button>
              <button
                type="button"
                aria-label={t`Dismiss ${path}`}
                onClick={() =>
                  suggest(
                    sessionId,
                    suggested.filter((item) => item !== path),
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
