import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { convertFileSrc } from "@tauri-apps/api/core";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useState } from "react";

import type { Listed } from "@anlg/plugin-annotate";
import { commands as capture, type CaptureEntry } from "@anlg/plugin-capture";
import {
  Camera,
  Copy,
  FolderOpen,
  Highlighter,
  PencilSimple,
  Trash,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import { CAPTURES_QUERY_KEY } from "./keys";
import { type CaptureLibraryItem, useCaptureLibrary } from "./library";
import { openCaptureEditor, revealCapture, unwrap } from "./lifecycle";
import { captureOnLinux } from "./system";

import { annotateVideo, revealAnnotation } from "~/annotate/lifecycle";
import { useAnnotateStatus } from "~/annotate/state";
import { annotateAvailable } from "~/annotate/system";
import {
  addItemFolder,
  removeItemFolder,
  useItemFolders,
} from "~/folders/membership";
import { FolderPills } from "~/folders/picker";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { useConfigValue } from "~/shared/config";
import { useDateTimeText } from "~/shared/hooks/useDateTimeText";
import { DestructiveConfirmationDialog } from "~/shared/ui/destructive-confirmation-dialog";
import { IconButton } from "~/shared/ui/icon-button";
import { EmptyState, Page, PageHeader } from "~/shared/ui/page";
import { useCaptureText } from "~/sidebar/captures";
import { useLibrarySelection } from "~/sidebar/library-selection";

export function TabContentCaptures() {
  const { items, version, error } = useCaptureLibrary();
  const selectedId = useLibrarySelection((state) => state.captureId);
  const item = items.find(({ id }) => id === selectedId);

  if (!item) {
    return (
      <Page>
        <EmptyState
          icon={Camera}
          title={<Trans>Choose a capture</Trans>}
          description={
            error ? (
              localizeExternalMessage(error.message)
            ) : (
              <Trans>
                Your screenshots, recordings and annotations stay on this
                computer.
              </Trans>
            )
          }
        />
      </Page>
    );
  }
  return <CaptureDetail key={item.id} item={item} version={version} />;
}

function CaptureDetail({
  item,
  version,
}: {
  item: CaptureLibraryItem;
  version: number;
}) {
  const { t } = useLingui();
  const dateText = useDateTimeText();
  const { title, type } = useCaptureText()(item);
  const showFolders = useConfigValue("tag_captures_and_dictations");
  const folders = useItemFolders("capture").get(item.id) ?? [];
  const seconds =
    item.kind === "annotation"
      ? Math.max(1, Math.round(item.annotation.durationMs / 1000))
      : null;

  return (
    <Page wide>
      <PageHeader
        title={item.kind === "annotation" ? type : title}
        description={[
          type,
          dateText(item.time),
          seconds !== null && t`${seconds} s`,
        ]
          .filter(Boolean)
          .join(" · ")}
      >
        {item.kind === "annotation" ? (
          <AnnotationActions annotation={item.annotation} />
        ) : (
          <CaptureActions entry={item.capture} />
        )}
      </PageHeader>
      {showFolders ? (
        <FolderPills
          label={t`Folders of the capture`}
          folders={folders}
          onAdd={(path) => void addItemFolder("capture", item.id, path)}
          onRemove={(path) => void removeItemFolder("capture", item.id, path)}
        />
      ) : null}
      {item.kind === "annotation" ? (
        <>
          <CapturePicture
            src={convertFileSrc(item.annotation.contactSheet)}
            alt={t`Frames of the annotation`}
          />
          <p className="text-sm leading-relaxed whitespace-pre-wrap select-text">
            {item.annotation.narration || (
              <span className="text-muted-foreground">
                <Trans>Recorded without narration</Trans>
              </span>
            )}
          </p>
        </>
      ) : item.capture.kind === "video" ? (
        <video
          controls
          preload="metadata"
          src={`${convertFileSrc(item.capture.path)}?v=${version}`}
          aria-label={title}
          className="border-border bg-layer-2 max-h-[70vh] w-full rounded-lg border"
        />
      ) : (
        <CapturePicture
          src={`${convertFileSrc(item.capture.path)}?v=${version}`}
          alt={title}
        />
      )}
    </Page>
  );
}

function CapturePicture({ src, alt }: { src: string; alt: string }) {
  const [failed, setFailed] = useState(false);
  if (failed) {
    return (
      <p className="text-muted-foreground bg-layer-2 rounded-lg px-4 py-10 text-center text-sm">
        <Trans>The file is no longer available.</Trans>
      </p>
    );
  }
  return (
    <img
      src={src}
      alt={alt}
      onError={() => setFailed(true)}
      className="border-border bg-layer-2 max-h-[70vh] w-full rounded-lg border object-contain"
    />
  );
}

function AnnotationActions({ annotation }: { annotation: Listed }) {
  const { t } = useLingui();
  const text = annotation.summary || annotation.narration;
  const copy = useMutation({
    mutationFn: () => writeText(text),
    onSuccess: () => toast.success(t`Annotation copied`),
    onError: () => toast.error(t`Could not copy the annotation.`),
  });
  const reveal = useMutation({
    mutationFn: () => revealAnnotation(annotation.dir),
    onError: () => toast.error(t`Could not open the annotation's folder.`),
  });
  return (
    <>
      <Button
        variant="outline"
        disabled={!text || copy.isPending}
        onClick={() => copy.mutate()}
      >
        <Copy size={14} aria-hidden />
        <Trans>Copy</Trans>
      </Button>
      <IconButton label={t`Show in folder`} onClick={() => reveal.mutate()}>
        <FolderOpen size={15} />
      </IconButton>
    </>
  );
}

function CaptureActions({ entry }: { entry: CaptureEntry }) {
  const { t } = useLingui();
  const client = useQueryClient();
  const [confirming, setConfirming] = useState(false);
  const annotateOn = useConfigValue("annotate_enabled");
  const annotating = useAnnotateStatus((state) => state.phase !== "idle");
  const action = useMutation({
    mutationFn: async (
      kind: "edit" | "annotate" | "copy" | "show" | "delete",
    ) => {
      if (kind === "edit") return openCaptureEditor(entry.id);
      if (kind === "annotate") {
        const { clicks } = unwrap(await capture.videoProject(entry.id));
        return annotateVideo({ path: entry.path, clicks });
      }
      if (kind === "show") return revealCapture(entry.path);
      if (kind === "copy") return unwrap(await capture.copyCapture(entry.id));
      unwrap(await capture.deleteCapture(entry.id));
      setConfirming(false);
      await client.invalidateQueries({ queryKey: CAPTURES_QUERY_KEY });
    },
    onSuccess: (_, kind) => {
      if (kind === "copy") toast.success(t`Capture copied`);
    },
    onError: (error) => toast.error(localizeExternalMessage(error.message)),
  });
  const editable =
    entry.kind === "screenshot" ||
    (entry.kind === "video" && !captureOnLinux());

  return (
    <>
      <Button
        variant="outline"
        disabled={action.isPending}
        onClick={() => action.mutate("copy")}
      >
        <Copy size={14} aria-hidden />
        <Trans>Copy</Trans>
      </Button>
      {editable ? (
        <Button variant="outline" onClick={() => action.mutate("edit")}>
          <PencilSimple size={14} aria-hidden />
          <Trans>Edit</Trans>
        </Button>
      ) : null}
      {entry.kind === "video" && annotateOn && annotateAvailable() ? (
        <IconButton
          label={t`Turn into an annotation`}
          disabled={annotating || action.isPending}
          onClick={() => action.mutate("annotate")}
        >
          <Highlighter size={15} />
        </IconButton>
      ) : null}
      <IconButton
        label={captureOnLinux() ? t`Show in Files` : t`Show in Finder`}
        onClick={() => action.mutate("show")}
      >
        <FolderOpen size={15} />
      </IconButton>
      <IconButton label={t`Delete capture`} onClick={() => setConfirming(true)}>
        <Trash size={15} />
      </IconButton>
      <DestructiveConfirmationDialog
        open={confirming}
        onOpenChange={setConfirming}
        title={t`Delete this capture?`}
        description={t`Its file is deleted from this computer. This cannot be undone.`}
        confirmLabel={t`Delete`}
        isPending={action.isPending}
        onConfirm={() => action.mutate("delete")}
      />
    </>
  );
}
