import { t } from "@lingui/core/macro";
import {
  type QueryKey,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import { useEffect } from "react";

import {
  type Connection,
  commands,
  events,
  type JsonValue,
} from "@anlg/plugin-server";
import { toast } from "@anlg/ui/components/ui/toast";

/**
 * The managed Cloud's address. Unset until its domain is chosen, so the
 * sign-in asks for it instead of guessing a host nobody owns yet.
 */
export const CLOUD_URL: string | null = null;

export const CONNECTIONS_KEY = ["servers", "connections"] as const;

export async function unwrap<T>(
  value:
    | { status: "ok"; data: T }
    | { status: "error"; error: string }
    | Promise<{ status: "ok"; data: T } | { status: "error"; error: string }>,
): Promise<T> {
  const result = await value;
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/** Calls a server's `/v1/` API as this device. */
export async function serverRequest<T>(
  connectionId: string,
  method: "GET" | "POST" | "PATCH" | "PUT" | "DELETE",
  path: string,
  body?: unknown,
): Promise<T> {
  return (await unwrap(
    await commands.request(
      connectionId,
      method,
      path,
      (body ?? null) as JsonValue | null,
    ),
  )) as T;
}

export function serverKey(connectionId: string, path: string): QueryKey {
  return ["servers", connectionId, path];
}

export function useConnections() {
  const queryClient = useQueryClient();
  useEffect(() => {
    const unlisten = events.serverSynced.listen(() => {
      void queryClient.invalidateQueries({ queryKey: CONNECTIONS_KEY });
    });
    return () => {
      void unlisten.then((stop) => stop());
    };
  }, [queryClient]);
  return useQuery({
    queryKey: CONNECTIONS_KEY,
    // Tests and older builds without the plugin answer nothing.
    queryFn: async () => (await unwrap(await commands.connections())) ?? [],
  });
}

export function useConnection(id: string | null | undefined) {
  const { data } = useConnections();
  return data?.find((connection) => connection.id === id) ?? null;
}

/** A GET against one server, refreshed while the page is open. */
export function useServerGet<T>(
  connectionId: string | null | undefined,
  path: string | null,
  { refetchInterval }: { refetchInterval?: number } = {},
) {
  return useQuery({
    queryKey: serverKey(connectionId ?? "", path ?? ""),
    queryFn: () => serverRequest<T>(connectionId!, "GET", path!),
    enabled: !!connectionId && !!path,
    refetchInterval,
  });
}

/** A change on one server; refreshes that server's queries when it lands. */
export function useServerMutation<V, T = unknown>(
  connectionId: string | null | undefined,
  run: (variables: V) => {
    method: "POST" | "PATCH" | "PUT" | "DELETE";
    path: string;
    body?: unknown;
  },
  { success }: { success?: string | ((data: T) => string | null) } = {},
) {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: (variables: V) => {
      const { method, path, body } = run(variables);
      return serverRequest<T>(connectionId!, method, path, body);
    },
    onSuccess: (data) => {
      void queryClient.invalidateQueries({
        queryKey: ["servers", connectionId],
      });
      const message = typeof success === "function" ? success(data) : success;
      if (message) toast.success(message);
    },
    onError: (error) => toast.error(error.message),
  });
}

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null) return "—";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const digits = value >= 100 || unit === 0 ? 0 : 1;
  return `${value.toLocaleString(undefined, { maximumFractionDigits: digits })} ${units[unit]}`;
}

export function timeAgo(ms: number | null | undefined): string {
  if (!ms) return t`Never`;
  const seconds = Math.max(0, Math.round((Date.now() - ms) / 1000));
  if (seconds < 60) return t`Just now`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return t`${minutes} min ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return t`${hours} h ago`;
  const days = Math.round(hours / 24);
  return t`${days} days ago`;
}

export function formatDate(ms: number | null | undefined): string {
  if (!ms) return "—";
  return new Date(ms).toLocaleDateString(undefined, {
    day: "numeric",
    month: "short",
    year:
      new Date(ms).getFullYear() === new Date().getFullYear()
        ? undefined
        : "numeric",
  });
}

export function hostOf(connection: Pick<Connection, "url">): string {
  try {
    return new URL(connection.url).host;
  } catch {
    return connection.url;
  }
}

/** The connections whose user can manage the server itself. */
export function isServerAdmin(connection: Connection): boolean {
  return (
    connection.kind === "self_hosted" &&
    (connection.user.role === "owner" || connection.user.role === "admin")
  );
}
