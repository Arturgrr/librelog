import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { agentCommands } from "@anlg/plugin-db";
import { Check, X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { toast } from "@anlg/ui/components/ui/toast";

import { useLiveQuery } from "~/db";
import { formatTimestamp } from "~/session/chapters/rules";

type Item = {
  id: string;
  kind: "note" | "decision" | "question" | "action";
  text: string;
  author: string;
  elapsed_ms: number;
};

const NONE: Item[] = [];

/** What agents propose while the meeting is recorded, until it is decided. */
export function LiveAgentItems({ sessionId }: { sessionId: string }) {
  const { t } = useLingui();
  const { data: items = NONE } = useLiveQuery<Item, Item[]>({
    sql: `
      SELECT id, kind, text, author, elapsed_ms FROM live_agent_items
      WHERE session_id = ? AND status = 'proposed'
      ORDER BY elapsed_ms, created_at, id
    `,
    params: [sessionId],
    mapRows: (rows) => rows,
  });
  const decide = useMutation({
    mutationFn: async ({ id, add }: { id: string; add: boolean }) => {
      const result = await agentCommands.decideLiveItem(id, add);
      if (result.status === "error") throw new Error(result.error);
    },
    onError: (error) => toast.error(error.message),
  });
  if (items.length === 0) return null;

  const kinds = {
    note: t`Note`,
    decision: t`Decision`,
    question: t`Question`,
    action: t`Action item`,
  };

  return (
    <section className="note-column shrink-0 pt-1 pb-2 [--note-inset:0.25rem]">
      <div className="bg-card shadow-raised flex flex-col gap-1 rounded-lg px-3 py-2">
        <h3 className="text-foreground text-[13px] font-medium">
          <Trans>Proposed by agents</Trans>
        </h3>
        <ul className="flex max-h-48 flex-col gap-1 overflow-y-auto">
          {items.map((item) => (
            <li key={item.id} className="flex items-start gap-2 text-[13px]">
              <span className="text-muted-foreground shrink-0 text-xs leading-5 tabular-nums">
                {formatTimestamp(item.elapsed_ms)}
              </span>
              <p className="min-w-0 flex-1 break-words">
                <span className="text-muted-foreground">
                  {kinds[item.kind]}
                  {item.author ? ` · ${item.author}` : ""}
                </span>{" "}
                {item.text}
              </p>
              <Button
                type="button"
                size="icon"
                variant="ghost"
                className="size-6 shrink-0"
                aria-label={t`Add to note`}
                disabled={decide.isPending}
                onClick={() => decide.mutate({ id: item.id, add: true })}
              >
                <Check className="size-3.5" />
              </Button>
              <Button
                type="button"
                size="icon"
                variant="ghost"
                className="size-6 shrink-0"
                aria-label={t`Dismiss`}
                disabled={decide.isPending}
                onClick={() => decide.mutate({ id: item.id, add: false })}
              >
                <X className="size-3.5" />
              </Button>
            </li>
          ))}
        </ul>
      </div>
    </section>
  );
}
