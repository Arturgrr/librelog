import { useLingui } from "@lingui/react/macro";
import { convertFileSrc } from "@tauri-apps/api/core";
import { useLayoutEffect, useRef, useState } from "react";

import { cn } from "@anlg/utils";

import { cssBackground, hasBackdrop, shaped, SHADOW } from "../backdrop/layout";
import { CameraLayer, ClicksLayer, KeysLayer, Sounds } from "./layers";
import { framePadding, videoFrame, viewport } from "./layout";
import { soundTracks } from "./tracks";
import type { VideoEditorState } from "./use-video-editor";

const PAD = 24;

/** What the export will show at the playhead. */
export function Preview({ editor }: { editor: VideoEditorState }) {
  const { t } = useLingui();
  const stage = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState({ width: 0, height: 0 });
  useLayoutEffect(() => {
    const element = stage.current;
    if (!element) return;
    const measure = () =>
      setRoom({ width: element.clientWidth, height: element.clientHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const { edit, size, time, selectedZoom, playing, project } = editor;
  const { parts } = project;
  // With the camera apart, the picture without it is under it.
  const apart = parts.screen !== null && parts.camera !== null;
  const sounds = soundTracks(parts).length > 1;
  const { backdrop } = edit;
  const on = hasBackdrop(backdrop);
  const shape = shaped(size, edit.aspect);
  const fit = Math.max(
    Math.min(
      (room.width - PAD * 2) / shape.width,
      (room.height - PAD * 2) / shape.height,
    ),
    0,
  );
  const output = { width: shape.width * fit, height: shape.height * fit };
  const frame = videoFrame(size, output, framePadding(edit));
  const side = Math.min(output.width, output.height);
  // A chosen zoom shows whole, to aim it.
  const aiming = selectedZoom && !playing;
  const view = aiming
    ? { x: 0, y: 0, width: 1, height: 1 }
    : viewport(edit.zooms, time);

  const aim = (event: React.PointerEvent<HTMLDivElement>) => {
    const rect = event.currentTarget.getBoundingClientRect();
    if (!selectedZoom || rect.width === 0 || rect.height === 0) return;
    const part = (value: number) => Math.min(Math.max(value, 0), 1);
    const x = part((event.clientX - rect.left) / rect.width);
    const y = part((event.clientY - rect.top) / rect.height);
    editor.preview({
      ...edit,
      zooms: edit.zooms.map((zoom) =>
        zoom === selectedZoom ? { ...zoom, x, y } : zoom,
      ),
    });
  };
  const box = selectedZoom && 1 / Math.max(selectedZoom.scale, 1);
  const corner = (focus: number, length: number) =>
    Math.min(Math.max(focus - length / 2, 0), 1 - length);

  return (
    <div
      ref={stage}
      className="bg-layer-2 relative flex min-h-0 flex-1 items-center justify-center overflow-hidden"
    >
      <Sounds editor={editor} picture={apart} />
      <div
        className="relative shrink-0 overflow-hidden bg-black"
        style={{
          ...output,
          background: on ? cssBackground(backdrop) : "#000000",
        }}
      >
        {backdrop.image && (
          <img
            src={convertFileSrc(backdrop.image)}
            alt=""
            className="absolute inset-0 size-full object-cover"
          />
        )}
        <div
          className="absolute overflow-hidden"
          style={{
            left: frame.x,
            top: frame.y,
            width: frame.width,
            height: frame.height,
            borderRadius: on
              ? backdrop.radius * Math.min(frame.width, frame.height)
              : 0,
            boxShadow:
              on && backdrop.shadow > 0
                ? `0 ${side * SHADOW.drop}px ${side * SHADOW.blur}px rgb(0 0 0 / ${backdrop.shadow * SHADOW.alpha})`
                : undefined,
          }}
        >
          <video
            ref={editor.video}
            src={convertFileSrc(apart ? parts.screen! : project.entry.path)}
            muted={edit.muted || sounds}
            playsInline
            preload="auto"
            aria-label={t`Recording`}
            className="block size-full origin-top-left"
            style={{
              transform: `scale(${1 / view.width}) translate(${-view.x * 100}%, ${-view.y * 100}%)`,
            }}
            onLoadedMetadata={(event) => editor.onLoaded(event.currentTarget)}
            onClick={() => !aiming && editor.toggle()}
          />
          {edit.showClicks && (
            <ClicksLayer editor={editor} view={view} frame={frame} />
          )}
          {apart && !edit.cameraHidden && (
            <CameraLayer editor={editor} path={parts.camera!} frame={frame} />
          )}
          {edit.showKeys && <KeysLayer editor={editor} frame={frame} />}
          {aiming && box && (
            <div
              className="absolute inset-0 cursor-crosshair touch-none"
              onPointerDown={(event) => {
                event.currentTarget.setPointerCapture?.(event.pointerId);
                aim(event);
              }}
              onPointerMove={(event) => {
                if (event.buttons & 1) aim(event);
              }}
              onPointerUp={editor.settle}
              onPointerCancel={editor.settle}
            >
              <div
                className={cn([
                  "pointer-events-none absolute rounded-sm outline-2 outline-white",
                  "shadow-[0_0_0_100vmax_rgb(0_0_0/0.45)]",
                ])}
                style={{
                  left: `${corner(selectedZoom.x, box) * 100}%`,
                  top: `${corner(selectedZoom.y, box) * 100}%`,
                  width: `${box * 100}%`,
                  height: `${box * 100}%`,
                }}
              />
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
