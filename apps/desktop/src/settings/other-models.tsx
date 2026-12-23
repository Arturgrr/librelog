import { Trans } from "@lingui/react/macro";

import { Button } from "@anlg/ui/components/ui/button";

import { DictationWakeWordSettings } from "./dictation-wake-word";
import { SettingsPage, SettingsSection } from "./page";
import { SearchByMeaning } from "./search-by-meaning";
import { SettingToggle } from "./toggle";

import { openSettingsPage } from "~/settings/links";

/** Small models with one job, which run on this computer. */
export function SettingsOtherModels() {
  return (
    <SettingsPage
      title={<Trans>Other models</Trans>}
      lead={
        <Trans>
          Small models with one job each. They run on this computer.
        </Trans>
      }
    >
      <SearchByMeaning />
      <SettingsSection
        title={<Trans>Telling voices apart</Trans>}
        description={
          <Trans>
            Comes with Librelog. It learns the voice of who you name in a
            transcript and recognizes it in later meetings.
          </Trans>
        }
        action={
          <Button
            size="sm"
            variant="ghost"
            onClick={() => openSettingsPage("notes", "voices")}
          >
            <Trans>More in Voices</Trans>
          </Button>
        }
      >
        <SettingToggle
          setting="refine_speakers"
          title={<Trans>Separate speakers after meetings</Trans>}
        />
        <SettingToggle
          setting="remember_speakers"
          title={<Trans>Remember speakers</Trans>}
        />
      </SettingsSection>
      <SettingsSection
        title={<Trans>Wake word</Trans>}
        description={
          <Trans>
            A small model listens for the phrase that starts a dictation.
          </Trans>
        }
      >
        <DictationWakeWordSettings />
      </SettingsSection>
    </SettingsPage>
  );
}
