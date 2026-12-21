import { Trans } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/** Offers people from the Contacts app while adding participants, on macOS. */
export function ContactSuggestionsSetting() {
  const enabled = useConfigValue("participants_from_macos_contacts");
  const setEnabled = useSetSettingValue("participants_from_macos_contacts");
  if (platform() !== "macos") return null;
  return (
    <SettingSwitchRow
      id="participants-from-contacts"
      title={<Trans>Suggest participants from Contacts</Trans>}
      description={
        <Trans>
          While you add a meeting's participants, also suggest people from the
          Contacts app, with their email, company and job title. macOS asks for
          access to your contacts the first time. They are only read on this
          Mac.
        </Trans>
      }
      checked={enabled}
      onChange={setEnabled}
    />
  );
}
