import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";

import {
  appendDroppedRecording,
  importDroppedRecording,
  type QueuedRecording,
} from "@anlg/plugin-db";
import { Waveform } from "@anlg/ui/components/icons";
import { toast } from "@anlg/ui/components/ui/toast";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";
import { cn } from "@anlg/utils";

import { isAudioUploadFile } from "~/stt/useUploadFile";

// Big enough to keep the round trips few, small enough to keep each base64
// message well under what the IPC handles comfortably.
const CHUNK_BYTES = 4 * 1024 * 1024;

export function chunkRanges(size: number, chunkBytes = CHUNK_BYTES) {
  const ranges: Array<[number, number]> = [];
  for (let start = 0; start < size; start += chunkBytes) {
    ranges.push([start, Math.min(size, start + chunkBytes)]);
  }
  return ranges;
}

function hasFiles(event: DragEvent) {
  return event.dataTransfer?.types.includes("Files") ?? false;
}

function readBase64(blob: Blob) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const url = String(reader.result);
      resolve(url.slice(url.indexOf(",") + 1));
    };
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

async function queueDroppedRecording(file: File): Promise<QueuedRecording> {
  const uploadId = crypto.randomUUID();
  const ranges = chunkRanges(file.size);
  for (const [index, [start, end]] of ranges.entries()) {
    await appendDroppedRecording({
      uploadId,
      fileName: file.name,
      chunk: await readBase64(file.slice(start, end)),
      first: index === 0,
    });
  }
  return importDroppedRecording({
    uploadId,
    fileName: file.name,
    folderPath: null,
  });
}

/**
 * Audio or video dropped anywhere in the main window that nothing else takes,
 * such as an open note, becomes its own note: it joins the recording import
 * queue, which transcribes and summarizes it in the background.
 */
export function WindowRecordingDrop() {
  const { t } = useLingui();
  const [active, setActive] = useState(false);

  const queue = async (files: File[]) => {
    const results = await Promise.all(
      files.map((file) =>
        queueDroppedRecording(file).catch(
          (error: unknown): QueuedRecording => ({
            source: file.name,
            meeting_id: null,
            error: String(error),
          }),
        ),
      ),
    );
    const failed = results.filter((result) => result.error);
    const queued = results.length - failed.length;
    if (queued > 0) {
      toast.success(
        queued === 1
          ? t`1 recording queued. It becomes a note once it's transcribed.`
          : t`${queued} recordings queued. Each becomes a note once it's transcribed.`,
      );
    }
    for (const result of failed) {
      const name = result.source;
      toast.error(t`Could not import ${name}: ${result.error ?? ""}`);
    }
  };

  useMountEffect(() => {
    // The drop is handled as it bubbles to the window, after the page's own
    // handlers: a note or the editor that takes it prevents its default
    // first, or stops it, and is left alone. The hint follows the drag in the
    // capture phase, which a stopped drop still passes through.
    let depth = 0;
    const onEnter = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      depth += 1;
      setActive(true);
    };
    const onLeave = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      depth = Math.max(0, depth - 1);
      if (depth === 0) setActive(false);
    };
    const onOver = (event: DragEvent) => {
      if (!hasFiles(event) || event.defaultPrevented) return;
      event.preventDefault();
      if (event.dataTransfer) event.dataTransfer.dropEffect = "copy";
    };
    const onDropCapture = () => {
      depth = 0;
      setActive(false);
    };
    const onDrop = (event: DragEvent) => {
      if (!hasFiles(event) || event.defaultPrevented) return;
      event.preventDefault();
      const files = Array.from(event.dataTransfer?.files ?? []).filter(
        isAudioUploadFile,
      );
      if (files.length > 0) void queue(files);
    };

    window.addEventListener("dragenter", onEnter, true);
    window.addEventListener("dragleave", onLeave, true);
    window.addEventListener("drop", onDropCapture, true);
    window.addEventListener("dragover", onOver);
    window.addEventListener("drop", onDrop);
    return () => {
      window.removeEventListener("dragenter", onEnter, true);
      window.removeEventListener("dragleave", onLeave, true);
      window.removeEventListener("drop", onDropCapture, true);
      window.removeEventListener("dragover", onOver);
      window.removeEventListener("drop", onDrop);
    };
  });

  return (
    <div
      role="status"
      aria-hidden={!active}
      className={cn([
        "pointer-events-none fixed inset-x-0 bottom-6 z-50 flex justify-center transition-opacity",
        active ? "opacity-100" : "opacity-0",
      ])}
    >
      <div className="border-border/70 bg-card/95 text-foreground flex items-center gap-3 rounded-md border px-4 py-3 shadow-sm">
        <Waveform className="text-muted-foreground size-5 shrink-0" />
        <p className="text-sm">
          <Trans>
            Drop audio or video outside a note to transcribe it as a new note
          </Trans>
        </p>
      </div>
    </div>
  );
}
