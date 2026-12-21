import { Trans, useLingui } from "@lingui/react/macro";

import { Input } from "@anlg/ui/components/ui/input";

import { useLiveQuery } from "~/db";
import { useSetSettingValue } from "~/settings/queries";
import { SETTING_CONTROL_CLASS, SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { useLocalUserId } from "~/shared/owner-user";
import { parseWordRadarTerms, wordRadarTermsFromText } from "~/stt/word-radar";

/** The watched words of the meeting word radar, typed as a comma list. */
export function MeetingWordRadarSetting() {
  const { t } = useLingui();
  const json = useConfigValue("meeting_word_radar");
  const setJson = useSetSettingValue("meeting_word_radar");
  const ownName = useOwnName();
  const text = parseWordRadarTerms(json).join(", ");

  return (
    <SettingRow
      id="meeting-word-radar"
      title={<Trans>Word radar</Trans>}
      description={
        <Trans>
          Get an alert when someone in the call says one of these words, like
          your name. Separate words with commas. Leave empty to turn it off.
        </Trans>
      }
    >
      {(labelProps) => (
        <Input
          {...labelProps}
          // Remounts on an outside change so the field never shows a stale list.
          key={text}
          defaultValue={text}
          placeholder={ownName ? t`e.g. ${ownName}` : t`e.g. your name`}
          className={SETTING_CONTROL_CLASS}
          onBlur={(event) => {
            const next = JSON.stringify(
              wordRadarTermsFromText(event.currentTarget.value),
            );
            if (next !== json) setJson(next);
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter") event.currentTarget.blur();
          }}
        />
      )}
    </SettingRow>
  );
}

function useOwnName(): string | null {
  const userId = useLocalUserId();
  const { data } = useLiveQuery<{ name: string | null }, string | null>({
    sql: "SELECT name FROM humans WHERE id = ? AND deleted_at IS NULL LIMIT 1",
    params: [userId ?? ""],
    mapRows: (rows) => rows[0]?.name?.trim() || null,
  });
  return data ?? null;
}
