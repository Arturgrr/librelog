import { t } from "@lingui/core/macro";
import { useQuery } from "@tanstack/react-query";
import { convertFileSrc } from "@tauri-apps/api/core";
import { useEffect, useRef, useSyncExternalStore } from "react";

import { commands as fsSyncCommands } from "@anlg/plugin-fs-sync";

import { useOptionalAudioPlayer } from "~/audio-player/provider";
import { useLiveQuery } from "~/db";
import { sessionAttachmentPathsQueryKey } from "~/session/hooks/useAttachmentResolver";
import {
  type MeetingScreenVideo,
  meetingScreenVideoDocumentId,
  parseMeetingScreenVideo,
  videoTimeFor,
} from "~/stt/meeting-screen-video";

/** How far the video may drift from the recording before it is moved. */
const DRIFT_SECONDS = 0.5;

const VIDEO_SQL = `
  SELECT d.body AS body,
    (SELECT MIN(started_at_ms) FROM transcripts
      WHERE session_id = d.session_id AND deleted_at IS NULL) AS audio_start_ms
  FROM session_documents d
  WHERE d.id = ? AND d.kind = 'meeting_screen_video' AND d.deleted_at IS NULL
`;

type VideoRow = { body: string; audio_start_ms: number | null };

/**
 * The screen recorded during the meeting, played muted in step with the
 * meeting's recording: it follows the player's position, so clicking a word
 * in the transcript shows what was on the screen when it was said.
 */
export function MeetingScreenVideoPlayer({ sessionId }: { sessionId: string }) {
  const { data } = useLiveQuery<
    VideoRow,
    { video: MeetingScreenVideo; offsetSeconds: number } | null
  >({
    sql: VIDEO_SQL,
    params: [meetingScreenVideoDocumentId(sessionId)],
    enabled: Boolean(sessionId),
    mapRows: (rows) => {
      const video = rows[0] ? parseMeetingScreenVideo(rows[0].body) : null;
      if (!video) return null;
      const audioStart = Number(rows[0].audio_start_ms) || 0;
      return {
        video,
        offsetSeconds: audioStart
          ? (new Date(video.startedAt).getTime() - audioStart) / 1000
          : 0,
      };
    },
  });
  const attachmentId = data?.video.attachmentId;
  const { data: src } = useQuery({
    queryKey: [
      ...sessionAttachmentPathsQueryKey(sessionId),
      "meeting-screen-video",
      attachmentId,
    ],
    enabled: Boolean(attachmentId),
    queryFn: async () => {
      const result = await fsSyncCommands.attachmentList(sessionId);
      if (result.status === "error") throw new Error(result.error);
      const file = result.data.find(
        (attachment) => attachment.attachmentId === attachmentId,
      );
      return file ? convertFileSrc(file.path) : null;
    },
  });

  if (!data || !src) return null;

  return (
    <section
      aria-label={t`Screen recording`}
      className="border-border/70 bg-muted/30 mx-auto mt-4 mb-2 w-full max-w-3xl rounded-xl border px-3 py-2.5"
      onClick={(event) => event.stopPropagation()}
    >
      <h2 className="text-muted-foreground mb-2 text-xs font-medium">
        {t`Screen recording`}
      </h2>
      <SyncedVideo
        src={src}
        offsetSeconds={data.offsetSeconds}
        durationSeconds={data.video.durationMs / 1000}
      />
    </section>
  );
}

const NO_TIME = { current: 0, total: 0 };
const noSubscription = () => () => {};

function SyncedVideo({
  src,
  offsetSeconds,
  durationSeconds,
}: {
  src: string;
  offsetSeconds: number;
  durationSeconds: number;
}) {
  const player = useOptionalAudioPlayer();
  const time = useSyncExternalStore(
    player?.timeStore.subscribe ?? noSubscription,
    player?.timeStore.getSnapshot ?? (() => NO_TIME),
  );
  const ref = useRef<HTMLVideoElement>(null);
  const following = player !== null;

  useEffect(() => {
    const video = ref.current;
    if (!video || !player) return;
    const target = videoTimeFor(time.current, offsetSeconds, durationSeconds);
    if (target === null) {
      video.pause();
      return;
    }
    if (Math.abs(video.currentTime - target) > DRIFT_SECONDS) {
      video.currentTime = target;
    }
    if (player.state === "playing" && video.paused) {
      void video.play().catch(() => undefined);
    } else if (player.state !== "playing" && !video.paused) {
      video.pause();
    }
  }, [time.current, player, offsetSeconds, durationSeconds]);

  return (
    <video
      ref={ref}
      src={src}
      muted
      playsInline
      preload="metadata"
      // Without the meeting's player, it plays on its own.
      controls={!following}
      className="w-full rounded-md bg-black"
    />
  );
}
