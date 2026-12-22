import { useMutation } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";

import type { VideoEdit, VideoProject } from "@anlg/plugin-capture";

import { commit, createHistory, redo, undo } from "../editor/history";
import {
  addZoom,
  dragSpan,
  editedTime,
  emptyEdit,
  playable,
  split,
  zoomsOnClicks,
} from "./layout";

export type Selection = { track: "clips" | "zooms"; index: number } | null;

const SAVE_AFTER = 600;

function isEditable(target: EventTarget | null) {
  return (
    target instanceof HTMLElement &&
    (target.tagName === "TEXTAREA" ||
      (target.tagName === "INPUT" &&
        (target as HTMLInputElement).type !== "range") ||
      target.isContentEditable)
  );
}

export function useVideoEditor({
  project,
  onSave,
}: {
  project: VideoProject;
  onSave: (edit: VideoEdit) => Promise<void>;
}) {
  const video = useRef<HTMLVideoElement>(null);
  // A recovered recording's entry has no length or size: the file says them.
  const [loaded, setLoaded] = useState<{
    duration: number;
    width: number;
    height: number;
  } | null>(null);
  const duration = project.entry.durationMs || loaded?.duration || 0;
  const size = {
    width: project.entry.width || loaded?.width || 16,
    height: project.entry.height || loaded?.height || 9,
  };

  const [history, setHistory] = useState(() =>
    createHistory(project.edit ?? emptyEdit(project.entry.durationMs)),
  );
  // What a drag or a slider shows before it is let go.
  const [draft, setDraft] = useState<VideoEdit | null>(null);
  const draftRef = useRef<VideoEdit | null>(null);
  const edit = draft ?? history.present;
  const [selection, setSelection] = useState<Selection>(null);
  const [time, setTime] = useState(0);
  const [playing, setPlaying] = useState(false);
  const live = useRef(edit);
  live.current = edit;

  const save = useMutation({ mutationFn: onSave });
  const saved = useRef(history.present);
  const pending = useRef<VideoEdit | null>(null);
  const saveNow = save.mutateAsync;
  const flush = useCallback(async () => {
    const next = pending.current;
    pending.current = null;
    if (!next) return;
    saved.current = next;
    await saveNow(next);
  }, [saveNow]);
  useEffect(() => {
    if (history.present === saved.current) return;
    pending.current = history.present;
    const timer = setTimeout(
      () => void flush().catch(() => undefined),
      SAVE_AFTER,
    );
    return () => clearTimeout(timer);
  }, [history.present, flush]);

  const preview = (next: VideoEdit) => {
    draftRef.current = next;
    setDraft(next);
  };
  const settle = () => {
    const next = draftRef.current;
    if (!next) return;
    draftRef.current = null;
    setDraft(null);
    setHistory((current) => commit(current, next));
  };
  const apply = (next: VideoEdit) => {
    preview(next);
    settle();
  };

  const seek = useCallback((ms: number) => {
    const element = video.current;
    setTime(ms);
    if (element) element.currentTime = ms / 1000;
  }, []);

  const pause = useCallback(() => {
    video.current?.pause();
    setPlaying(false);
  }, []);

  const toggle = () => {
    const element = video.current;
    if (!element) return;
    if (playing) return pause();
    const from =
      playable(edit.clips, element.currentTime * 1000 + 1) ??
      edit.clips[0]?.startMs ??
      0;
    // Close enough stays put: a seek would drop the frame it is on.
    if (Math.abs(from - element.currentTime * 1000) > 5) seek(from);
    void element.play().then(
      () => setPlaying(true),
      () => setPlaying(false),
    );
  };

  useEffect(() => {
    if (!playing) return;
    let frame = 0;
    const step = () => {
      const element = video.current;
      if (!element) return;
      const ms = element.currentTime * 1000;
      const next = element.seeking ? ms : playable(live.current.clips, ms);
      if (next === null || element.ended) {
        pause();
        setTime(ms);
        return;
      }
      // Past a cut: on to the next part.
      if (next > ms + 1) element.currentTime = next / 1000;
      setTime(next);
      frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [playing, pause]);

  const cut = () => {
    const clips = split(edit.clips, time);
    if (clips === edit.clips) return;
    apply({ ...edit, clips });
    setSelection(null);
  };

  const removable = (which: Selection) =>
    which !== null && (which.track === "zooms" || edit.clips.length > 1);

  const remove = () => {
    if (!selection || !removable(selection)) return;
    const { track, index } = selection;
    apply({ ...edit, [track]: edit[track].filter((_, at) => at !== index) });
    setSelection(null);
  };

  const zoomHere = () => {
    // On the click nearest in time, or the middle.
    const near = project.clicks
      .filter((click) => Math.abs(click.tMs - time) < 3000)
      .sort((a, b) => Math.abs(a.tMs - time) - Math.abs(b.tMs - time))[0];
    const added = addZoom(edit.zooms, time, duration, {
      x: near?.x ?? 0.5,
      y: near?.y ?? 0.5,
    });
    if (!added) return;
    apply({ ...edit, zooms: added.zooms });
    setSelection({ track: "zooms", index: added.index });
  };

  const undoStep = () => {
    draftRef.current = null;
    setDraft(null);
    setSelection(null);
    setHistory(undo);
  };
  const redoStep = () => {
    setSelection(null);
    setHistory(redo);
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (isEditable(event.target) || event.isComposing) return;
    const key = event.key.toLowerCase();
    const onControl =
      event.target instanceof HTMLElement &&
      event.target.closest("button, input, [role=combobox], [role=listbox]");
    const handled = (work: () => void) => {
      event.preventDefault();
      work();
    };
    if (event.metaKey || event.ctrlKey) {
      if (key === "z") return handled(event.shiftKey ? redoStep : undoStep);
      if (key === "y") return handled(redoStep);
      return;
    }
    if (event.altKey) return;
    if (key === "s") return handled(cut);
    if (key === "z") return handled(zoomHere);
    if (key === "delete" || key === "backspace") return handled(remove);
    if (key === "escape" && selection) return handled(() => setSelection(null));
    if (onControl) return;
    if (key === " ") return handled(toggle);
    if (key === "arrowleft" || key === "arrowright") {
      const by =
        (event.shiftKey ? 1000 : 1000 / 30) * (key === "arrowleft" ? -1 : 1);
      return handled(() => {
        pause();
        seek(Math.min(Math.max(time + by, 0), duration));
      });
    }
  };
  const keys = useRef(onKeyDown);
  keys.current = onKeyDown;
  useEffect(() => {
    const down = (event: KeyboardEvent) => keys.current(event);
    window.addEventListener("keydown", down);
    return () => window.removeEventListener("keydown", down);
  }, []);

  return {
    video,
    project,
    size,
    duration,
    edit,
    time,
    playing,
    selection,
    select: setSelection,
    selectedZoom:
      selection?.track === "zooms" ? edit.zooms[selection.index] : undefined,
    onLoaded: (element: HTMLVideoElement) => {
      const length = element.duration * 1000;
      setLoaded({
        duration: Number.isFinite(length) ? length : 0,
        width: element.videoWidth,
        height: element.videoHeight,
      });
      if (
        Number.isFinite(length) &&
        history.present.clips.every((clip) => clip.endMs <= 0)
      ) {
        setHistory(createHistory(emptyEdit(length)));
      }
    },
    /** The edited movie's own time and length. */
    editedTime: editedTime(edit.clips, time),
    preview,
    settle,
    apply,
    seek,
    pause,
    toggle,
    cut,
    canCut: split(edit.clips, time) !== edit.clips,
    remove,
    canRemove: removable(selection),
    zoomHere,
    canZoomHere:
      addZoom(edit.zooms, time, duration, { x: 0.5, y: 0.5 }) !== null,
    zoomOnClicks: () => {
      const zooms = zoomsOnClicks(project.clicks, duration);
      if (zooms.length > 0) apply({ ...edit, zooms });
      setSelection(null);
    },
    drag: (
      base: VideoEdit,
      which: NonNullable<Selection>,
      part: "start" | "end" | "all",
      by: number,
    ) =>
      preview(
        which.track === "clips"
          ? {
              ...base,
              clips: dragSpan(base.clips, which.index, part, by, duration),
            }
          : {
              ...base,
              zooms: dragSpan(base.zooms, which.index, part, by, duration),
            },
      ),
    undo: undoStep,
    redo: redoStep,
    canUndo: history.past.length > 0,
    canRedo: history.future.length > 0,
    saveError: save.error,
    flush,
  };
}

export type VideoEditorState = ReturnType<typeof useVideoEditor>;
