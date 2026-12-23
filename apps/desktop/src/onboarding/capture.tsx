import { Trans } from "@lingui/react/macro";

import { Switch } from "@anlg/ui/components/ui/switch";

import { ScreenRecordingBlock } from "./permissions";
import { OnboardingButton } from "./shared";

import { captureOnLinux } from "~/capture/system";
import { useSystemShortcuts } from "~/capture/system-shortcuts";
import { ReplaceSystemShortcuts } from "~/settings/capture-shortcuts";
import { setSettingValue } from "~/settings/queries";
import { SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { RowCard } from "~/shared/ui/page";
import { ShortcutRow } from "~/shortcuts/row";

/** Turns Capture off again, and gives macOS its shortcuts back, when skipped. */
export function useSkipCapture(onNext: () => void) {
  const enabled = useConfigValue("capture_enabled");
  const system = useSystemShortcuts();
  return () => {
    if (enabled) system.disableCapture();
    onNext();
  };
}

export function CaptureStep({ onContinue }: { onContinue: () => void }) {
  const enabled = useConfigValue("capture_enabled");
  const system = useSystemShortcuts();

  return (
    <div className="flex max-w-xl flex-col gap-5">
      <SettingRow
        title={<Trans>Turn on screenshots and recordings</Trans>}
        description={
          <Trans>You can change this later in Settings › Captures.</Trans>
        }
        controlWidth="content"
      >
        {(labelProps) => (
          <Switch
            {...labelProps}
            checked={enabled}
            disabled={system.pending}
            onCheckedChange={(on) =>
              on
                ? void setSettingValue("capture_enabled", true)
                : system.disableCapture()
            }
          />
        )}
      </SettingRow>
      {enabled && (
        <>
          {captureOnLinux() ? null : <ScreenRecordingBlock />}
          <RowCard>
            <ShortcutRow shortcut="capture_shortcut_area" />
            <ShortcutRow shortcut="capture_shortcut_record" />
          </RowCard>
          <ReplaceSystemShortcuts />
          {captureOnLinux() ? (
            <p className="text-muted-foreground text-xs">
              <Trans>
                Your desktop asks before each capture, in its own dialog.
              </Trans>
            </p>
          ) : null}
        </>
      )}
      <OnboardingButton onClick={onContinue}>
        <Trans>Continue</Trans>
      </OnboardingButton>
    </div>
  );
}
