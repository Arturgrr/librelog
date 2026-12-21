import { t } from "@lingui/core/macro";

import {
  type Audience,
  commands,
  type Connection,
  type CreatedPublication,
  type FileInfo,
  type Publication,
  type PublicationKind,
} from "@anlg/plugin-server";
import { toast } from "@anlg/ui/components/ui/toast";

import { serverRequest, unwrap } from "./api";
import {
  findUploadTarget,
  mimeOf,
  sendCapture,
  type UploadTarget,
} from "./upload";

import { useTabs } from "~/store/zustand/tabs";

type Capture = { path: string; kind: "screenshot" | "video" | "gif" };

/**
 * After a capture: sends it to the server when the person asked for that in
 * the settings, and offers to share it as a link either way.
 */
export async function afterCapture(capture: Capture, send: boolean) {
  const connections = await commands.connections();
  if (connections.status === "error" || connections.data.length === 0) return;
  const target = await findUploadTarget().catch(() => null);
  const connection = target?.connection ?? connections.data[0]!;

  let file: FileInfo | null = null;
  if (target && send) {
    try {
      file = await sendCapture(target, capture.path);
    } catch (error) {
      toast.error(t`The capture could not be sent to ${connection.name}.`, {
        description: message(error),
      });
    }
  }

  const share = (audience: Audience) =>
    void shareCapture({ capture, connection, target, file, audience });
  toast(file ? t`Sent to ${connection.name}` : t`Share it as a link?`, {
    description: file
      ? t`Only you can open it until you share it.`
      : t`Publishing copies the file to ${connection.name}'s public area, outside end-to-end encryption. Revoking the link deletes the copy.`,
    action: { label: t`Copy link`, onClick: () => share("anyone") },
    secondaryAction:
      target && target.space.memberCount > 1
        ? {
            label: t`Only ${target.space.name}`,
            onClick: () => share("members"),
          }
        : undefined,
  });
}

function message(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

async function shareCapture({
  capture,
  connection,
  target,
  file,
  audience,
}: {
  capture: Capture;
  connection: Connection;
  target: UploadTarget | null;
  file: FileInfo | null;
  audience: Audience;
}) {
  const sending = toast.loading(t`Uploading…`);
  try {
    const kind = capture.kind === "screenshot" ? "image" : capture.kind;
    const spaceId = audience === "members" ? (target?.space.id ?? null) : null;
    const publication = file
      ? await publishUploaded(connection.id, file, audience, spaceId)
      : await unwrap(
          commands.publishFile(
            connection.id,
            capture.path,
            kind,
            mimeOf(capture.path),
            audience,
            spaceId,
          ),
        );
    toast.dismiss(sending);
    await copyPublicationLink(publication);
  } catch (error) {
    toast.dismiss(sending);
    toast.error(message(error));
  }
}

export function publicationKind(mime: string): PublicationKind | null {
  if (mime === "image/gif") return "gif";
  if (mime.startsWith("image/")) return "image";
  if (mime.startsWith("video/")) return "video";
  if (mime.startsWith("audio/")) return "audio";
  return null;
}

/** Shares a file already on the server; the private original stays there. */
export async function publishUploaded(
  connectionId: string,
  file: FileInfo,
  audience: Audience,
  spaceId: string | null,
): Promise<Publication> {
  const kind = publicationKind(file.mime);
  if (!kind) throw new Error(t`Only images, video and audio become links.`);
  const created = await serverRequest<CreatedPublication>(
    connectionId,
    "POST",
    "/v1/publications",
    {
      kind,
      name: file.name,
      mime: file.mime,
      sizeBytes: null,
      // The server names audio and video from what they say.
      title:
        kind === "image" || kind === "gif"
          ? file.name.replace(/\.[^.]+$/, "")
          : null,
      spaceId,
      enrich: true,
      audience,
      sourceFileId: file.id,
    },
  );
  return created.publication;
}

export async function copyPublicationLink(publication: Publication) {
  if (!publication.url) {
    toast.warning(t`Published, but this server has no public address yet.`, {
      description: t`Set LIBRELOG_PUBLIC_URL on the server to get links.`,
    });
    return;
  }
  await navigator.clipboard.writeText(publication.url);
  toast.success(t`Link copied`, {
    description: publication.url,
    action: {
      label: t`Link options`,
      onClick: () =>
        useTabs
          .getState()
          .openNew({ type: "settings", state: { tab: "links" } }),
    },
  });
}
