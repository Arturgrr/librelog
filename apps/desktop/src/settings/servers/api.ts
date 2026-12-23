import { t } from "@lingui/core/macro";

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
