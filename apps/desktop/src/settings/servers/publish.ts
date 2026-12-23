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
import { getCurrentWebviewWindowLabel } from "@anlg/plugin-windows";
import { toast } from "@anlg/ui/components/ui/toast";

import { serverRequest, unwrap } from "./api";
import { findUploadTarget, mimeOf, sendCapture, WRITES } from "./upload";

import { loadTeams } from "~/spaces/queries";
import { useTabs } from "~/store/zustand/tabs";

type Capture = { path: string; kind: "screenshot" | "video" | "gif" };

/**
 * After a capture: sends it to the person's own space when they asked for
 * that in the settings, and offers to share it either way. A company only
 * gets it when the person picks that company.
 */
export async function afterCapture(capture: Capture, send: boolean) {
  const connections = await commands.connections();
  if (connections.status === "error" || connections.data.length === 0) return;
  const target = await findUploadTarget().catch(() => null);
  const own =
    target?.connection ??
    connections.data.find((connection) => connection.personal !== false) ??
    null;
  const teams = (await loadTeams()).filter((team) =>
    WRITES.includes(team.role),
  );
  const team =
    teams.find((team) => team.connectionId === own?.id) ?? teams[0] ?? null;
  const teamConnection = connections.data.find(
    (connection) => connection.id === team?.connectionId,
  );

  let file: FileInfo | null = null;
  if (target && send) {
    try {
      file = await sendCapture(target, capture.path);
    } catch (error) {
      toast.error(
        t`The capture could not be sent to ${target.connection.name}.`,
        { description: message(error) },
      );
    }
  }

  const anyone = own && {
    label: t`Copy link`,
    onClick: () => void shareCapture({ capture, connection: own, file }),
  };
  const members = team &&
    teamConnection && {
      label: t`Only ${team.name}`,
      onClick: () =>
        void shareCapture({
          capture,
          connection: teamConnection,
          file: teamConnection.id === own?.id ? file : null,
          spaceId: team.spaceId,
        }),
    };
  const action = anyone || members;
  if (!action) return;
  toast(file && own ? t`Sent to ${own.name}` : t`Share it as a link?`, {
    description: file
      ? t`Only you can open it until you share it.`
      : own
        ? t`Publishing copies the file to ${own.name}'s public area, outside end-to-end encryption. Revoking the link deletes the copy.`
        : t`The file is only on this computer until you share it.`,
    action,
    secondaryAction: anyone && members ? members : undefined,
  });
}

function message(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

/** Makes a link to a capture, for anyone or for the members of `spaceId`. */
async function shareCapture({
  capture,
  connection,
  file,
  spaceId = null,
}: {
  capture: Capture;
  connection: Connection;
  file: FileInfo | null;
  spaceId?: string | null;
}) {
  const sending = toast.loading(t`Uploading…`);
  const audience: Audience = spaceId ? "members" : "anyone";
  try {
    const kind = capture.kind === "screenshot" ? "image" : capture.kind;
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
    // Only the main window has the tabs that show the settings.
    action:
      getCurrentWebviewWindowLabel() === "main"
        ? {
            label: t`Link options`,
            onClick: () =>
              useTabs
                .getState()
                .openNew({ type: "settings", state: { tab: "links" } }),
          }
        : undefined,
  });
}
