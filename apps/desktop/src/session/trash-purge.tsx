import { useQueryClient } from "@tanstack/react-query";

import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { purgeExpiredTrash, TRASH_QUERY_KEY } from "~/session/trash";

const PURGE_INTERVAL_MS = 60 * 60 * 1000;

/** Deletes notes kept in the Trash for 30 days, at start and hourly. */
export function TrashPurge() {
  const queryClient = useQueryClient();
  useMountEffect(() => {
    const purge = () => {
      purgeExpiredTrash()
        .then((purged) => {
          if (purged > 0) {
            void queryClient.invalidateQueries({ queryKey: TRASH_QUERY_KEY });
          }
        })
        .catch((error) => {
          console.error("[trash] purge failed", error);
        });
    };
    purge();
    const timer = setInterval(purge, PURGE_INTERVAL_MS);
    return () => clearInterval(timer);
  });
  return null;
}
