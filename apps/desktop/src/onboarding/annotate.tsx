import { Trans } from "@lingui/react/macro";

import { ScreenRecordingBlock } from "./permissions";
import { OnboardingButton } from "./shared";

import { annotateOnMac } from "~/annotate/system";
import { TranscriptionModelSetting } from "~/settings/model-select";
import { SettingToggle } from "~/settings/toggle";
import { useConfigValue } from "~/shared/config";
import { RowCard } from "~/shared/ui/page";
import { ShortcutRow } from "~/shortcuts/row";

export function AnnotateStep({ onContinue }: { onContinue: () => void }) {
  const enabled = useConfigValue("annotate_enabled");

  return (
    <div className="flex max-w-xl flex-col gap-5">
      <SettingToggle
        setting="annotate_enabled"
        title={<Trans>Enable Annotate</Trans>}
        description={
          <Trans>You can change this later in Settings › Annotate.</Trans>
        }
      />
      {enabled ? (
        <>
          {annotateOnMac() ? <ScreenRecordingBlock /> : null}
          <RowCard>
            <ShortcutRow shortcut="annotate_shortcut" />
          </RowCard>
          <TranscriptionModelSetting
            feature="annotate"
            linked={false}
            description={
              <Trans>
                Writes down what you say while you annotate. It can be different
                from the one for notes.
              </Trans>
            }
          />
        </>
      ) : null}
      <OnboardingButton onClick={onContinue}>
        <Trans>Continue</Trans>
      </OnboardingButton>
    </div>
  );
}
