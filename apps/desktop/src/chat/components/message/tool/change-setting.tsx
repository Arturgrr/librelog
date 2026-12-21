import { t } from "@lingui/core/macro";
import { Trans } from "@lingui/react/macro";

import { Gear } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { defineTool } from "./define-tool";
import { ToolCardBody, ToolCardFooterError, ToolCardFooters } from "./shared";

import { parseMcpObjectOutput } from "~/chat/mcp/mcp-output-parser";
import { usePendingSettingChanges } from "~/chat/tools/settings";
import { findAgentEditableSetting } from "~/settings/agent-editable";

type ChangeSettingOutput = { status?: string; message?: string };

function ConfirmChange({ toolCallId }: { toolCallId: string }) {
  const pending = usePendingSettingChanges((state) =>
    state.changes.has(toolCallId),
  );
  if (!pending) return null;
  const resolve = usePendingSettingChanges.getState().resolve;
  return (
    <div className="border-border/80 flex justify-end gap-2 border-t px-3.5 py-2.5">
      <Button
        type="button"
        size="sm"
        variant="outline"
        onClick={() => resolve(toolCallId, false)}
      >
        <Trans>Cancel</Trans>
      </Button>
      <Button type="button" size="sm" onClick={() => resolve(toolCallId, true)}>
        <Trans>Change setting</Trans>
      </Button>
    </div>
  );
}

export const ToolChangeSetting = defineTool({
  icon: <Gear />,
  parseFn: (output) => parseMcpObjectOutput<ChangeSettingOutput>(output),
  isDone: (parsed) =>
    parsed?.status === "applied" || parsed?.status === "unchanged",
  label: ({ running, failed, parsed }) => {
    if (running) return t`Change a setting?`;
    if (failed || parsed?.status === "error") return t`Setting not changed`;
    if (parsed?.status === "applied") return t`Setting changed`;
    if (parsed?.status === "unchanged") return t`Setting already set`;
    if (parsed?.status === "declined") return t`Setting change canceled`;
    return t`Change a setting`;
  },
  renderBody: (input) => {
    if (typeof input?.key !== "string") return null;
    const description = findAgentEditableSetting(input.key)?.description;
    return (
      <ToolCardBody>
        <p className="text-[13px]">
          {description ?? input.key}: <code>{String(input.value)}</code>
        </p>
      </ToolCardBody>
    );
  },
  renderFooter: ({ failed, errorText, parsed, toolCallId }) => (
    <>
      <ToolCardFooters failed={failed} errorText={errorText} rawText={null}>
        {parsed?.status === "error" ? (
          <ToolCardFooterError text={parsed.message ?? t`Unknown error`} />
        ) : null}
      </ToolCardFooters>
      <ConfirmChange toolCallId={toolCallId} />
    </>
  ),
});
