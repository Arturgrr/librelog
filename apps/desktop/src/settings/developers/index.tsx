import { t } from "@lingui/core/macro";

import { commands as openerCommands } from "@anlg/plugin-opener2";
import { ArrowSquareOut } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";

import { LocalAgentsSection } from "./agents";
import { CliSettingsSections } from "./cli";
import { HooksSection } from "./hooks";
import { McpServerSection } from "./mcp-server";
import { TranscriptionApiSection } from "./transcription-api";
import { WebhooksSection } from "./webhooks";

import { CodingAgentSection } from "~/coding-agent/settings";
import { SettingsPageTitle } from "~/settings/page-title";
import { docsUrl } from "~/shared/links";

export { buildMcpConfiguration, getCliInstallNotification } from "./cli";

const DEVELOPERS_GUIDE_URL = docsUrl("agents/overview");

export function SettingsDevelopers() {
  return (
    <div className="flex flex-col gap-8">
      <div className="flex items-center justify-between gap-4">
        <SettingsPageTitle title={t`Developers`} />
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() =>
            void openerCommands.openUrl(DEVELOPERS_GUIDE_URL, null)
          }
        >
          {t`Guide`}
          <ArrowSquareOut className="size-3.5" />
        </Button>
      </div>
      <CliSettingsSections />
      <LocalAgentsSection />
      <McpServerSection />
      <CodingAgentSection />
      <TranscriptionApiSection />
      <WebhooksSection />
      <HooksSection />
    </div>
  );
}
