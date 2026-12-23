import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { commands as opener } from "@anlg/plugin-opener2";
import {
  commands as screenHistory,
  type Hold,
} from "@anlg/plugin-screen-history";
import { commands as shortcutCommands } from "@anlg/plugin-shortcut";
import { Button } from "@anlg/ui/components/ui/button";

import {
  ShortcutSettingRow,
  useShortcutsTakenFromActions,
} from "./dictation-shortcut-extra";

import { annotateOnLinux } from "~/annotate/system";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { useScreenHistoryStatus } from "~/screen-history/state";
import { unwrap, useScreenHistoryExclusions } from "~/screen-history/system";
import { setSettingValue, useSetSettingValue } from "~/settings/queries";
import type { SettingId } from "~/settings/search-index";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/** Why nothing is kept for now. */
export function HoldReason({ hold }: { hold: Hold }) {
  switch (hold) {
    case "paused":
      return <Trans>Paused.</Trans>;
    case "locked":
      return <Trans>Paused while the screen is locked.</Trans>;
    case "lock_unknown":
      return (
        <Trans>
          Paused: this desktop doesn't say whether the screen is locked.
        </Trans>
      );
    case "excluded":
      return <Trans>Paused: the app or website in front is left out.</Trans>;
    case "unknown_app":
      return <Trans>Paused: Librelog can't tell which app is in front.</Trans>;
    case "unverified_browser":
      return (
        <Trans>
          Paused: this browser doesn't tell which of its windows are private.
        </Trans>
      );
  }
}

/** Why neither may run, whatever its own switch says. */
export function HistoryBlocked() {
  const privacy = useConfigValue("privacy_mode");
  const exclusions = useScreenHistoryExclusions();
  if (privacy) return <Trans>Paused while Privacy Mode is on.</Trans>;
  if (exclusions === null) {
    return (
      <Trans>
        Your list of apps to leave out could not be read, so nothing is kept
        until you save it again.
      </Trans>
    );
  }
  return null;
}

/** The last 15 seconds of the screen, saved with a shortcut. */
export function ReplaySettings() {
  const { t } = useLingui();
  const enabled = useConfigValue("replay_enabled");
  const setEnabled = useSetSettingValue("replay_enabled");
  const status = useScreenHistoryStatus((state) => state.status?.replay);
  const reveal = useMutation({
    mutationFn: async () => {
      const dir = unwrap(await screenHistory.replaysDir());
      unwrap(await opener.openPath(dir, null));
    },
  });

  return (
    <div className="flex flex-col gap-3">
      <SettingSwitchRow
        id="enable-replay"
        title={<Trans>Keep the last 15 seconds of the screen</Trans>}
        description={
          annotateOnLinux() ? (
            <Trans>
              Something just happened and you weren't recording? A shortcut
              saves it as a video. Your desktop asks which screen to share. The
              seconds stay in memory and nothing is written until you save.
              Nothing is kept while an app or website you leave out of the
              screen memory or of dictation is in front.
            </Trans>
          ) : (
            <Trans>
              Something just happened and you weren't recording? A shortcut
              saves it as a video, without sound. The seconds stay in memory and
              nothing is written until you save. Apps and websites you leave out
              of the screen memory or of dictation are not kept.
            </Trans>
          )
        }
        checked={enabled}
        onChange={setEnabled}
      />
      {enabled && (
        <div className="border-border flex flex-col gap-4 border-l-2 pl-4">
          <p className="text-muted-foreground text-xs" role="status">
            {!status || status.phase === "off" ? (
              <HistoryBlocked />
            ) : status.phase === "starting" ? (
              <Trans>Starting…</Trans>
            ) : status.phase === "on" ? (
              <Trans>On. Librelog's menu shows it while it runs.</Trans>
            ) : status.phase === "held" && status.hold ? (
              <HoldReason hold={status.hold} />
            ) : (
              <span className="text-destructive">
                {localizeExternalMessage(status.error ?? "")}{" "}
                <Trans>Turn it off and on to try again.</Trans>
              </span>
            )}
          </p>
          <HistoryShortcut
            id="replay-shortcut"
            setting="replay_shortcut"
            title={<Trans>Save replay shortcut</Trans>}
            description={
              <Trans>Saves the last 15 seconds as a video, in any app.</Trans>
            }
            captureLabel={t`New Save replay shortcut`}
          />
          <Button
            variant="outline"
            size="sm"
            className="self-start"
            disabled={reveal.isPending}
            onClick={() => reveal.mutate()}
          >
            <Trans>Show replays folder</Trans>
          </Button>
          {reveal.isError && (
            <p role="alert" className="text-destructive text-sm">
              {localizeExternalMessage(reveal.error.message)}
            </p>
          )}
        </div>
      )}
    </div>
  );
}

/** An optional shortcut of the replay or the screen memory. */
export function HistoryShortcut({
  id,
  setting,
  title,
  description,
  captureLabel,
}: {
  id: SettingId;
  setting: "replay_shortcut" | "screen_memory_shortcut";
  title: React.ReactNode;
  description: React.ReactNode;
  captureLabel: string;
}) {
  const value = useConfigValue(setting);
  const taken = useShortcutsTakenFromActions(value);
  const error = useScreenHistoryStatus((state) => state.shortcutError);
  return (
    <ShortcutSettingRow
      id={id}
      title={title}
      description={description}
      value={value}
      emptyLabel={<Trans>Add shortcut</Trans>}
      captureLabel={captureLabel}
      validate={async (next) => {
        const result = await shortcutCommands.validateCapture(next, taken);
        return result.status === "error"
          ? localizeExternalMessage(result.error)
          : null;
      }}
      save={(next) => setSettingValue(setting, next)}
      reset={value ? { label: <Trans>Remove</Trans>, value: "" } : null}
      status={value ? error : null}
    />
  );
}
