import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { agentCommands, type AnnotationReview } from "@anlg/plugin-db";
import { commands as opener } from "@anlg/plugin-opener2";
import {
  type AnnotationInfo,
  commands as servers,
  type Connection,
} from "@anlg/plugin-server";
import {
  ArrowSquareOut,
  CheckCircle,
  Cloud,
  Cpu,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Input } from "@anlg/ui/components/ui/input";
import { toast } from "@anlg/ui/components/ui/toast";

import type { AnnotationEntry } from "./unified";

import {
  serverRequest,
  timeAgo,
  unwrap,
  useConnections,
} from "~/settings/servers/api";
import { sendAnnotation } from "~/settings/servers/upload";

export type Reply = {
  id: string;
  author: string;
  agent: boolean;
  body: string;
  link: string | null;
  at: number;
};

/** The replies here and on the server as one conversation, oldest first. */
export function mergeReview(
  local: AnnotationReview | null,
  remote: AnnotationInfo | null,
): { resolved: boolean; resolvedBy: string | null; replies: Reply[] } {
  const here: Reply[] = (local?.replies ?? []).map((reply) => ({
    id: reply.id,
    author: reply.author_name,
    agent: reply.agent,
    body: reply.body,
    link: reply.link,
    at: Date.parse(reply.created_at),
  }));
  // The person's own reply is kept on both sides and shown once.
  const own = new Set(here.filter((r) => !r.agent).map((r) => r.body));
  const there: Reply[] = (remote?.replies ?? [])
    .filter((reply) => reply.agent || !own.has(reply.body))
    .map((reply) => ({
      id: reply.id,
      author: reply.authorName,
      agent: reply.agent,
      body: reply.body,
      link: reply.link,
      at: reply.createdAt,
    }));
  const replies = [...here, ...there].sort((a, b) => a.at - b.at);
  const remoteResolved = remote?.status === "resolved";
  return {
    resolved: !!local?.resolved || remoteResolved,
    resolvedBy: local?.resolved
      ? local.resolved_by
      : remoteResolved
        ? (remote?.resolvedBy ?? null)
        : null,
    replies,
  };
}

function useReview(annotation: AnnotationEntry) {
  const { data: connections = [] } = useConnections();
  const uploads = useQuery({
    queryKey: ["annotate", "uploads"],
    queryFn: async () => (await unwrap(servers.uploads())) ?? [],
    enabled: connections.length > 0,
  });
  const upload = uploads.data?.find(
    (item) => item.key === `annotation:${annotation.id}`,
  );
  const sentTo: Connection | null =
    connections.find((item) => item.id === upload?.connectionId) ?? null;
  const local = useQuery({
    queryKey: ["annotate", "review", annotation.dir],
    queryFn: async () => unwrap(agentCommands.annotationReview(annotation.dir)),
    retry: false,
  });
  const remote = useQuery({
    queryKey: ["annotate", "remote-review", sentTo?.id, annotation.id],
    queryFn: () =>
      serverRequest<AnnotationInfo>(
        sentTo!.id,
        "GET",
        `/v1/annotations/${annotation.id}`,
      ),
    enabled: !!sentTo,
    retry: false,
  });
  return {
    connections,
    sentTo,
    remote: remote.data ?? null,
    review: mergeReview(local.data ?? null, remote.data ?? null),
  };
}

