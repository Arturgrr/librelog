import { Trans, useLingui } from "@lingui/react/macro";
import { useState } from "react";

import { Button } from "@anlg/ui/components/ui/button";

import { describeActivity } from "./agent-activity";
import { timeAgo } from "./api";
import { DataTable, Segmented, ServerSection, StatusBadge } from "./ui";

/** One thing an agent read or changed, on this computer or on a server. */
export type AgentHistoryEntry = {
  id: string;
  agent: string;
  summary: string;
  write: boolean;
  canUndo: boolean;
  undone: boolean;
  at: number;
};

export function AgentHistory({
  entries,
  undoing,
  onUndo,
}: {
  entries: AgentHistoryEntry[];
  undoing: boolean;
  onUndo: (id: string) => void;
}) {
  const { t } = useLingui();
  const [filter, setFilter] = useState<"all" | "writes">("all");
  const shown = entries.filter((entry) => filter === "all" || entry.write);
  return (
    <ServerSection
      title={<Trans>History</Trans>}
      description={<Trans>What agents read and changed.</Trans>}
      action={
        <Segmented
          value={filter}
          onChange={setFilter}
          options={[
            { value: "all", label: t`Everything` },
            { value: "writes", label: t`Changes` },
          ]}
        />
      }
    >
      <DataTable
        head={[t`Agent`, t`Activity`, t`When`, ""]}
        empty={<Trans>Nothing yet.</Trans>}
        rows={shown.map((entry) => ({
          key: entry.id,
          cells: [
            <span className="font-medium">{entry.agent}</span>,
            <span className="flex items-center gap-2">
              {entry.write && (
                <StatusBadge tone="warn">
                  <Trans>Changed</Trans>
                </StatusBadge>
              )}
              <span className="line-clamp-2 text-xs">
                {describeActivity(entry.summary)}
              </span>
            </span>,
            <span className="text-muted-foreground text-xs whitespace-nowrap">
              {timeAgo(entry.at)}
            </span>,
            entry.undone ? (
              <span className="text-muted-foreground text-xs">
                <Trans>Undone</Trans>
              </span>
            ) : entry.canUndo ? (
              <Button
                variant="ghost"
                size="sm"
                disabled={undoing}
                onClick={() => onUndo(entry.id)}
              >
                <Trans>Undo</Trans>
              </Button>
            ) : null,
          ],
        }))}
      />
    </ServerSection>
  );
}
