import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";

import { commands as sfx, type SoundSet } from "@anlg/plugin-sfx";
import { Play } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { cn } from "@anlg/utils";

import { normalizeSoundSet, SOUND_SETS, soundLevel } from "~/dictation/sounds";
import { useSetSettingValue } from "~/settings/queries";
import { SettingRow, SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

export function DictationSoundSettings() {
  const { t, i18n } = useLingui();
  const sounds = useConfigValue("dictation_sounds");
  const setSounds = useSetSettingValue("dictation_sounds");
  const current = normalizeSoundSet(useConfigValue("dictation_sound_set"));
  const setSoundSet = useSetSettingValue("dictation_sound_set");
  const level = soundLevel(useConfigValue("dictation_sound_volume"));
  const setVolume = useSetSettingValue("dictation_sound_volume");
  const preview = useMutation({
    mutationFn: (set: SoundSet) => sfx.previewSet(set, level),
  });
  const percent = new Intl.NumberFormat(i18n.locale, { style: "percent" });
  const sets: Record<SoundSet, { name: string; description: string }> = {
    librelog: {
      name: t`Librelog`,
      description: t`The start and stop sounds Librelog has always played`,
    },
    classic: {
      name: t`Classic keys`,
      description: t`Two clicks to start, a swish to stop`,
    },
    kalimba: {
      name: t`Kalimba`,
      description: t`A kalimba motif that rises and comes home`,
    },
    click: { name: t`Click`, description: t`Mechanical key clicks` },
    soft: { name: t`Soft tone`, description: t`Warm, rounded blips` },
    wood: {
      name: t`Wood`,
      description: t`Soft marimba and hollow wood blocks`,
    },
    analog: { name: t`Warm synth`, description: t`A mellow analog synth` },
  };

  return (
    <div className="flex flex-col gap-4">
      <SettingSwitchRow
        id="dictation-sounds"
        title={<Trans>Dictation sounds</Trans>}
        description={
          <Trans>
            Play a short sound when dictation starts and stops, and with most
            sets when it is inserted, fails, or is cancelled. Muted while
            Librelog records a meeting.
          </Trans>
        }
        checked={sounds}
        onChange={setSounds}
      />
      {sounds && (
        <>
          <SettingRow
            title={<Trans>Sound volume</Trans>}
            description={<Trans>Of each sound's own level.</Trans>}
          >
            {(labelProps) => (
              <div className="flex w-full items-center gap-2">
                <input
                  {...labelProps}
                  type="range"
                  min={0}
                  max={100}
                  step={5}
                  value={Math.round(level * 100)}
                  onChange={(event) =>
                    setVolume(Number(event.currentTarget.value))
                  }
                  className="accent-foreground min-w-0 flex-1 cursor-pointer"
                />
                <span className="text-muted-foreground w-10 text-right text-xs tabular-nums">
                  {percent.format(level)}
                </span>
              </div>
            )}
          </SettingRow>
          <fieldset className="flex flex-col gap-1">
            <legend className="mb-2 text-sm font-medium">
              <Trans>Sound set</Trans>
            </legend>
            {SOUND_SETS.map((set) => {
              const { name, description } = sets[set];
              return (
                <div
                  key={set}
                  className={cn([
                    "flex items-center gap-2 rounded-md px-2 py-1.5",
                    set === current && "bg-muted",
                  ])}
                >
                  <label className="flex min-w-0 flex-1 cursor-pointer items-center gap-2">
                    <input
                      type="radio"
                      name="dictation-sound-set"
                      value={set}
                      checked={set === current}
                      onChange={() => {
                        setSoundSet(set);
                        preview.mutate(set);
                      }}
                      className="accent-foreground"
                    />
                    <span className="flex min-w-0 flex-col">
                      <span className="text-sm">{name}</span>
                      <span className="text-muted-foreground text-xs">
                        {description}
                      </span>
                    </span>
                  </label>
                  <Button
                    type="button"
                    size="icon"
                    variant="ghost"
                    aria-label={t`Play ${name}`}
                    disabled={level === 0}
                    onClick={() => preview.mutate(set)}
                  >
                    <Play className="size-3.5" />
                  </Button>
                </div>
              );
            })}
          </fieldset>
        </>
      )}
    </div>
  );
}
