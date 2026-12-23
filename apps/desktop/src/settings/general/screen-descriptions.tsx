import { Trans } from "@lingui/react/macro";

import { ChosenModelSetting } from "./chosen-model";

import { isLocalLlmProvider } from "~/settings/ai/llm/browse";
import { modelSupportsImageInput } from "~/settings/ai/shared/model-capabilities";
import { useSetSettingValue } from "~/settings/queries";
import { SettingSwitchRow } from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

/** Describing what is shared on screen, with a vision model chosen just for it. */
export function ScreenDescriptionsSetting() {
  const checked = useConfigValue("meeting_screen_descriptions");
  const setChecked = useSetSettingValue("meeting_screen_descriptions");
  const inSummary = useConfigValue("meeting_screen_descriptions_in_summary");
  const setInSummary = useSetSettingValue(
    "meeting_screen_descriptions_in_summary",
  );
  return (
    <>
      <SettingSwitchRow
        id="describe-shared-screens"
        title={<Trans>Describe shared screens</Trans>}
        description={
          <Trans>
            While a meeting records, an AI model that reads images describes
            each captured screen. The descriptions show in the note and agents
            can read them.
          </Trans>
        }
        checked={checked}
        onChange={setChecked}
      />
      {checked && (
        <div className="border-border flex flex-col gap-4 border-l-2 pl-4">
          <VisionModel />
          <SettingSwitchRow
            title={<Trans>Use descriptions in the summary</Trans>}
            description={
              <Trans>
                Gives the descriptions to the model that writes the summary,
                with the transcript.
              </Trans>
            }
            checked={inSummary}
            onChange={setInSummary}
          />
        </div>
      )}
    </>
  );
}

function VisionModel() {
  return (
    <ChosenModelSetting
      providerKey="meeting_screen_descriptions_provider"
      modelKey="meeting_screen_descriptions_model"
      title={<Trans>Model that reads images</Trans>}
      description={
        <Trans>
          From the providers you set up in Intelligence. On a local server,
          choose one that accepts images.
        </Trans>
      }
      cloud={
        <Trans>
          This model runs in the cloud: a picture of every new screen shared in
          your meetings is sent to its provider.
        </Trans>
      }
      missing={
        <Trans>
          Nothing is described until you choose a model that is set up.
        </Trans>
      }
      // Which models of a server on this computer read images can't be told
      // from their names.
      offer={(provider, model) =>
        isLocalLlmProvider(provider) || modelSupportsImageInput(provider, model)
      }
    />
  );
}
