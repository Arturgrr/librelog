import { useLingui } from "@lingui/react/macro";
import { convertFileSrc } from "@tauri-apps/api/core";
import { type RefObject, useEffect, useRef } from "react";

import type { CameraPlace } from "@anlg/plugin-capture";
import { focusRingClassName } from "@anlg/ui/lib/focus-ring";
import { cn } from "@anlg/utils";

import type { Rect } from "../editor/model";
import {
  cameraAt,
  clickRadius,
  clicksAt,
  KEYS,
  keysAt,
  moveCamera,
  resizeCamera,
  RING,
  type SoundTrack,
  soundTracks,
  volumeOf,
} from "./tracks";
import type { VideoEditorState } from "./use-video-editor";

/** Further than this from the picture, a track is put back with it. */
const DRIFT_S = 0.12;

/** Plays `media` along with the editor's movie. */
function useFollow(
  media: RefObject<HTMLMediaElement | null>,
  editor: VideoEditorState,
) {
  const { video, playing, time } = editor;
  // Every frame while it plays: the clock moves `time`.
  useEffect(() => {
    const element = media.current;
    const at = video.current?.currentTime;
    if (!element || at === undefined) return;
    if (!playing && !element.paused) element.pause();
    if (element.seeking) return;
    const drift = Math.abs(element.currentTime - at);
    if (drift > (playing ? DRIFT_S : 0.001)) element.currentTime = at;
    if (playing && element.paused && !element.ended)
      void element.play().catch(() => undefined);
  }, [media, video, playing, time]);
}

function useVolume(
  media: RefObject<HTMLMediaElement | null>,
  editor: VideoEditorState,
  track: SoundTrack,
) {
  const volume = volumeOf(editor.edit, track);
  useEffect(() => {
    if (media.current) media.current.volume = Math.min(Math.max(volume, 0), 1);
  }, [media, volume]);
}

/**
 * What is heard: the two tracks a recording kept apart, or its movie's own
 * sound, which plays beside the picture when the `picture` alone has none.
 */
export function Sounds({
  editor,
  picture,
}: {
  editor: VideoEditorState;
  picture: boolean;
}) {
  const { parts, entry } = editor.project;
  if (soundTracks(parts).length > 1)
    return (
      <>
        <Sound editor={editor} track="microphone" path={parts.microphone!} />
        <Sound editor={editor} track="system" path={parts.system!} />
      </>
    );
  return picture ? (
    <Sound editor={editor} track="sound" path={entry.path} />
  ) : (
    <MovieVolume editor={editor} />
  );
}

function MovieVolume({ editor }: { editor: VideoEditorState }) {
  useVolume(editor.video, editor, "sound");
  return null;
}

function Sound({
  editor,
  track,
  path,
}: {
  editor: VideoEditorState;
  track: SoundTrack;
  path: string;
}) {
  const audio = useRef<HTMLAudioElement>(null);
  useFollow(audio, editor);
  useVolume(audio, editor, track);
  return <audio ref={audio} src={convertFileSrc(path)} preload="auto" />;
}

