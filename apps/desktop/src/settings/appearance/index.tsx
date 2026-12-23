import { Trans } from "@lingui/react/macro";

import { AccentColorSelector } from "./accent-color";
import { AppIconSelector } from "./app-icon";
import { InterfaceZoomSettings } from "./interface-zoom";
import { SidebarItemFieldsSettings } from "./sidebar-item-fields";
import { ThemeSelector } from "./theme";
import { TimeFormatSettings } from "./time-format";

import { SettingsPage } from "~/settings/page";

export function SettingsAppearance() {
  return (
    <SettingsPage title={<Trans>Appearance</Trans>}>
      <ThemeSelector />
      <AccentColorSelector />
      <InterfaceZoomSettings />
      <TimeFormatSettings />
      <AppIconSelector />
      <SidebarItemFieldsSettings />
    </SettingsPage>
  );
}
