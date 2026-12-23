import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { convertFileSrc } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useState } from "react";

import { commands as opener } from "@anlg/plugin-opener2";
import { Check, Copy, FolderOpen } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { AnnotationReviewPanel } from "./annotation-review";
import type { AnnotationEntry } from "./unified";

export function AnnotationItem({
  annotation,
  formatDate,
}: {
  annotation: AnnotationEntry;
  formatDate: Intl.DateTimeFormat;
}) {
  const { t } = useLingui();
  const [thumbnailFailed, setThumbnailFailed] = useState(false);
  const copy = useMutation({
    mutationFn: () => writeText(annotation.summary || annotation.narration),
  });
  const reveal = useMutation({
    mutationFn: async () => {
      const result = await opener.revealItemInDir(annotation.dir);
      if (result.status === "error") throw new Error(String(result.error));
    },
  });
  const createdAt = new Date(annotation.createdAtMs);
  const seconds = Math.max(1, Math.round(annotation.durationMs / 1000));

  return (
    <li className="border-border flex items-start gap-3 rounded-lg border p-3">
      {!thumbnailFailed && (
        <img
          src={convertFileSrc(annotation.contactSheet)}
          alt=""
          className="bg-muted h-14 w-24 flex-none rounded object-cover"
          onError={() => setThumbnailFailed(true)}
        />
      )}
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <span className="text-muted-foreground flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
          <time dateTime={createdAt.toISOString()}>
            {formatDate.format(createdAt)}
          </time>
          <span className="bg-muted rounded px-1.5 py-0.5 font-medium">
            <Trans>Annotation</Trans>
          </span>
          <span>
            <Trans>{seconds} s</Trans>
          </span>
        </span>
        <p className="line-clamp-2 text-sm">
          {annotation.narration || (
            <span className="text-muted-foreground">
              <Trans>Recorded without narration</Trans>
            </span>
          )}
        </p>
        <AnnotationReviewPanel annotation={annotation} />
        {(copy.isError || reveal.isError) && (
          <p role="alert" className="text-destructive text-xs">
            {copy.isError ? (
              <Trans>Could not copy the annotation.</Trans>
            ) : (
              <Trans>Could not open the annotation's folder.</Trans>
            )}
          </p>
        )}
      </div>
      <div className="flex flex-none items-center gap-1">
        <Button
          variant="ghost"
          size="icon"
          className="size-7"
          aria-label={t`Copy annotation summary`}
          title={t`Copy annotation summary`}
          disabled={!annotation.summary && !annotation.narration}
          onClick={() => copy.mutate()}
        >
          {copy.isSuccess ? (
            <Check className="size-3.5" aria-hidden="true" />
          ) : (
            <Copy className="size-3.5" aria-hidden="true" />
          )}
        </Button>
        <Button
          variant="ghost"
          size="icon"
          className="size-7"
          aria-label={t`Show in folder`}
          title={t`Show in folder`}
          onClick={() => reveal.mutate()}
        >
          <FolderOpen className="size-3.5" aria-hidden="true" />
        </Button>
      </div>
    </li>
  );
}
