import { Trans, useLingui } from "@lingui/react/macro";

import { Button } from "@anlg/ui/components/ui/button";

import { saveOnboardingStep } from "~/onboarding/config";
import { SettingRow } from "~/settings/setting-row";
import { useTabs } from "~/store/zustand/tabs";
import { useListener } from "~/stt/contexts";

/** Opens the first setup again, over the notes and settings already there. */
export function SetUpAgainSetting() {
  const { t } = useLingui();
  const openNew = useTabs((state) => state.openNew);
  // The setup hides the controls that stop a recording.
  const recording = useListener(({ live }) => live.status !== "inactive");
  return (
    <SettingRow
      id="set-up-again"
      title={<Trans>First setup</Trans>}
      description={
        <Trans>
          Go through the first setup again. Your notes and settings stay as they
          are, except what you change there.
        </Trans>
      }
      controlWidth="content"
    >
      {({ "aria-describedby": describedBy }) => (
        <Button
          variant="ghost"
          size="sm"
          aria-describedby={describedBy}
          disabled={recording}
          title={recording ? t`Stop the recording first.` : undefined}
          onClick={() => {
            saveOnboardingStep(null);
            openNew({ type: "onboarding" });
          }}
        >
          <Trans>Set up again</Trans>
        </Button>
      )}
    </SettingRow>
  );
}
