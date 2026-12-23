import { t } from "@lingui/core/macro";

import {
  commands,
  type Connection,
  type FileInfo,
  type Space,
} from "@anlg/plugin-server";

import { serverRequest, unwrap } from "./api";

export type UploadTarget = { connection: Connection; space: Space };

export const WRITES: Space["role"][] = ["owner", "admin", "editor"];

/**
 * Where this computer sends annotations and captures: the space the library
 * syncs with, or else the first personal one it can write to. They are the
 * person's own, so a company's server or space is never the answer. Encrypted
 * spaces are left out, because the server and agents could not open what goes
 * there.
 */
export async function findUploadTarget(): Promise<UploadTarget | null> {
  const connections = ((await unwrap(commands.connections())) ?? [])
    .filter((connection) => connection.personal !== false)
    .sort((a, b) => Number(!!b.spaceId) - Number(!!a.spaceId));
  let failure: unknown = null;
  for (const connection of connections) {
    try {
      const spaces = (
        await serverRequest<Space[]>(connection.id, "GET", "/v1/spaces")
      ).filter(
        (space) =>
          !space.team && !space.encrypted && WRITES.includes(space.role),
      );
      const space =
        spaces.find((space) => space.id === connection.spaceId) ??
        spaces.find((space) => space.role === "owner") ??
        spaces[0];
      if (space) return { connection, space };
    } catch (error) {
      // One server away does not keep another from taking it.
      failure = error;
    }
  }
  if (failure) throw failure;
  return null;
}

export async function requireUploadTarget(): Promise<UploadTarget> {
  const target = await findUploadTarget();
  if (!target)
    throw new Error(
      t`Add a server of your own, with a personal space that is not end-to-end encrypted, first.`,
    );
  return target;
}

const MIME: Record<string, string> = {
  png: "image/png",
  jpg: "image/jpeg",
  jpeg: "image/jpeg",
  gif: "image/gif",
  webp: "image/webp",
  mp4: "video/mp4",
  mov: "video/quicktime",
  webm: "video/webm",
  mp3: "audio/mpeg",
  m4a: "audio/mp4",
  wav: "audio/wav",
  ogg: "audio/ogg",
  opus: "audio/ogg",
  flac: "audio/flac",
  pdf: "application/pdf",
};

/** What people may send by hand: images, videos and recordings. */
export const MEDIA_EXTENSIONS = Object.keys(MIME).filter(
  (extension) => extension !== "pdf",
);

export function mimeOf(path: string): string {
  const extension = path.split(".").pop()?.toLowerCase() ?? "";
  return MIME[extension] ?? "application/octet-stream";
}

/** Sends an image, a video or a recording, private to this account. */
export async function sendCapture(
  target: UploadTarget,
  path: string,
): Promise<FileInfo> {
  return unwrap(
    commands.uploadFile(
      target.connection.id,
      path,
      "capture",
      mimeOf(path),
      target.space.id,
    ),
  );
}

export async function sendAnnotation(dir: string) {
  const target = await requireUploadTarget();
  await unwrap(
    commands.sendAnnotation(target.connection.id, target.space.id, dir),
  );
  return target;
}
