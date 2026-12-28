import { Trans } from "@lingui/react/macro";

import { OnboardingButton } from "./shared";

import { SettingToggle } from "~/settings/toggle";

export function MeetingsStep({ onContinue }: { onContinue: () => void }) {
  return (
    <div className="flex max-w-xl flex-col gap-5">
      <SettingToggle
        setting="notification_detect"
        title={<Trans>Tell me when a meeting starts</Trans>}
        description={
          <Trans>
            When a call app uses the microphone. Nothing is recorded until you
            click.
          </Trans>
        }
      />
      <SettingToggle
        setting="show_floating_bar"
        title={<Trans>Show floating bar</Trans>}
        description={
          <Trans>Control listening without reopening Librelog.</Trans>
        }
      />
      <SettingToggle
        setting="auto_summary"
        title={<Trans>Summarize automatically</Trans>}
        description={
          <Trans>As soon as the recording ends and is transcribed.</Trans>
        }
      />
      <SettingToggle
        setting="summary_suggest_tags"
        title={<Trans>Suggest folders for each note</Trans>}
        description={
          <Trans>
            Such as Client / Aurora. You accept or dismiss each one.
          </Trans>
        }
      />
      <p className="text-muted-foreground text-xs">
        <Trans>You can change this later in Settings › AI notes.</Trans>
      </p>
      <OnboardingButton onClick={onContinue}>
        <Trans>Continue</Trans>
      </OnboardingButton>
    </div>
  );
}
