import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import { buildTranscriptExportSegments } from "./export-data";
import { formatAgentPrompt, takeTranscriptSince } from "./live-copy";
import { getSessionTranscriptRenderRequest } from "./render-request-hooks";

import { copyTextToClipboard } from "~/session/components/note-input/header-shared";

// Where "Copy new" picks up, per meeting, for as long as the app runs.
const copiedWords = new Map<string, ReadonlySet<string>>();

export function LiveTranscriptCopyActions({
  sessionId,
}: {
  sessionId: string;
}) {
  const { t } = useLingui();
  const copy = useMutation({
    mutationFn: async (kind: "new" | "all" | "agent") => {
      const request = await getSessionTranscriptRenderRequest(sessionId);
      const segments = request
        ? await buildTranscriptExportSegments(request)
        : [];
      const since =
        (kind === "new" && copiedWords.get(sessionId)) || new Set<string>();
      const { text, copied: words } = takeTranscriptSince(segments, since);
      if (!text) {
        toast.info(
          kind === "new"
            ? t`Nothing new since your last copy`
            : t`Nothing transcribed yet`,
        );
        return;
      }

      const copied = await copyTextToClipboard(
        kind === "agent" ? formatAgentPrompt(text) : text,
        {
          success:
            kind === "agent"
              ? t`Prompt for an agent copied`
              : t`Transcript copied to clipboard`,
          error: t`Failed to copy transcript`,
        },
      );
      if (copied) {
        copiedWords.set(sessionId, words);
      }
    },
    onError: (error) => {
      console.error("Failed to copy transcript", error);
      toast.error(t`Failed to copy transcript`);
    },
  });

  return (
    <div className="note-column flex items-center justify-end gap-1 pt-2">
      <Button
        size="sm"
        variant="ghost"
        disabled={copy.isPending}
        title={t`Copy what was said since your last copy`}
        onClick={() => copy.mutate("new")}
      >
        <Trans>Copy new</Trans>
      </Button>
      <Button
        size="sm"
        variant="ghost"
        disabled={copy.isPending}
        onClick={() => copy.mutate("all")}
      >
        <Trans>Copy all</Trans>
      </Button>
      <Button
        size="sm"
        variant="ghost"
        disabled={copy.isPending}
        title={t`Copy the transcript with instructions for an AI agent`}
        onClick={() => copy.mutate("agent")}
      >
        <Trans>Copy for agent</Trans>
      </Button>
    </div>
  );
}
