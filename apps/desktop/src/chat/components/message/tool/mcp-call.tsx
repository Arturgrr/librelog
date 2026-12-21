import { Trans } from "@lingui/react/macro";

import { Button } from "@anlg/ui/components/ui/button";

import { ToolGeneric } from "./generic";

import { useMcpApprovalStore } from "~/chat/mcp/use-mcp-tools";

/**
 * A call to one of the person's MCP servers: while it waits for their
 * consent, says which server and tool will run with what, and asks.
 */
export function ToolMcpCall({ part }: { part: Record<string, unknown> }) {
  const toolCallId = String(part.toolCallId ?? "");
  const pending = useMcpApprovalStore((state) => state.pending[toolCallId]);
  const resolve = useMcpApprovalStore((state) => state.resolve);

  if (!pending) {
    return <ToolGeneric part={part} />;
  }

  return (
    <div className="border-border/80 flex flex-col gap-2 rounded-md border px-3.5 py-2.5 text-xs">
      <p>
        <Trans>
          Allow <b>{pending.toolName}</b> on the MCP server{" "}
          <b>{pending.serverName}</b>?
        </Trans>
      </p>
      <pre className="text-muted-foreground max-h-40 overflow-auto whitespace-pre-wrap">
        {JSON.stringify(part.input ?? {}, null, 2)}
      </pre>
      <div className="flex justify-end gap-2">
        <Button
          type="button"
          size="sm"
          variant="outline"
          onClick={() => resolve(toolCallId, false)}
        >
          <Trans>Decline</Trans>
        </Button>
        <Button
          type="button"
          size="sm"
          onClick={() => resolve(toolCallId, true)}
        >
          <Trans>Allow</Trans>
        </Button>
      </div>
    </div>
  );
}
