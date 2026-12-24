import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";
import { convertFileSrc } from "@tauri-apps/api/core";
import { emit } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { writeImage } from "@tauri-apps/plugin-clipboard-manager";
import { save } from "@tauri-apps/plugin-dialog";

import { commands as capture, type CaptureEntry } from "@anlg/plugin-capture";
import { commands as opener } from "@anlg/plugin-opener2";
import { Button } from "@anlg/ui/components/ui/button";

import { CaptureEditor, imageFromBlob } from "./editor";
import { CAPTURE_EDITED_EVENT } from "./keys";
import { captureOnLinux } from "./system";
import { VideoEditor } from "./video";

import { localizeExternalMessage } from "~/i18n/external-messages";
import { useConfigValue, useConfigValues } from "~/shared/config";

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") {
    throw new Error(localizeExternalMessage(result.error));
  }
  return result.data;
}

function fileName(path: string) {
  return path.split("/").pop() ?? path;
}

function asDataUrl(blob: Blob) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

const close = () => void getCurrentWindow().close();

export function CaptureEditorWindow({ id }: { id: string }) {
  const { t } = useLingui();
  const closeAfterCopy = useConfigValue("capture_close_after_copy");
  const loaded = useQuery({
    queryKey: ["capture-editor", id],
    queryFn: async () => {
      const entry = unwrap(await capture.listCaptures()).find(
        (candidate) => candidate.id === id,
      );
      const video = entry?.kind === "video" && !captureOnLinux();
      if (!entry || (entry.kind !== "screenshot" && !video)) return null;
      void getCurrentWindow()
        .setTitle(fileName(entry.path))
        .catch((error) => console.error("[capture] title", error));
      if (video) return { entry, image: null };
      // Loaded as bytes, not as an <img> from another origin, so the
      // canvas can still be exported.
      const response = await fetch(convertFileSrc(entry.path));
      if (!response.ok) throw new Error(response.statusText);
      const image = await imageFromBlob(await response.blob());
      return { entry, image };
    },
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
  });

  if (loaded.isPending) {
    return <div className="bg-background h-screen w-screen" />;
  }
  if (!loaded.data) {
    return (
      <div className="bg-background text-foreground flex h-screen w-screen flex-col items-center justify-center gap-4 p-8 text-center">
        <p className="text-sm">
          {loaded.isError ? (
            <Trans>This capture could not be opened.</Trans>
          ) : (
            <Trans>This one is no longer in your captures.</Trans>
          )}
        </p>
        <Button variant="outline" onClick={close}>
          <Trans>Close</Trans>
        </Button>
      </div>
    );
  }

  const { entry, image } = loaded.data;
  if (!image) return <VideoEditorWindow entry={entry} />;
  const stem = fileName(entry.path).replace(/\.[^.]+$/u, "");
  const folder = entry.path.slice(0, entry.path.lastIndexOf("/"));

  return (
    <div className="h-screen w-screen">
      <CaptureEditor
        image={image}
        scale={entry.scale || 1}
        closeAfterCopy={closeAfterCopy}
        onCopy={async (png, edited) => {
          await writeImage(new Uint8Array(await png.arrayBuffer()));
          if (!closeAfterCopy) return;
          // The editor goes, and its marks with it: what was copied is kept
          // beside the capture, which stays as it was.
          if (edited) {
            const kept = unwrap(
              await capture.saveEdited(id, await asDataUrl(png), false, false),
            );
            await emit(CAPTURE_EDITED_EVENT, kept.id);
          }
          unwrap(await capture.closeCard(id));
        }}
        onSave={async (png) => {
          unwrap(
            await capture.saveEdited(id, await asDataUrl(png), true, false),
          );
          await emit(CAPTURE_EDITED_EVENT, id);
        }}
        onSaveAs={async (png) => {
          const dest = await save({
            title: t`Save the screenshot as`,
            defaultPath: `${folder}/${stem}.png`,
            filters: [{ name: "PNG", extensions: ["png"] }],
          });
          if (!dest) return false;
          unwrap(await capture.exportPng(dest, await asDataUrl(png)));
        }}
        onOpen={async (png) => {
          // A copy: the capture keeps its own picture, and an app that
          // saves over what it opened changes only the merged one.
          const merged = unwrap(
            await capture.saveEdited(id, await asDataUrl(png), false, false),
          );
          await emit(CAPTURE_EDITED_EVENT, merged.id);
          unwrap(await opener.openPath(merged.path, null));
        }}
        onClose={close}
      />
    </div>
  );
}

function VideoEditorWindow({ entry }: { entry: CaptureEntry }) {
  const { t } = useLingui();
  const closeAfterCopy = useConfigValue("capture_close_after_copy");
  const values = useConfigValues([
    "capture_record_fps",
    "capture_record_codec",
    "capture_gif_fps",
    "capture_gif_max_width",
  ] as const);
  const project = useQuery({
    queryKey: ["video-project", entry.id],
    queryFn: async () => unwrap(await capture.videoProject(entry.id)),
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
    refetchOnWindowFocus: false,
  });
  if (project.isPending) {
    return <div className="bg-background h-screen w-screen" />;
  }
  if (!project.data) {
    return (
      <p className="bg-background text-foreground flex h-screen w-screen items-center justify-center p-8 text-sm">
        {project.error?.message}
      </p>
    );
  }
  return (
    <div className="h-screen w-screen">
      <VideoEditor
        project={project.data}
        defaults={{
          fps: values.capture_record_fps,
          codec: values.capture_record_codec,
          gifFps: values.capture_gif_fps,
          gifMaxWidth: values.capture_gif_max_width,
        }}
        onSave={async (edit) => {
          unwrap(await capture.saveVideoEdit(entry.id, edit));
        }}
        exporting={{
          run: async (request) => {
            const made = unwrap(await capture.exportVideo(entry.id, request));
            if (made) await emit(CAPTURE_EDITED_EVENT, made.id);
            return made;
          },
          progress: async () => unwrap(await capture.exportProgress()),
          cancel: async () => {
            unwrap(await capture.cancelExport());
          },
          show: async (path) => {
            unwrap(await opener.revealItemInDir(path));
          },
          showLabel: t`Show in Finder`,
          copied: async () => {
            if (!closeAfterCopy) return;
            unwrap(await capture.closeCard(entry.id));
            close();
          },
        }}
      />
    </div>
  );
}
