import { useLingui } from "@lingui/react/macro";

import { SpeakerHigh } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@anlg/ui/components/ui/popover";
import {
  Select,
  SelectContent,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";
import { cn } from "@anlg/utils";

import { useConfigValue } from "~/shared/config";
import {
  ALL_AUDIO,
  MeetingAudioSourceItems,
  useMeetingAudioSources,
} from "~/stt/meeting-audio-source";
import { useMeetingAudio } from "~/stt/meeting-audio-status";

/**
 * Picks what this meeting records from the computer, before or while it
 * records. The choice lasts until the recording stops; Settings stay.
 */
export function MeetingAudioSourcePicker({ sessionId }: { sessionId: string }) {
  const { t } = useLingui();
  const setting = useConfigValue("meeting_audio_source");
  const choice = useMeetingAudio((state) => state.choice);
  const missing = useMeetingAudio((state) => state.missing);
  const sources = useMeetingAudioSources();
  const source = choice?.sessionId === sessionId ? choice.source : setting;
  const label = t`Meeting audio`;

  return (
    <Popover
      onOpenChange={(open) => {
        if (open) void sources.refetch();
      }}
    >
      <PopoverTrigger asChild>
        <Button
          type="button"
          size="icon"
          variant="ghost"
          data-tauri-drag-region="false"
          aria-label={label}
          title={label}
          className={cn([
            "size-7 shrink-0",
            source && "text-primary",
            missing && "text-amber-600",
          ])}
        >
          <SpeakerHigh className="size-4" />
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-72 space-y-1 p-3">
        <p className="text-xs font-medium" id="meeting-audio-source-picker">
          {t`Record from this computer`}
        </p>
        <Select
          value={source || ALL_AUDIO}
          onValueChange={(value) =>
            useMeetingAudio.setState({
              choice: {
                sessionId,
                source: value === ALL_AUDIO ? "" : value,
              },
            })
          }
        >
          <SelectTrigger
            aria-labelledby="meeting-audio-source-picker"
            className="h-7 w-full"
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <MeetingAudioSourceItems sources={sources.data} selected={source} />
          </SelectContent>
        </Select>
        <p className="text-muted-foreground text-xs">
          {missing
            ? t`It can't be heard right now, so everything is being recorded.`
            : t`For this meeting only. Your microphone is recorded too. An app must be playing to be listed.`}
        </p>
      </PopoverContent>
    </Popover>
  );
}
