import { Trans } from "@lingui/react/macro";

import { AccentColorSelector } from "./accent-color";
import { AppIconSelector } from "./app-icon";
import { InterfaceZoomSettings } from "./interface-zoom";
import { SidebarItemFieldsSettings } from "./sidebar-item-fields";
import { ThemeSelector } from "./theme";
import { TimeFormatSettings } from "./time-format";

import { SettingsPageTitle } from "~/settings/page-title";

export function SettingsAppearance() {
  return (
    <div className="flex max-w-5xl flex-col gap-10">
      <SettingsPageTitle title={<Trans>Appearance</Trans>} />
      <ThemeSelector />
      <AccentColorSelector />
      <InterfaceZoomSettings />
      <TimeFormatSettings />
      <AppIconSelector />
      <SidebarItemFieldsSettings />
    </div>
  );
}
