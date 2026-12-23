import { Trans } from "@lingui/react/macro";

import { Button } from "@anlg/ui/components/ui/button";
import { Switch } from "@anlg/ui/components/ui/switch";

import { captureOnLinux } from "~/capture/system";
import { useSystemShortcuts } from "~/capture/system-shortcuts";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { SettingRow } from "~/settings/setting-row";

/** The switch that hands ⌘⇧3, ⌘⇧4 and ⌘⇧5 to Librelog; macOS only. */
export function ReplaceSystemShortcuts() {
  return captureOnLinux() ? null : <MacShortcutsSwitch />;
}

function MacShortcutsSwitch() {
  const system = useSystemShortcuts();
  const status = system.status.data;
  const state = system.status.isError
    ? null
    : !status
      ? null
      : status.replaced && !status.area && !status.fullscreen && !status.options
        ? "replaced"
        : !status.area && !status.fullscreen && !status.options
          ? "off"
          : "on";

  return (
    <div className="flex flex-col gap-3">
      <SettingRow
        title={<Trans>Replace the macOS screenshot shortcuts</Trans>}
        description={
          <>
            <Trans>
              Turns off macOS's ⌘⇧3, ⌘⇧4 and ⌘⇧5 and uses them for Capture full
              screen, Capture area and Record screen (⌘⇧6 records a GIF).
              Turning this off gives them back to macOS.
            </Trans>{" "}
            {state === "replaced" ? (
              <Trans>macOS shortcuts: replaced by Librelog.</Trans>
            ) : state === "on" ? (
              <Trans>macOS shortcuts: on.</Trans>
            ) : state === "off" ? (
              <Trans>macOS shortcuts: off.</Trans>
            ) : null}
          </>
        }
        controlWidth="content"
      >
        {(labelProps) => (
          <Switch
            {...labelProps}
            checked={system.replaced}
            disabled={system.pending}
            onCheckedChange={system.setReplaced}
          />
        )}
      </SettingRow>
      {system.needsManualStep && (
        <div
          role="status"
          className="bg-muted/40 flex flex-col gap-2 rounded-lg border p-3 text-sm"
        >
          <p>
            <Trans>
              macOS kept some of its screenshot shortcuts on. Open System
              Settings → Keyboard → Keyboard Shortcuts → Screenshots and turn
              the shortcuts off, then check again.
            </Trans>
          </p>
          <div className="flex flex-wrap gap-2">
            <Button
              type="button"
              size="sm"
              variant="outline"
              onClick={system.openKeyboardSettings}
            >
              <Trans>Open Keyboard Settings</Trans>
            </Button>
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={system.pending}
              onClick={system.checkAgain}
            >
              <Trans>Check again</Trans>
            </Button>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              disabled={system.pending}
              onClick={() => system.setReplaced(false)}
            >
              <Trans>Keep the macOS shortcuts</Trans>
            </Button>
          </div>
        </div>
      )}
      {system.error && (
        <p role="alert" className="text-destructive text-sm">
          {localizeExternalMessage(system.error.message)}
        </p>
      )}
    </div>
  );
}
