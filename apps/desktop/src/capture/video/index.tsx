import { Trans, useLingui } from "@lingui/react/macro";
import { type ReactNode, useState } from "react";

import type { VideoEdit, VideoProject } from "@anlg/plugin-capture";
import {
  MagnifyingGlassPlus,
  Pause,
  Play,
  Scissors,
  SpeakerHigh,
  SpeakerX,
  Trash,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { TooltipProvider } from "@anlg/ui/components/ui/tooltip";
import { cn } from "@anlg/utils";

import { BackdropPanel, PanelSection, PanelSlider } from "../backdrop/panel";
import { RedoIcon, UndoIcon } from "../editor/icons";
import { shortcut, Tip } from "../editor/toolbar";
import { type ExportActions, ExportPanel } from "./export-panel";
import { editedDuration } from "./layout";
import { Preview } from "./preview";
import { clock, Timeline } from "./timeline";
import { TracksPanel } from "./tracks-panel";
import { useVideoEditor, type VideoEditorState } from "./use-video-editor";

export function VideoEditor({
  project,
  defaults,
  onSave,
  exporting,
}: {
  project: VideoProject;
  defaults: Parameters<typeof ExportPanel>[0]["defaults"];
  onSave: (edit: VideoEdit) => Promise<void>;
  exporting: ExportActions;
}) {
  const { t } = useLingui();
  const editor = useVideoEditor({ project, onSave });
  const [tab, setTab] = useState<"background" | "zoom" | "tracks" | "export">(
    "background",
  );
  // Choosing a zoom on the timeline opens its settings.
  const [shown, setShown] = useState(editor.selectedZoom !== undefined);
  if ((editor.selectedZoom !== undefined) !== shown) {
    setShown(editor.selectedZoom !== undefined);
    if (editor.selectedZoom) setTab("zoom");
  }
  const { edit } = editor;
  const tabs = [
    ["background", t`Background`],
    ["zoom", t`Zoom`],
    ["tracks", t`Tracks`],
    ["export", t`Export`],
  ] as const;

  return (
    <TooltipProvider>
      <div className="bg-background text-foreground flex h-full min-h-0 w-full flex-col select-none">
        <div className="flex min-h-0 flex-1">
          <div className="flex min-w-0 flex-1 flex-col">
            <Preview editor={editor} />
            <Controls editor={editor} />
          </div>
          <aside className="border-border bg-layer-1 flex w-80 shrink-0 flex-col border-l">
            <div
              role="tablist"
              aria-label={t`Video editor`}
              className="border-border flex shrink-0 gap-1 border-b p-2"
            >
              {tabs.map(([value, label]) => (
                <Button
                  key={value}
                  role="tab"
                  aria-selected={tab === value}
                  variant="ghost"
                  size="sm"
                  className={cn([
                    "flex-auto px-2",
                    tab === value && "before:bg-pressed",
                  ])}
                  onClick={() => setTab(value)}
                >
                  {label}
                </Button>
              ))}
            </div>
            <div className="min-h-0 flex-1 overflow-y-auto p-4">
              {tab === "background" && (
                <BackdropPanel
                  backdrop={edit.backdrop}
                  aspect={edit.aspect}
                  onChange={(change) => editor.preview({ ...edit, ...change })}
                  onDone={editor.settle}
                />
              )}
              {tab === "zoom" && <ZoomPanel editor={editor} />}
              {tab === "tracks" && <TracksPanel editor={editor} />}
              {/* Kept while hidden: an export goes on behind another tab. */}
              <div hidden={tab !== "export"}>
                <ExportPanel
                  editor={editor}
                  defaults={defaults}
                  actions={exporting}
                />
              </div>
            </div>
            {editor.saveError && (
              <p role="alert" className="text-destructive p-4 text-xs">
                {editor.saveError.message}
              </p>
            )}
          </aside>
        </div>
        <Timeline editor={editor} />
      </div>
    </TooltipProvider>
  );
}

function Control({
  label,
  keys,
  disabled,
  onClick,
  children,
}: {
  label: string;
  keys?: string;
  disabled?: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <Tip label={label} keys={keys}>
      <Button
        variant="ghost"
        size="icon"
        aria-label={label}
        disabled={disabled}
        onClick={onClick}
      >
        {children}
      </Button>
    </Tip>
  );
}

function Controls({ editor }: { editor: VideoEditorState }) {
  const { t } = useLingui();
  const { edit, playing } = editor;
  return (
    <div
      role="toolbar"
      aria-label={t`Playback`}
      className="border-border bg-layer-1 flex h-11 shrink-0 items-center gap-0.5 border-t px-3"
    >
      <Control
        label={t`Undo`}
        keys={shortcut("Z")}
        disabled={!editor.canUndo}
        onClick={editor.undo}
      >
        <UndoIcon className="size-4" />
      </Control>
      <Control
        label={t`Redo`}
        keys={shortcut("Z", true)}
        disabled={!editor.canRedo}
        onClick={editor.redo}
      >
        <RedoIcon className="size-4" />
      </Control>
      <div className="flex flex-1 items-center justify-center gap-3">
        <Control
          label={playing ? t`Pause` : t`Play`}
          keys={t`Space`}
          onClick={editor.toggle}
        >
          {playing ? <Pause className="size-4" /> : <Play className="size-4" />}
        </Control>
        <span className="text-muted-foreground text-xs tabular-nums">
          {clock(editor.editedTime)} / {clock(editedDuration(edit.clips))}
        </span>
      </div>
      <Control
        label={edit.muted ? t`Turn the sound on` : t`Turn the sound off`}
        onClick={() => editor.apply({ ...edit, muted: !edit.muted })}
      >
        {edit.muted ? (
          <SpeakerX className="size-4" />
        ) : (
          <SpeakerHigh className="size-4" />
        )}
      </Control>
      <Control
        label={t`Split here`}
        keys="S"
        disabled={!editor.canCut}
        onClick={editor.cut}
      >
        <Scissors className="size-4" />
      </Control>
      <Control
        label={t`Zoom here`}
        keys="Z"
        disabled={!editor.canZoomHere}
        onClick={editor.zoomHere}
      >
        <MagnifyingGlassPlus className="size-4" />
      </Control>
      <Control
        label={t`Delete what is selected`}
        keys="⌫"
        disabled={!editor.canRemove}
        onClick={editor.remove}
      >
        <Trash className="size-4" />
      </Control>
    </div>
  );
}

function ZoomPanel({ editor }: { editor: VideoEditorState }) {
  const { t } = useLingui();
  const { edit, selectedZoom, project } = editor;
  return (
    <div className="flex flex-col gap-5">
      {selectedZoom && (
        <PanelSection title={<Trans>Selected zoom</Trans>}>
          <PanelSlider
            label={t`Size`}
            value={selectedZoom.scale}
            min={1.1}
            max={5}
            step={0.1}
            format={(value) => `${value.toFixed(1)}×`}
            onChange={(scale) =>
              editor.preview({
                ...edit,
                zooms: edit.zooms.map((zoom) =>
                  zoom === selectedZoom ? { ...zoom, scale } : zoom,
                ),
              })
            }
            onDone={editor.settle}
          />
          <p className="text-muted-foreground text-xs">
            <Trans>
              Click the picture to choose where it closes in. Drag its edges on
              the timeline to change how long it lasts.
            </Trans>
          </p>
          <Button variant="outline" size="sm" onClick={editor.remove}>
            <Trash className="size-3.5" />
            <Trans>Delete zoom</Trans>
          </Button>
        </PanelSection>
      )}
      <PanelSection title={<Trans>Zooms</Trans>}>
        <Button
          variant="outline"
          disabled={!editor.canZoomHere}
          onClick={editor.zoomHere}
        >
          <Trans>Zoom here</Trans>
        </Button>
        <Button
          variant="outline"
          disabled={project.clicks.length === 0}
          onClick={editor.zoomOnClicks}
        >
          <Trans>Zoom on my clicks</Trans>
        </Button>
        <p className="text-muted-foreground text-xs">
          {project.clicks.length === 0 ? (
            <Trans>This recording has no clicks to zoom on.</Trans>
          ) : (
            <Trans>
              Closes in where you clicked while recording. It replaces the zooms
              on the timeline.
            </Trans>
          )}
        </p>
      </PanelSection>
    </div>
  );
}
