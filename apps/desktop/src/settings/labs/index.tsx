import { Trans, useLingui } from "@lingui/react/macro";
import { platform } from "@tauri-apps/plugin-os";

import { Button } from "@anlg/ui/components/ui/button";
import { Switch } from "@anlg/ui/components/ui/switch";

import {
  availableExperiments,
  type Experiment,
  type LabGroup,
} from "./experiments";

import { screenHistoryAvailable } from "~/screen-history/system";
import { openSettingsPage, revealSetting } from "~/settings/links";
import { useKnowsMyVoice } from "~/settings/own-voice";
import { SettingsPage, SettingsSection } from "~/settings/page";
import { useSetSettingValues } from "~/settings/queries";
import { settingPlace } from "~/settings/search-index";
import { ManagedNote, SettingRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { isManaged, managedValue } from "~/shared/managed-policy";

const GROUPS: LabGroup[] = ["dictation", "meetings", "screen", "models"];

/** Every experimental feature with its switch, in one place. */
export function SettingsLabs() {
  const { t } = useLingui();
  const experiments = availableExperiments(platform(), {
    screenMemory: screenHistoryAvailable(),
  });
  const titles: Record<LabGroup, string> = {
    dictation: t`Dictation`,
    meetings: t`Meetings`,
    screen: t`Screen`,
    models: t`Models`,
  };

  return (
    <SettingsPage
      title={<Trans>Labs</Trans>}
      lead={
        <Trans>
          Features still being tried out. They can change, fail or go away.
        </Trans>
      }
    >
      {isManaged("labs") ? (
        <ManagedNote />
      ) : (
        GROUPS.map((group) => {
          const rows = experiments.filter((entry) => entry.group === group);
          return rows.length > 0 ? (
            <SettingsSection key={group} title={titles[group]}>
              {rows.map((experiment) => (
                <ExperimentRow
                  key={experiment.setting}
                  experiment={experiment}
                />
              ))}
            </SettingsSection>
          ) : null;
        })
      )}
    </SettingsPage>
  );
}

function ExperimentRow({ experiment }: { experiment: Experiment }) {
  const { t, i18n } = useLingui();
  const { setting, needs = [], row, page, ownVoice } = experiment;
  const on = useConfigValue(setting) === true;
  const assistantName = useConfigValue("dictation_assistant_name").trim();
  const knowsVoice = useKnowsMyVoice();
  const setValues = useSetSettingValues();
  const title = i18n._(experiment.title);
  const missing =
    (ownVoice !== undefined && !knowsVoice) ||
    (setting === "dictation_answer_panel" && !assistantName);

  const open = () => {
    const place = row ? settingPlace(row) : page;
    if (!place) return;
    openSettingsPage(place.tab, place.section ?? undefined);
    if (row) revealSetting(row);
  };

  return (
    <SettingRow
      title={title}
      description={
        <>
          {i18n._(experiment.description)}
          {ownVoice && !knowsVoice && (
            <>
              {" "}
              <Trans>Librelog doesn't know your voice yet.</Trans>
            </>
          )}
        </>
      }
      controlWidth="content"
      managed={managedValue(setting) !== undefined || undefined}
    >
      {(labelProps) => (
        <div className="flex items-center gap-3">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-label={t`Settings of ${title}`}
            onClick={open}
          >
            <Trans>Settings</Trans>
          </Button>
          <Switch
            {...labelProps}
            checked={on}
            disabled={missing && !on}
            onCheckedChange={(checked) =>
              setValues({
                ...(checked
                  ? Object.fromEntries(needs.map((key) => [key, true]))
                  : {}),
                [setting]: checked,
              })
            }
          />
        </div>
      )}
    </SettingRow>
  );
}
