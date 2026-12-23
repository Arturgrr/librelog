import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { commands as screenHistory } from "@anlg/plugin-screen-history";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { ScreenTextStatus } from "./dictation-screen-text";
import { ExclusionsForm } from "./exclusions-form";
import { ChosenModelSetting } from "./general/chosen-model";

import { annotateOnLinux } from "~/annotate/system";
import { localizeExternalMessage } from "~/i18n/external-messages";
import {
  SCREEN_MEMORY_QUERY_KEY,
  useMemoryUsage,
} from "~/screen-history/queries";
import { MemoryState } from "~/screen-history/state-line";
import { unwrap } from "~/screen-history/system";
import { SettingsSection } from "~/settings/page";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { DestructiveConfirmationDialog } from "~/shared/ui/destructive-confirmation-dialog";
import { RowCard } from "~/shared/ui/page";
import { ShortcutRow } from "~/shortcuts/row";
import { useTabs } from "~/store/zustand/tabs";

const DAYS = [1, 3, 7, 14, 30, 90];
const SIZES_MB = [512, 1024, 2048, 5120, 10240];

/** The screen memory's switch, what it leaves out and its limits. */
export function ScreenMemorySettings() {
  const enabled = useConfigValue("screen_memory_enabled");
  const setEnabled = useSetSettingValue("screen_memory_enabled");
  const usage = useMemoryUsage();
  const holds = (usage.data?.moments ?? 0) > 0;
  const openNew = useTabs((state) => state.openNew);

  return (
    <>
      <div className="flex flex-col gap-6">
        <SettingSwitchRow
          id="enable-screen-memory"
          title={<Trans>Remember what was on screen</Trans>}
          description={
            <Trans>
              Experimental. Every 10 seconds, takes a picture of the window in
              front and reads its text, so you can find it later. Both stay on
              this computer and are never synced. Locked screens, password
              managers and private windows are left out.
            </Trans>
          }
          checked={enabled}
          onChange={setEnabled}
        />
        {enabled && (
          <>
            <MemoryState />
            <ScreenTextStatus />
            {annotateOnLinux() && (
              <p className="text-muted-foreground text-xs">
                <Trans>
                  On Wayland, only windows that run through XWayland can be
                  pictured. The others are skipped.
                </Trans>
              </p>
            )}
            <RowCard>
              <ShortcutRow shortcut="screen_memory_shortcut" />
            </RowCard>
          </>
        )}
      </div>
      {(enabled || holds) && (
        <Button
          variant="outline"
          className="self-start"
          onClick={() => openNew({ type: "screen_memory" })}
        >
          <Trans>Open screen memory</Trans>
        </Button>
      )}
      {(enabled || holds) && <DailyRecap />}
      {enabled && <LeftOut />}
      {(enabled || holds) && <Limits />}
    </>
  );
}

function DailyRecap() {
  const daily = useConfigValue("screen_memory_daily_recap");
  const setDaily = useSetSettingValue("screen_memory_daily_recap");
  return (
    <SettingsSection title={<Trans>Daily recap</Trans>}>
      <ChosenModelSetting
        providerKey="screen_memory_recap_provider"
        modelKey="screen_memory_recap_model"
        title={<Trans>Model that writes recaps</Trans>}
        description={
          <Trans>From the providers you set up in Intelligence.</Trans>
        }
        cloud={
          <Trans>
            This model runs in the cloud: the text read on your screen that day
            is sent to its provider. Pictures are not.
          </Trans>
        }
        missing={<Trans>No recap is written until you choose a model.</Trans>}
      />
      <SettingSwitchRow
        id="screen-memory-daily-recap"
        title={<Trans>Write a recap every day</Trans>}
        description={
          <Trans>
            Writes yesterday's recap by itself while the screen memory is on.
          </Trans>
        }
        checked={daily}
        onChange={setDaily}
      />
    </SettingsSection>
  );
}

