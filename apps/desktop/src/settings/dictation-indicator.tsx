import { Trans, useLingui } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import {
  HUD_BOTTOM_GAP,
  hudPositions,
  normalizeHudBottomGap,
  normalizeHudPosition,
} from "~/dictation/hud-position";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

export function DictationIndicatorSetting() {
  const { t } = useLingui();
  const os = platform();
  const position = normalizeHudPosition(
    useConfigValue("dictation_hud_position"),
    os,
  );
  const setPosition = useSetSettingValue("dictation_hud_position");
  const followPointer = useConfigValue("dictation_hud_follow_pointer");
  const setFollowPointer = useSetSettingValue("dictation_hud_follow_pointer");
  const bottomGap = normalizeHudBottomGap(
    useConfigValue("dictation_hud_bottom_gap"),
  );
  const setBottomGap = useSetSettingValue("dictation_hud_bottom_gap");
  const labels = {
    top: t`Top`,
    bottom: t`Bottom`,
    hidden: t`Hidden`,
    notch: t`Notch`,
  };

  return (
    <div className="flex flex-col gap-4">
      <SettingRow
        id="dictation-indicator"
        title={<Trans>Dictation indicator</Trans>}
        description={
          position === "notch" ? (
            <Trans>
              On a MacBook with a notch the indicator grows out of the notch; on
              other displays it sits at the top.
            </Trans>
          ) : position === "hidden" ? (
            <Trans>
              Nothing is shown; the start and stop sounds, if on, are the only
              cue.
            </Trans>
          ) : (
            <Trans>Where the indicator shows while you dictate.</Trans>
          )
        }
      >
        {(labelProps) => (
          <Select value={position} onValueChange={setPosition}>
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {hudPositions(os).map((option) => (
                <SelectItem key={option} value={option}>
                  {labels[option]}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      {position !== "hidden" && (
        <SettingSwitchRow
          id="indicator-follows-pointer"
          title={<Trans>Indicator follows the pointer</Trans>}
          description={
            <Trans>
              Show the indicator just below the mouse pointer, on whichever
              display it is, instead of at the top or bottom of the screen.
            </Trans>
          }
          checked={followPointer}
          onChange={setFollowPointer}
        />
      )}
      {position === "bottom" && !followPointer && (
        <SettingRow
          id="indicator-height"
          title={<Trans>Indicator height</Trans>}
          description={
            os === "macos" ? (
              <Trans>How far above the Dock the indicator sits.</Trans>
            ) : (
              <Trans>
                How far above the taskbar or the bottom of the screen the
                indicator sits.
              </Trans>
            )
          }
        >
          {(labelProps) => (
            <div className="flex w-full items-center gap-2">
              <input
                {...labelProps}
                type="range"
                min={0}
                max={HUD_BOTTOM_GAP.max}
                step={4}
                value={bottomGap}
                onChange={(event) =>
                  setBottomGap(Number(event.currentTarget.value))
                }
                className="accent-foreground min-w-0 flex-1 cursor-pointer"
              />
              <span className="text-muted-foreground w-12 text-right text-xs tabular-nums">
                {t`${bottomGap} pt`}
              </span>
            </div>
          )}
        </SettingRow>
      )}
    </div>
  );
}
