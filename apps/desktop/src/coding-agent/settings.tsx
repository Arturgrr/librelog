import { Trans } from "@lingui/react/macro";

import { Button } from "@anlg/ui/components/ui/button";

import { prepareCodingAgent } from "./terminals";

import { isAppStoreBuild } from "~/shared/app-store";
import { RowCard } from "~/shared/ui/page";
import { ShortcutRow } from "~/shortcuts/row";

/** Where the coding agent page is opened from, and its spoken task's shortcut. */
export function CodingAgentSection() {
  // Its sandbox runs no other program.
  if (isAppStoreBuild()) return null;
  return (
    <section className="flex flex-col gap-4">
      <h2 className="font-sans text-lg font-semibold">
        <Trans>Coding agent</Trans>
      </h2>
      <div className="flex items-center justify-between gap-4">
        <p className="text-muted-foreground text-xs">
          <Trans>
            Run Claude Code, Codex or OpenCode inside Librelog, in a folder you
            choose. A note's menu opens it with that meeting.
          </Trans>
        </p>
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={() => prepareCodingAgent({})}
        >
          <Trans>Open</Trans>
        </Button>
      </div>
      <RowCard>
        <ShortcutRow shortcut="coding_task_shortcut" />
      </RowCard>
    </section>
  );
}
