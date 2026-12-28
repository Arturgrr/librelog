import { Trans } from "@lingui/react/macro";

import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

export function SidebarItemFieldsSettings() {
  const showFolder = useConfigValue("sidebar_show_folder");
  const setShowFolder = useSetSettingValue("sidebar_show_folder");

  return (
    <section className="flex flex-col gap-4">
      <div>
        <h3 className="text-lg font-semibold">
          <Trans>Notes list</Trans>
        </h3>
        <p className="text-muted-foreground mt-1 text-sm">
          <Trans>Choose extra fields to show on each note.</Trans>
        </p>
      </div>
      <div className="flex flex-col gap-4">
        <SettingSwitchRow
          title={<Trans>Folders</Trans>}
          description={<Trans>Show the folders above the title.</Trans>}
          checked={showFolder}
          onChange={setShowFolder}
        />
      </div>
    </section>
  );
}