/** The camera where the export draws it: drag it to move or resize it. */
export function CameraLayer({
  editor,
  path,
  frame,
}: {
  editor: VideoEditorState;
  path: string;
  frame: Rect;
}) {
  const { t } = useLingui();
  const video = useRef<HTMLVideoElement>(null);
  useFollow(video, editor);
  const grab = useRef<{
    place: CameraPlace;
    x: number;
    y: number;
    resize: boolean;
  } | null>(null);
  const { edit, project, size, time } = editor;
  const place = cameraAt(project.cameraMoves, edit.camera, time);
  if (!place || frame.width === 0) return null;

  const start = (resize: boolean) => (event: React.PointerEvent) => {
    event.stopPropagation();
    if (event.button !== 0) return;
    event.currentTarget.setPointerCapture?.(event.pointerId);
    editor.pause();
    grab.current = { place, x: event.clientX, y: event.clientY, resize };
  };
  const move = (event: React.PointerEvent) => {
    const held = grab.current;
    if (!held) return;
    event.stopPropagation();
    const dx = (event.clientX - held.x) / frame.width;
    const dy = (event.clientY - held.y) / frame.height;
    // The centre stays put, so a corner moves half as much as it grows.
    const camera = held.resize
      ? resizeCamera(held.place, size, {
          height:
            held.place.height +
            2 * Math.max(dy, dx * (size.width / size.height)),
        })
      : moveCamera(held.place, dx, dy);
    editor.preview({ ...edit, camera });
  };
  const end = () => {
    if (!grab.current) return;
    grab.current = null;
    editor.settle();
  };
  const handlers = {
    onPointerMove: move,
    onPointerUp: end,
    onPointerCancel: end,
  };
  return (
    <div
      className="group absolute"
      style={{
        left: `${place.x * 100}%`,
        top: `${place.y * 100}%`,
        width: `${place.width * 100}%`,
        height: `${place.height * 100}%`,
      }}
    >
      <button
        type="button"
        aria-label={t`Camera. Drag it, or use the arrow keys, to move it.`}
        className={cn([
          "block size-full cursor-grab touch-none overflow-hidden active:cursor-grabbing",
          focusRingClassName,
        ])}
        style={{
          borderRadius:
            place.radius *
            Math.min(place.width * frame.width, place.height * frame.height),
        }}
        onPointerDown={start(false)}
        {...handlers}
        onKeyDown={(event) => {
          const step = event.shiftKey ? 0.05 : 0.01;
          const by = {
            ArrowLeft: [-step, 0],
            ArrowRight: [step, 0],
            ArrowUp: [0, -step],
            ArrowDown: [0, step],
          }[event.key];
          if (!by) return;
          event.preventDefault();
          editor.apply({ ...edit, camera: moveCamera(place, by[0], by[1]) });
        }}
      >
        {/* Mirrored, as the bubble was on the screen. */}
        <video
          ref={video}
          src={convertFileSrc(path)}
          muted
          playsInline
          preload="auto"
          className="pointer-events-none size-full -scale-x-100 object-cover"
        />
      </button>
      <span
        aria-hidden
        className={cn([
          "bg-background border-ring absolute -right-1.5 -bottom-1.5 size-3 touch-none rounded-full border-2",
          "cursor-nwse-resize opacity-0 group-focus-within:opacity-100 group-hover:opacity-100",
        ])}
        onPointerDown={start(true)}
        {...handlers}
      />
    </div>
  );
}

/** A ring where each click was, following the zoom. */
export function ClicksLayer({
  editor,
  view,
  frame,
}: {
  editor: VideoEditorState;
  view: Rect;
  frame: Rect;
}) {
  const side = Math.min(frame.width, frame.height);
  const line = Math.max(RING.line * side, 1);
  return (
    <svg
      aria-hidden
      className="pointer-events-none absolute inset-0 size-full fill-none"
    >
      {clicksAt(editor.project.clicks, editor.time).map(
        ({ click, progress }) => {
          const circle = {
            cx: ((click.x - view.x) / view.width) * frame.width,
            cy: ((click.y - view.y) / view.height) * frame.height,
            r: clickRadius(progress) * side,
          };
          const alpha = RING.alpha * (1 - progress);
          return (
            <g key={`${click.tMs}-${click.x}-${click.y}`}>
              <circle
                {...circle}
                className="stroke-black"
                strokeWidth={2 * line}
                strokeOpacity={alpha * RING.edge}
              />
              <circle
                {...circle}
                className="stroke-white"
                strokeWidth={line}
                strokeOpacity={alpha}
              />
            </g>
          );
        },
      )}
    </svg>
  );
}

export function KeysLayer({
  editor,
  frame,
}: {
  editor: VideoEditorState;
  frame: Rect;
}) {
  const shown = keysAt(editor.project.keys, editor.time);
  if (!shown) return null;
  const side = Math.min(frame.width, frame.height);
  const size = KEYS.size * side;
  return (
    <div
      className="pointer-events-none absolute left-1/2 -translate-x-1/2 text-white"
      style={{
        bottom: KEYS.below * side,
        padding: KEYS.padding * size,
        borderRadius: KEYS.radius * size,
        fontSize: size,
        lineHeight: 1,
        opacity: shown.alpha,
        background: `rgb(0 0 0 / ${KEYS.alpha})`,
      }}
    >
      {shown.keys.join(" ")}
    </div>
  );
}