export function AnnotationReviewPanel({
  annotation,
}: {
  annotation: AnnotationEntry;
}) {
  const { t } = useLingui();
  const queryClient = useQueryClient();
  const { connections, sentTo, remote, review } = useReview(annotation);
  const [replying, setReplying] = useState(false);
  const [draft, setDraft] = useState("");
  const settle = {
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["annotate"] }),
    onError: (error: Error) => {
      toast.error(error.message);
    },
  };
  // Kept on both sides, so an agent here and one in the cloud see the same.
  const reply = useMutation({
    mutationFn: async (body: string) => {
      if (remote && sentTo)
        await serverRequest(
          sentTo.id,
          "POST",
          `/v1/annotations/${annotation.id}/replies`,
          { body, link: null },
        );
      await unwrap(agentCommands.replyAnnotation(annotation.dir, t`You`, body));
      setDraft("");
      setReplying(false);
    },
    ...settle,
  });
  const resolve = useMutation({
    mutationFn: async (resolved: boolean) => {
      await unwrap(
        agentCommands.resolveAnnotation(annotation.dir, t`You`, resolved),
      );
      if (remote && sentTo)
        await serverRequest(
          sentTo.id,
          "PATCH",
          `/v1/annotations/${annotation.id}`,
          { status: resolved ? "resolved" : "open" },
        );
    },
    ...settle,
  });
  const send = useMutation({
    mutationFn: () => sendAnnotation(annotation.dir),
    onSuccess: ({ connection }) => {
      toast.success(t`Sent to ${connection.name}`);
      return settle.onSuccess();
    },
    onError: settle.onError,
  });

  return (
    <div className="flex flex-col gap-2">
      {review.replies.length > 0 && (
        <ul className="border-border flex flex-col gap-2 border-l-2 pl-3">
          {review.replies.map((item) => (
            <li key={item.id} className="flex flex-col gap-0.5 text-xs">
              <span className="text-muted-foreground flex items-center gap-1">
                {item.agent && <Cpu className="size-3" aria-hidden="true" />}
                {item.author} · {timeAgo(item.at)}
              </span>
              <p className="whitespace-pre-wrap">{item.body}</p>
              {item.link && (
                <button
                  type="button"
                  className="flex items-center gap-1 self-start underline"
                  onClick={() => void opener.openUrl(item.link!, null)}
                >
                  {item.link}
                  <ArrowSquareOut className="size-3" aria-hidden="true" />
                </button>
              )}
            </li>
          ))}
        </ul>
      )}
      {replying && (
        <form
          className="flex gap-1"
          onSubmit={(event) => {
            event.preventDefault();
            if (draft.trim()) reply.mutate(draft.trim());
          }}
        >
          <Input
            autoFocus
            className="h-7"
            placeholder={t`Reply for your agent…`}
            value={draft}
            onChange={(event) => setDraft(event.target.value)}
          />
          <Button
            type="submit"
            size="sm"
            disabled={!draft.trim() || reply.isPending}
          >
            <Trans>Send</Trans>
          </Button>
        </form>
      )}
      <div className="flex flex-wrap items-center gap-1">
        {review.resolved && (
          <span className="text-muted-foreground flex items-center gap-1 pr-2 text-xs">
            <CheckCircle className="size-3.5 text-emerald-600" />
            {review.resolvedBy ? (
              <Trans>Resolved by {review.resolvedBy}</Trans>
            ) : (
              <Trans>Resolved</Trans>
            )}
          </span>
        )}
        <Button
          variant="ghost"
          size="sm"
          disabled={resolve.isPending}
          onClick={() => resolve.mutate(!review.resolved)}
        >
          {review.resolved ? <Trans>Reopen</Trans> : <Trans>Resolve</Trans>}
        </Button>
        {!replying && (
          <Button variant="ghost" size="sm" onClick={() => setReplying(true)}>
            <Trans>Reply</Trans>
          </Button>
        )}
        {sentTo ? (
          <span className="text-muted-foreground flex items-center gap-1 px-2 text-xs">
            <Cloud className="size-3.5" />
            <Trans>On {sentTo.name}</Trans>
          </span>
        ) : (
          connections.length > 0 && (
            <Button
              variant="ghost"
              size="sm"
              disabled={send.isPending}
              onClick={() => send.mutate()}
            >
              <Cloud className="size-3.5" />
              {send.isPending ? (
                <Trans>Sending…</Trans>
              ) : (
                <Trans>Send to server</Trans>
              )}
            </Button>
          )
        )}
      </div>
    </div>
  );
}
