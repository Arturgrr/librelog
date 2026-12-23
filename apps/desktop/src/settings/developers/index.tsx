import { Trans, useLingui } from "@lingui/react/macro";

import { commands as openerCommands } from "@anlg/plugin-opener2";
import { ArrowSquareOut } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { LocalAgentHistory, LocalAgentsSection } from "./agents";
import { CliSettingsSections } from "./cli";
import { HooksSection } from "./hooks";
import { McpServerSection } from "./mcp-server";
import { TranscriptionApiSection } from "./transcription-api";
import { WebhooksSection } from "./webhooks";

import { CodingAgentSection } from "~/coding-agent/settings";
import { SettingsPage } from "~/settings/page";
import { docsUrl } from "~/shared/links";

export { buildMcpConfiguration, getCliInstallNotification } from "./cli";

const DEVELOPERS_GUIDE_URL = docsUrl("agents/overview");

export function SettingsIntegrations() {
  const { t } = useLingui();
  return (
    <SettingsPage
      title={<Trans>Agents and integrations</Trans>}
      lead={
        <Trans>What other programs read from Librelog, and hear from it.</Trans>
      }
      sections={[
        {
          id: "agents",
          label: t`Agents`,
          content: (
            <>
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="self-start"
                onClick={() =>
                  void openerCommands.openUrl(DEVELOPERS_GUIDE_URL, null)
                }
              >
                <Trans>Guide</Trans>
                <ArrowSquareOut className="size-3.5" />
              </Button>
              <CliSettingsSections />
              <LocalAgentsSection />
              <McpServerSection />
              <CodingAgentSection />
            </>
          ),
        },
        { id: "history", label: t`History`, content: <LocalAgentHistory /> },
        {
          id: "developers",
          label: t`Developers`,
          content: <TranscriptionApiSection />,
        },
        {
          id: "webhooks",
          label: t`Webhooks and hooks`,
          content: (
            <>
              <WebhooksSection />
              <HooksSection />
            </>
          ),
        },
      ]}
    />
  );
}
