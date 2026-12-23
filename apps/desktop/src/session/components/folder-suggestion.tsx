import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { Folder, X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { normalizeFolderPath } from "~/session/folders";
import { useSession, useUpdateSession } from "~/session/queries";
import { useFolderSuggestions } from "~/session/suggested-folder";
import { useNoteSpace } from "~/spaces/queries";

/**
 * The folder the model suggested for this meeting after its summary, moved
 * to in one click; gone once the meeting is filed anywhere.
 */
export function FolderSuggestion({ sessionId }: { sessionId: string }) {
  const { t } = useLingui();
  const folder = useFolderSuggestions(
    (state) => state.suggestions[sessionId] ?? null,
  );
  const clear = useFolderSuggestions((state) => state.clear);
  const current = normalizeFolderPath(useSession(sessionId)?.folder_id ?? "");
  const root = useNoteSpace(sessionId)?.team?.rootFolder ?? "";
  const filed = !!current && current !== root;
  const updateSession = useUpdateSession(sessionId);
  const move = useMutation({
    mutationFn: (path: string) => updateSession({ folder_id: path }),
    onSuccess: () => clear(sessionId),
  });

  if (!folder || filed) return null;
  const name = folder.split("/").pop() ?? folder;

  return (
    <div
      data-tauri-drag-region="false"
      className="bg-muted/60 ml-2 flex min-w-0 shrink items-center gap-0.5 rounded-md pl-1"
    >
      <Button
        type="button"
        size="sm"
        variant="ghost"
        className="h-6 min-w-0 gap-1 px-1.5 text-xs"
        title={t`Suggested folder: ${folder}`}
        disabled={move.isPending}
        onClick={() => move.mutate(folder)}
      >
        <Folder className="size-3.5 shrink-0" aria-hidden="true" />
        <span className="truncate">
          <Trans>Move to {name}</Trans>
        </span>
      </Button>
      <Button
        type="button"
        size="icon"
        variant="ghost"
        className="size-6 shrink-0"
        aria-label={t`Dismiss the suggested folder`}
        onClick={() => clear(sessionId)}
      >
        <X className="size-3" aria-hidden="true" />
      </Button>
    </div>
  );
}