function LeftOut() {
  const anyBrowser = useConfigValue("screen_memory_any_browser");
  const setAnyBrowser = useSetSettingValue("screen_memory_any_browser");
  return (
    <section className="flex flex-col gap-4">
      <ExclusionsForm
        setting="screen_history_exclusions"
        title={<Trans>What is left out</Trans>}
        description={
          <Trans>
            The screen memory and the replay never keep these apps and websites,
            nor those dictation never reads. Password managers are always left
            out.
          </Trans>
        }
        unreadable={
          <Trans>
            Your list of apps to leave out could not be read, so nothing is kept
            until you save it again.
          </Trans>
        }
        apps={<Trans>Leave out these apps</Trans>}
        websites={<Trans>Leave out these websites</Trans>}
      />
      <SettingSwitchRow
        id="screen-memory-any-browser"
        title={<Trans>Browsers that hide which windows are private</Trans>}
        description={
          <Trans>
            Some browsers, such as Safari and Chrome on a Mac, don't tell other
            apps which windows are private. They are left out unless you turn
            this on, and then their private windows are kept too. Websites are
            recognized by the window's title there.
          </Trans>
        }
        checked={anyBrowser}
        onChange={setAnyBrowser}
      />
    </section>
  );
}

function Limits() {
  const { t, i18n } = useLingui();
  const queryClient = useQueryClient();
  const days = useConfigValue("screen_memory_keep_days");
  const setDays = useSetSettingValue("screen_memory_keep_days");
  const size = useConfigValue("screen_memory_max_mb");
  const setSize = useSetSettingValue("screen_memory_max_mb");
  const usage = useMemoryUsage();
  const [confirming, setConfirming] = useState(false);
  const clear = useMutation({
    mutationFn: async () => unwrap(await screenHistory.deleteMemory()),
    onSuccess: () => {
      setConfirming(false);
      return queryClient.resetQueries({ queryKey: [SCREEN_MEMORY_QUERY_KEY] });
    },
  });
  const number = (value: number) =>
    new Intl.NumberFormat(i18n.locale, { maximumFractionDigits: 1 }).format(
      value,
    );
  const used = number((usage.data?.bytes ?? 0) / 1024 / 1024);
  const moments = number(usage.data?.moments ?? 0);

  return (
    <section className="flex flex-col gap-4">
      <SettingRow
        id="screen-memory-keep-days"
        title={<Trans>Keep screen memory for</Trans>}
        description={<Trans>Older pictures and text are deleted.</Trans>}
      >
        {(labelProps) => (
          <Select
            value={String(days)}
            onValueChange={(next) => void setDays(Number(next))}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {DAYS.map((option) => (
                <SelectItem key={option} value={String(option)}>
                  {option === 1 ? t`1 day` : t`${option} days`}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      <SettingRow
        id="screen-memory-max-size"
        title={<Trans>Use at most</Trans>}
        description={
          <Trans>Past this size, the oldest pictures are deleted first.</Trans>
        }
      >
        {(labelProps) => (
          <Select
            value={String(size)}
            onValueChange={(next) => void setSize(Number(next))}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {SIZES_MB.map((option) => (
                <SelectItem key={option} value={String(option)}>
                  {option < 1024 ? `${option} MB` : `${option / 1024} GB`}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      <div className="flex items-center justify-between gap-4">
        <p className="text-muted-foreground text-xs">
          <Trans>
            {moments} pictures, {used} MB on this computer.
          </Trans>
        </p>
        <Button
          variant="outline"
          size="sm"
          disabled={(usage.data?.moments ?? 0) === 0}
          onClick={() => setConfirming(true)}
        >
          <Trans>Delete everything</Trans>
        </Button>
      </div>
      <DestructiveConfirmationDialog
        open={confirming}
        onOpenChange={setConfirming}
        title={<Trans>Delete the screen memory?</Trans>}
        description={
          clear.isError ? (
            localizeExternalMessage(clear.error.message)
          ) : (
            <Trans>
              Every picture, the text read in them and every recap are deleted
              from this computer. This cannot be undone.
            </Trans>
          )
        }
        confirmLabel={<Trans>Delete everything</Trans>}
        isPending={clear.isPending}
        onConfirm={() => clear.mutate()}
      />
    </section>
  );
}
