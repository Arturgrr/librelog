import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueries } from "@tanstack/react-query";

import { commands as opener } from "@anlg/plugin-opener2";
import type { Publication, ViewLink } from "@anlg/plugin-server";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import { formatDate, serverKey, serverRequest } from "./api";
import { KindIcon } from "./kind-icon";
import { useAllSpaces } from "./spaces";
import { DataTable } from "./ui";

/** Links other people shared with the spaces this account is in. */
export function SharedLinks() {
  const { t } = useLingui();
  const { spaces } = useAllSpaces();
  const shared = spaces.filter(({ space }) => space.memberCount > 1);
  const results = useQueries({
    queries: shared.map(({ connection, space }) => {
      const path = `/v1/publications?space_id=${space.id}`;
      return {
        queryKey: serverKey(connection.id, path),
        queryFn: () => serverRequest<Publication[]>(connection.id, "GET", path),
      };
    }),
  });
  const entries = shared
    .flatMap(({ connection, space }, index) =>
      (results[index]?.data ?? []).map((publication) => ({
        connection,
        space,
        publication,
      })),
    )
    .sort((a, b) => b.publication.createdAt - a.publication.createdAt);
  const open = useMutation({
    mutationFn: async (entry: (typeof entries)[number]) => {
      const link = await serverRequest<ViewLink>(
        entry.connection.id,
        "POST",
        `/v1/publications/${entry.publication.id}/view`,
        {},
      );
      await opener.openUrl(link.url, null);
    },
    onError: (error) => toast.error(error.message),
  });

  return (
    <DataTable
      head={[t`File`, t`Space`, t`Created`, ""]}
      empty={
        <Trans>
          Nothing yet. Screenshots and recordings shared with a space you belong
          to appear here.
        </Trans>
      }
      rows={entries.map((entry) => ({
        key: entry.publication.id,
        cells: [
          <span className="flex items-center gap-2 font-medium">
            <KindIcon kind={entry.publication.kind} />
            {entry.publication.title ?? entry.publication.slug}
          </span>,
          entry.space.name,
          formatDate(entry.publication.createdAt),
          <Button
            variant="outline"
            size="sm"
            disabled={open.isPending || entry.publication.status !== "ready"}
            onClick={() => open.mutate(entry)}
          >
            <Trans>Open</Trans>
          </Button>,
        ],
      }))}
    />
  );
}
