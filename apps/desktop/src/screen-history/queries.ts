import { useQuery } from "@tanstack/react-query";

import { commands as screenHistory } from "@anlg/plugin-screen-history";

import { unwrap } from "./system";

export const SCREEN_MEMORY_QUERY_KEY = "screen-memory";

export function useMemoryUsage() {
  return useQuery({
    queryKey: [SCREEN_MEMORY_QUERY_KEY, "usage"],
    queryFn: async () => unwrap(await screenHistory.memoryUsage()),
    refetchInterval: 30_000,
  });
}
