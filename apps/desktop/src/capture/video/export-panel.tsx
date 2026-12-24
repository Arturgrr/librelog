import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";

import type { CaptureEntry, VideoExport } from "@anlg/plugin-capture";
import { DownloadSimple } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { Switch } from "@anlg/ui/components/ui/switch";

import { PanelSection } from "../backdrop/panel";
import { editedDuration, outputSize } from "./layout";
import { clock } from "./timeline";
import type { VideoEditorState } from "./use-video-editor";

export type ExportActions = {
  run: (request: VideoExport) => Promise<CaptureEntry | null>;
  progress: () => Promise<number | null>;
  cancel: () => Promise<void>;
  show: (path: string) => Promise<void>;
  showLabel: string;
  /** The export is on the clipboard, and the edit saved. */
  copied: () => Promise<void>;
};

function Options({
  label,
  value,
  options,
  onChange,
}: {
  label: string;
  value: string;
  options: { value: string; label: string }[];
  onChange: (value: string) => void;
}) {
  return (
    <div className="flex items-center justify-between gap-3">
      <span className="text-xs">{label}</span>
      <Select value={value} onValueChange={onChange}>
        <SelectTrigger aria-label={label} className="w-36">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {options.map((option) => (
            <SelectItem key={option.value} value={option.value}>
              {option.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  );
}

export function ExportPanel({
  editor,
  defaults,
  actions,
}: {
  editor: VideoEditorState;
  defaults: { fps: number; codec: string; gifFps: number; gifMaxWidth: number };
  actions: ExportActions;
}) {
  const { t } = useLingui();
  const { edit, size } = editor;
  const [output, setOutput] = useState<"mp4" | "gif">("mp4");
  const [height, setHeight] = useState("0");
  const [fps, setFps] = useState(defaults.fps === 60 ? "60" : "30");
  const [codec, setCodec] = useState(
    defaults.codec === "hevc" ? "hevc" : "h264",
  );
  const [copy, setCopy] = useState(false);
  const pixels = outputSize(size, edit, Number(height) || null);
  const gifWidth = Math.min(defaults.gifMaxWidth, pixels.width);

  const run = useMutation({
    mutationFn: async () => {
      editor.pause();
      const made = await actions.run({
        edit,
        output,
        ...pixels,
        fps: output === "gif" ? 30 : Number(fps),
        codec: codec === "hevc" ? "hevc" : "h264",
        gifFps: defaults.gifFps,
        gifMaxWidth: defaults.gifMaxWidth,
        copy,
      });
      if (made && copy) {
        await editor.flush();
        await actions.copied();
      }
      return made;
    },
  });
  const progress = useQuery({
    queryKey: ["video-export-progress"],
    queryFn: actions.progress,
    enabled: run.isPending,
    refetchInterval: 250,
    gcTime: 0,
  });
  const cancel = useMutation({ mutationFn: actions.cancel });
  const show = useMutation({ mutationFn: actions.show });
  const done = run.isPending ? (progress.data ?? null) : null;

  if (run.isPending) {
    return (
      <div className="flex flex-col gap-3">
        <p className="text-sm font-medium">
          {done === null ? (
            <Trans>Finishing…</Trans>
          ) : (
            <Trans>Exporting…</Trans>
          )}
        </p>
        <div
          role="progressbar"
          aria-label={t`Export`}
          aria-valuenow={done === null ? undefined : Math.round(done * 100)}
          className="bg-layer-3 h-1.5 overflow-hidden rounded-full"
        >
          <div
            className="bg-contrast h-full rounded-full transition-[width] duration-200"
            style={{ width: `${(done ?? 1) * 100}%` }}
          />
        </div>
        <Button
          variant="outline"
          disabled={cancel.isPending || done === null}
          onClick={() => cancel.mutate()}
        >
          <Trans>Cancel</Trans>
        </Button>
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-5">
      <PanelSection title={<Trans>File</Trans>}>
        <Options
          label={t`Format`}
          value={output}
          options={[
            { value: "mp4", label: "MP4" },
            { value: "gif", label: "GIF" },
          ]}
          onChange={(next) => setOutput(next === "gif" ? "gif" : "mp4")}
        />
        {output === "mp4" && (
          <>
            <Options
              label={t`Resolution`}
              value={height}
              options={[
                { value: "0", label: t`Original` },
                { value: "2160", label: "4K" },
                { value: "1440", label: "1440p" },
                { value: "1080", label: "1080p" },
                { value: "720", label: "720p" },
              ]}
              onChange={setHeight}
            />
            <Options
              label={t`Frame rate`}
              value={fps}
              options={[
                { value: "30", label: t`30 fps` },
                { value: "60", label: t`60 fps` },
              ]}
              onChange={setFps}
            />
            <Options
              label={t`Compression`}
              value={codec}
              options={[
                { value: "h264", label: "H.264" },
                { value: "hevc", label: "HEVC (H.265)" },
              ]}
              onChange={setCodec}
            />
          </>
        )}
        <label className="flex items-center justify-between gap-3 text-xs">
          <Trans>Copy to the clipboard</Trans>
          <Switch checked={copy} onCheckedChange={setCopy} />
        </label>
      </PanelSection>
      <p className="text-muted-foreground text-xs tabular-nums">
        {output === "gif"
          ? `${gifWidth} × ${Math.round((gifWidth * pixels.height) / pixels.width)}`
          : `${pixels.width} × ${pixels.height}`}
        {" · "}
        {clock(editedDuration(edit.clips))}
      </p>
      <Button onClick={() => run.mutate()}>
        <DownloadSimple className="size-4" />
        <Trans>Export</Trans>
      </Button>
      <p className="text-muted-foreground text-xs">
        <Trans>
          The export is a new file beside the recording, which stays as it is.
        </Trans>
      </p>
      {run.isError && (
        <p role="alert" className="text-destructive text-xs">
          {run.error.message}
        </p>
      )}
      {run.data && (
        <div role="status" className="flex flex-col gap-2">
          <p className="text-xs font-medium">
            <Trans>Exported</Trans>
          </p>
          <p className="text-muted-foreground text-xs break-all">
            {run.data.path.split("/").pop()}
          </p>
          <Button
            variant="outline"
            onClick={() => run.data && show.mutate(run.data.path)}
          >
            {actions.showLabel}
          </Button>
        </div>
      )}
    </div>
  );
}
