import { Trans, useLingui } from "@lingui/react/macro";
import type { ReactNode } from "react";

import { SpeakerHigh, SpeakerX } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Switch } from "@anlg/ui/components/ui/switch";
import { cn } from "@anlg/utils";

import { PanelSection, PanelSlider } from "../backdrop/panel";
import {
  cameraAt,
  type CameraShape,
  cameraShape,
  LARGEST,
  resizeCamera,
  type SoundTrack,
  soundTracks,
  volumeOf,
  withVolume,
} from "./tracks";
import type { VideoEditorState } from "./use-video-editor";

const percent = (value: number) => `${Math.round(value * 100)}%`;

/** The sounds, the camera and the clicks and shortcuts drawn on the movie. */
export function TracksPanel({ editor }: { editor: VideoEditorState }) {
  const { t } = useLingui();
  const { edit, project } = editor;
  const names: Record<SoundTrack, string> = {
    sound: t`Sound`,
    microphone: t`Microphone`,
    system: t`System sound`,
  };
  return (
    <div className="flex flex-col gap-5">
      <PanelSection title={<Trans>Sound</Trans>}>
        {soundTracks(project.parts).map((track) => {
          const volume = volumeOf(edit, track);
          const name = names[track];
          return (
            <div key={track} className="flex items-end gap-2">
              <div className="min-w-0 flex-1">
                <PanelSlider
                  label={name}
                  value={volume}
                  max={1}
                  format={percent}
                  onChange={(value) =>
                    editor.preview(withVolume(edit, track, value))
                  }
                  onDone={editor.settle}
                />
              </div>
              <Button
                variant="ghost"
                size="icon"
                aria-pressed={volume === 0}
                aria-label={t`Mute ${name}`}
                onClick={() =>
                  editor.apply(withVolume(edit, track, volume === 0 ? 1 : 0))
                }
              >
                {volume === 0 ? (
                  <SpeakerX className="size-4" />
                ) : (
                  <SpeakerHigh className="size-4" />
                )}
              </Button>
            </div>
          );
        })}
        {soundTracks(project.parts).length === 1 && (
          <p className="text-muted-foreground text-xs">
            <Trans>
              Recordings with both the microphone and the system sound have a
              control for each.
            </Trans>
          </p>
        )}
      </PanelSection>
      <CameraSection editor={editor} />
      <PanelSection title={<Trans>Clicks and shortcuts</Trans>}>
        <Toggle
          label={<Trans>Show clicks</Trans>}
          checked={edit.showClicks}
          disabled={project.clicks.length === 0}
          onChange={(showClicks) => editor.apply({ ...edit, showClicks })}
        />
        <Toggle
          label={<Trans>Show shortcuts</Trans>}
          checked={edit.showKeys}
          disabled={project.keys.length === 0}
          onChange={(showKeys) => editor.apply({ ...edit, showKeys })}
        />
        {project.keys.length === 0 && (
          <p className="text-muted-foreground text-xs">
            <Trans>
              This recording has no shortcuts. Turn on Keep the shortcuts I use
              in Settings › Captures before recording.
            </Trans>
          </p>
        )}
      </PanelSection>
    </div>
  );
}

function Toggle({
  label,
  checked,
  disabled,
  onChange,
}: {
  label: ReactNode;
  checked: boolean;
  disabled?: boolean;
  onChange: (checked: boolean) => void;
}) {
  return (
    <label className="flex items-center justify-between gap-3 text-sm">
      {label}
      <Switch
        checked={checked}
        disabled={disabled}
        onCheckedChange={onChange}
      />
    </label>
  );
}

function CameraSection({ editor }: { editor: VideoEditorState }) {
  const { t } = useLingui();
  const { edit, project, size, time } = editor;
  if (!project.parts.camera) return null;
  const place = cameraAt(project.cameraMoves, edit.camera, time);
  const shapes: [CameraShape, string][] = [
    ["circle", t`Circle`],
    ["rounded", t`Rounded`],
    ["square", t`Square`],
    ["wide", t`Wide`],
  ];
  return (
    <PanelSection title={<Trans>Camera</Trans>}>
      <Toggle
        label={<Trans>Show the camera</Trans>}
        checked={!edit.cameraHidden}
        onChange={(on) => editor.apply({ ...edit, cameraHidden: !on })}
      />
      {place && !edit.cameraHidden && (
        <>
          <PanelSlider
            label={t`Size`}
            value={place.height}
            min={0.08}
            max={LARGEST}
            format={percent}
            onChange={(height) =>
              editor.preview({
                ...edit,
                camera: resizeCamera(place, size, { height }),
              })
            }
            onDone={editor.settle}
          />
          <div
            role="group"
            aria-label={t`Camera shape`}
            className="grid grid-cols-2 gap-1"
          >
            {shapes.map(([shape, label]) => {
              const chosen = cameraShape(place, size) === shape;
              return (
                <Button
                  key={shape}
                  variant="ghost"
                  size="sm"
                  aria-pressed={chosen}
                  className={cn([chosen && "before:bg-pressed"])}
                  onClick={() =>
                    editor.apply({
                      ...edit,
                      camera: resizeCamera(place, size, { shape }),
                    })
                  }
                >
                  {label}
                </Button>
              );
            })}
          </div>
          <p className="text-muted-foreground text-xs">
            <Trans>
              Drag the camera on the picture to move it. It then stays there for
              the whole recording.
            </Trans>
          </p>
          <Button
            variant="outline"
            size="sm"
            disabled={!edit.camera}
            onClick={() => editor.apply({ ...edit, camera: null })}
          >
            <Trans>Back to how it was recorded</Trans>
          </Button>
        </>
      )}
    </PanelSection>
  );
}
