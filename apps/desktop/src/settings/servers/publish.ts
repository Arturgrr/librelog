import { t } from "@lingui/core/macro";

import { commands, type PublicationKind } from "@anlg/plugin-server";
import { toast } from "@anlg/ui/components/ui/toast";

import { unwrap } from "./api";

import { useTabs } from "~/store/zustand/tabs";

const MIME: Record<PublicationKind, string> = {
  image: "image/png",
  video: "video/mp4",
  gif: "image/gif",
  audio: "audio/mpeg",
};

/**
 * After a capture, offers to publish it as a link on the first server this
 * app is paired with, and copies the link once the upload is done.
 */
export async function offerPublishLink(
  path: string,
  kind: "screenshot" | "video" | "gif",
) {
  const connections = await commands.connections();
  if (connections.status === "error" || connections.data.length === 0) return;
  const connection = connections.data[0]!;
  const publicationKind: PublicationKind =
    kind === "screenshot" ? "image" : kind;
  toast(t`Share it as a link?`, {
    description: t`Publishing copies the file to ${connection.name}'s public area, outside end-to-end encryption. Revoking the link deletes the copy.`,
    action: {
      label: t`Copy link`,
      onClick: () => void publish(connection.id, path, publicationKind),
    },
  });
}

async function publish(
  connectionId: string,
  path: string,
  kind: PublicationKind,
) {
  const sending = toast.loading(t`Uploading…`);
  try {
    const publication = await unwrap(
      await commands.publishFile(connectionId, path, kind, MIME[kind], null),
    );
    toast.dismiss(sending);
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
  } catch (error) {
    toast.dismiss(sending);
    toast.error(error instanceof Error ? error.message : String(error));
  }
}
