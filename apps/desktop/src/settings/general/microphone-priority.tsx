import { Trans, useLingui } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";

import { commands as transcriptionCommands } from "@anlg/plugin-transcription";
import { ArrowDown, ArrowUp, X } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { useSetSettingValue } from "~/settings/queries";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/**
 * The microphones to record from, most preferred first: dictation and
 * meetings use the first one connected, and a meeting moves down the list
 * when its microphone disconnects.
 */
export function MicrophonePrioritySetting() {
  const { t } = useLingui();
  const priority = useConfigValue("microphone_priority");
  const setPriority = useSetSettingValue("microphone_priority");
  const microphones = useQuery({
    queryKey: ["microphone-devices"],
    queryFn: async () => {
      const result = await transcriptionCommands.listMicrophoneDevices();
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
    refetchInterval: 3_000,
  });
  const connected = microphones.data ?? [];
  const addable = [...new Set(connected)]
    .filter((device) => !priority.includes(device))
    .sort((a, b) => a.localeCompare(b));
  const save = (next: string[]) => setPriority(JSON.stringify(next));
  const move = (from: number, to: number) => {
    const next = priority.slice();
    const [device] = next.splice(from, 1);
    next.splice(to, 0, device!);
    save(next);
  };

  return (
    <div className="flex flex-col gap-2">
      <SettingRow
        id="microphone-priority"
        title={<Trans>Microphone order</Trans>}
        description={
          <Trans>
            Dictation and meetings record from the first microphone in this list
            that is connected, ahead of the one chosen above. A meeting moves to
            the next one if its microphone disconnects; one that comes back is
            used from the next recording.
          </Trans>
        }
      >
        {(labelProps) => (
          <Select
            value=""
            onValueChange={(device) => save([...priority, device])}
            disabled={addable.length === 0}
          >
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue placeholder={t`Add microphone`} />
            </SelectTrigger>
            <SelectContent className="max-h-64">
              {addable.map((device) => (
                <SelectItem key={device} value={device}>
                  {device}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      {priority.length > 0 && (
        <ol className="flex flex-col gap-1">
          {priority.map((device, index) => (
            <li
              key={device}
              className="flex items-center gap-2 rounded-md border px-2 py-1 text-sm"
            >
              <span className="text-muted-foreground w-4 text-xs tabular-nums">
                {index + 1}
              </span>
              <span className="min-w-0 flex-1 truncate">{device}</span>
              {microphones.data && !connected.includes(device) && (
                <span className="text-muted-foreground shrink-0 text-xs">
                  <Trans>Not connected</Trans>
                </span>
              )}
              <Button
                type="button"
                size="icon"
                variant="ghost"
                aria-label={t`Move ${device} up`}
                disabled={index === 0}
                onClick={() => move(index, index - 1)}
              >
                <ArrowUp />
              </Button>
              <Button
                type="button"
                size="icon"
                variant="ghost"
                aria-label={t`Move ${device} down`}
                disabled={index === priority.length - 1}
                onClick={() => move(index, index + 1)}
              >
                <ArrowDown />
              </Button>
              <Button
                type="button"
                size="icon"
                variant="ghost"
                aria-label={t`Remove ${device}`}
                onClick={() => save(priority.filter((_, at) => at !== index))}
              >
                <X />
              </Button>
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}
