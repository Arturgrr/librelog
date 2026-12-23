import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useState } from "react";
import { Streamdown } from "streamdown";

import { Copy } from "@anlg/ui/components/icons";
import { streamdownIcons } from "@anlg/ui/components/streamdown-icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { toast } from "@anlg/ui/components/ui/toast";
import { cn } from "@anlg/utils";

import {
  GENERATED_DOCUMENT_KINDS,
  type GeneratedDocumentKind,
  generateMeetingDocument,
} from "./model";
import { saveGeneratedDocument, useGeneratedDocuments } from "./queries";

import { useLanguageModel } from "~/ai/hooks";
import { loadSessionContentSnapshot } from "~/session/content-queries";

/**
 * Documents written from a meeting (a memo, a decision memo and a follow-up
 * email), each kept with its earlier versions.
 */
export function GeneratedDocumentsDialog({
  sessionId,
  open,
  onOpenChange,
}: {
  sessionId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t, i18n } = useLingui();
  const model = useLanguageModel(sessionId);
  const documents = useGeneratedDocuments(sessionId);
  const [kind, setKind] = useState<GeneratedDocumentKind>("memo");
  const [versionId, setVersionId] = useState<string | null>(null);
  const versions = documents[kind] ?? [];
  const shown =
    versions.find((version) => version.id === versionId) ??
    versions[versions.length - 1];
  const labels: Record<GeneratedDocumentKind, string> = {
    memo: t`Memo`,
    decision_memo: t`Decision memo`,
    follow_up: t`Follow-up email`,
  };
  const time = new Intl.DateTimeFormat(i18n.locale, {
    dateStyle: "medium",
    timeStyle: "short",
  });

  const generate = useMutation({
    mutationFn: async (target: GeneratedDocumentKind) => {
      if (!model) throw new Error(t`Choose an AI model in Settings first.`);
      const snapshot = await loadSessionContentSnapshot(sessionId);
      if (!snapshot) throw new Error(t`This note could not be read.`);
      const text = await generateMeetingDocument({
        kind: target,
        snapshot,
        model,
      });
      await saveGeneratedDocument(sessionId, target, text);
    },
    onSuccess: () => setVersionId(null),
    onError: (error) =>
      toast.error(t`The document could not be written`, {
        description: error.message,
      }),
  });

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="flex max-h-[min(640px,calc(100vh-80px))] w-full max-w-2xl flex-col gap-4 overflow-hidden">
        <DialogHeader>
          <DialogTitle className="text-base">
            <Trans>Documents</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              Written by your AI model from this meeting's summary, notes and
              transcript. Each new version is kept, so you can go back.
            </Trans>
          </DialogDescription>
        </DialogHeader>

        <div role="tablist" className="flex flex-wrap gap-1">
          {GENERATED_DOCUMENT_KINDS.map((entry) => (
            <button
              key={entry}
              type="button"
              role="tab"
              aria-selected={entry === kind}
              className={cn([
                "rounded-md px-2.5 py-1 text-xs font-medium",
                entry === kind
                  ? "bg-muted text-foreground"
                  : "text-muted-foreground hover:bg-muted/60",
              ])}
              onClick={() => {
                setKind(entry);
                setVersionId(null);
              }}
            >
              {labels[entry]}
            </button>
          ))}
        </div>

        <div className="border-border scrollbar-soft min-h-40 flex-1 overflow-y-auto rounded-md border p-4 text-sm">
          {shown ? (
            <Streamdown
              icons={streamdownIcons}
              className="overflow-wrap-anywhere min-w-0"
              linkSafety={{ enabled: false }}
            >
              {shown.text}
            </Streamdown>
          ) : (
            <p className="text-muted-foreground py-6 text-center text-xs">
              {generate.isPending ? (
                <Trans>Writing…</Trans>
              ) : (
                <Trans>Not written yet.</Trans>
              )}
            </p>
          )}
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2">
          {versions.length > 1 && shown ? (
            <Select value={shown.id} onValueChange={setVersionId}>
              <SelectTrigger
                aria-label={t`Version`}
                className="h-8 w-56 text-xs"
              >
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {versions
                  .slice()
                  .reverse()
                  .map((version) => (
                    <SelectItem key={version.id} value={version.id}>
                      {time.format(new Date(version.at))}
                    </SelectItem>
                  ))}
              </SelectContent>
            </Select>
          ) : (
            <span />
          )}
          <div className="flex gap-2">
            <Button
              variant="outline"
              size="sm"
              disabled={!shown}
              onClick={() =>
                void navigator.clipboard
                  .writeText(shown?.text ?? "")
                  .then(() => toast.success(t`Copied`))
              }
            >
              <Copy className="size-4" />
              <Trans>Copy</Trans>
            </Button>
            <Button
              size="sm"
              disabled={generate.isPending || !model}
              onClick={() => generate.mutate(kind)}
            >
              {generate.isPending ? (
                <Trans>Writing…</Trans>
              ) : shown ? (
                <Trans>Write a new version</Trans>
              ) : (
                <Trans>Write</Trans>
              )}
            </Button>
          </div>
        </div>
        {!model && (
          <p className="text-muted-foreground text-xs" role="status">
            <Trans>Choose an AI model in Settings to write documents.</Trans>
          </p>
        )}
      </DialogContent>
    </Dialog>
  );
}
