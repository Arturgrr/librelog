import { t } from "@lingui/core/macro";
import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useQuery } from "@tanstack/react-query";

import { commands as trayCommands } from "@anlg/plugin-tray";
import { CircleNotch } from "@anlg/ui/components/icons";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { AboutSettingsView } from "./about";
import { AppSettingsView, AutomaticUpdatesSetting } from "./app-settings";
import {
  CORE_TRANSCRIPTION_LANGUAGE_CODES,
  getAdditionalSpokenLanguages,
} from "./language";
import { MainLanguageView } from "./main-language";
import { NetworkProxySetting } from "./network-proxy";
import { SetUpAgainSetting } from "./set-up-again";
import { SpokenLanguagesView } from "./spoken-languages";
import { StorageSettingsRows } from "./storage";
import { TimezoneSelector } from "./timezone";
import { WeekStartSelector } from "./week-start";

import { SettingsPage, SettingsSection } from "~/settings/page";
import {
  type StoredSettingValues,
  useSetSettingValue,
  useSetSettingValues,
  useStoredSettingValuesQuery,
} from "~/settings/queries";
import { ReleaseNotes } from "~/settings/release-notes";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { SetupList } from "~/setup/card";
import { isAppStoreBuild } from "~/shared/app-store";
import { resolveConfigValues, useConfigValue } from "~/shared/config";
import { HOME_SCREENS, homeScreen } from "~/shared/home-screen";
import { detectsSpokenLanguage } from "~/stt/capabilities";
import { sttSelection } from "~/stt/features";

const LANGUAGE_FORM_KEYS = [
  "ai_language",
  "spoken_languages",
  "spoken_language_auto",
  "summary_use_main_language",
  "current_stt_provider",
  "current_stt_model",
] as const;

export function SettingsApp() {
  const { data, isLoading, error } = useStoredSettingValuesQuery();
  const trayIcons = useQuery({
    queryKey: ["tray-icon-shown-by-desktop"],
    queryFn: async () => {
      const result = await trayCommands.trayIconShownByDesktop();
      if (result.status === "error") throw new Error(result.error);
      return result.data;
    },
    staleTime: Infinity,
  });

  if (error) {
    throw error;
  }
  if (isLoading || !data) {
    return (
      <div className="flex min-h-48 items-center justify-center">
        <CircleNotch
          aria-label={t`Loading settings`}
          className="text-muted-foreground size-5 animate-spin"
        />
      </div>
    );
  }

  return (
    <SettingsPage title={<Trans>General</Trans>}>
      <SettingsSection title={<Trans>Opening</Trans>}>
        <HomeScreenSetting />
        <AppSettingsView
          appStoreBuild={isAppStoreBuild()}
          trayIconsHidden={trayIcons.data === false}
        />
      </SettingsSection>
      <SettingsSection title={<Trans>Language &amp; Region</Trans>}>
        <LanguageSettings storedSettings={data} />
        <TimezoneSelector />
        <WeekStartSelector />
      </SettingsSection>
      <SettingsSection title={<Trans>Updates</Trans>}>
        <AutomaticUpdatesSetting appStoreBuild={isAppStoreBuild()} />
        <ReleaseNotes />
      </SettingsSection>
      <SettingsSection title={<Trans>Data and network</Trans>}>
        <StorageSettingsRows />
        <NetworkProxySetting />
      </SettingsSection>
      <AboutSettingsView />
      <SettingsSection title={<Trans>Setup</Trans>}>
        <SetupList />
        <SetUpAgainSetting />
      </SettingsSection>
    </SettingsPage>
  );
}

function HomeScreenSetting() {
  const { t } = useLingui();
  const value = homeScreen(useConfigValue("home_screen"));
  const setValue = useSetSettingValue("home_screen");
  const labels = {
    tasks: t`Tasks`,
    notes: t`Notes`,
    last: t`Last screen open`,
  };
  return (
    <SettingRow
      id="home-screen"
      title={<Trans>Home screen</Trans>}
      description={<Trans>What Librelog shows when it opens.</Trans>}
    >
      {(labelProps) => (
        <Select value={value} onValueChange={setValue}>
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {HOME_SCREENS.map((screen) => (
              <SelectItem key={screen} value={screen}>
                {labels[screen]}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

function LanguageSettings({
  storedSettings,
}: {
  storedSettings: StoredSettingValues;
}) {
  const stored = resolveConfigValues(LANGUAGE_FORM_KEYS, storedSettings);
  const setSettingValues = useSetSettingValues();
  const { provider, model } = sttSelection("notes", stored);
  const detectsLanguage = detectsSpokenLanguage(provider, model);
  const form = useForm({
    defaultValues: {
      ai_language: stored.ai_language,
      summary_use_main_language: stored.summary_use_main_language,
      spoken_languages: getAdditionalSpokenLanguages(
        stored.ai_language,
        stored.spoken_languages,
      ),
      spoken_language_auto: stored.spoken_language_auto,
    },
    listeners: {
      onChange: ({ formApi }) => void formApi.handleSubmit(),
    },
    onSubmit: ({ value }) =>
      setSettingValues({
        ai_language: value.ai_language,
        summary_use_main_language: value.summary_use_main_language,
        spoken_languages: JSON.stringify(
          getAdditionalSpokenLanguages(
            value.ai_language,
            value.spoken_languages,
          ),
        ),
        spoken_language_auto: value.spoken_language_auto,
      }),
  });

  return (
    <div className="flex flex-col gap-4">
      <form.Field name="ai_language">
        {(field) => (
          <MainLanguageView
            value={field.state.value}
            onChange={(val) => {
              field.handleChange(val);
              form.setFieldValue(
                "spoken_languages",
                getAdditionalSpokenLanguages(
                  val,
                  form.state.values.spoken_languages,
                ),
              );
            }}
            supportedLanguages={CORE_TRANSCRIPTION_LANGUAGE_CODES}
          />
        )}
      </form.Field>
      <div className="border-muted ml-3 flex flex-col gap-4 border-l-2 pt-2 pl-4">
        <form.Field name="summary_use_main_language">
          {(field) => (
            <SettingSwitchRow
              id="summary-language"
              title={<Trans>Use main language for summaries</Trans>}
              description={
                <Trans>
                  When off, summaries follow the detected meeting language.
                </Trans>
              }
              checked={field.state.value}
              onChange={field.handleChange}
            />
          )}
        </form.Field>
        <form.Field name="spoken_languages">
          {(field) => (
            <SpokenLanguagesView
              mainLanguage={form.state.values.ai_language}
              value={field.state.value}
              onChange={(val) =>
                field.handleChange(
                  getAdditionalSpokenLanguages(
                    form.state.values.ai_language,
                    val,
                  ),
                )
              }
              supportedLanguages={CORE_TRANSCRIPTION_LANGUAGE_CODES}
            />
          )}
        </form.Field>
        <form.Field name="spoken_language_auto">
          {(field) =>
            (detectsLanguage || field.state.value) && (
              <SettingSwitchRow
                title={<Trans>Detect the spoken language</Trans>}
                description={
                  detectsLanguage ? (
                    <Trans>
                      Your speech model works out which language you speak, so
                      you can talk in any language it knows.
                    </Trans>
                  ) : (
                    <Trans>
                      Your speech model can't detect the language, so it uses
                      the languages above.
                    </Trans>
                  )
                }
                checked={field.state.value}
                onChange={field.handleChange}
              />
            )
          }
        </form.Field>
      </div>
    </div>
  );
}
