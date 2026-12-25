import { useQuery } from "@tanstack/react-query";
import { platform } from "@tauri-apps/plugin-os";

import {
  type Permission,
  commands as permissionsCommands,
} from "@anlg/plugin-permissions";

import { annotateAvailable } from "~/annotate/system";
import { captureAvailable } from "~/capture/system";
import type { SettingId } from "~/settings/search-index";
import { useConfigValues } from "~/shared/config";
import type { SettingsPlace } from "~/store/zustand/tabs";
import { isConfiguredSttModel } from "~/stt/capabilities";

export type SetupItemId =
  | "permissions"
  | "transcription"
  | "intelligence"
  | "languages"
  | "dictation"
  | "capture"
  | "annotate"
  | "about-me"
  | "dictionary";

export type SetupItem = {
  id: SetupItemId;
  done: boolean;
  /** The settings page that finishes it, and the row there when it is one. */
  place: SettingsPlace;
  row?: SettingId;
};

/** What Librelog needs from macOS before a feature works. */
const PERMISSIONS: Permission[] = [
  "microphone",
  "systemAudio",
  "accessibility",
];

/** Null while macOS hasn't answered, and where there is nothing to allow. */
function usePermissionsAllowed(): boolean | null {
  const { data } = useQuery({
    queryKey: ["setup-permissions"],
    queryFn: async () => {
      const states = await Promise.all(
        PERMISSIONS.map((type) => permissionsCommands.checkPermission(type)),
      );
      return states.every(
        (state) => state.status === "ok" && state.data === "authorized",
      );
    },
    enabled: platform() === "macos",
    refetchOnWindowFocus: "always",
  });
  return data ?? null;
}

/** Every feature with something to set up, in the order the setup has them. */
export function useSetupItems(): SetupItem[] {
  const allowed = usePermissionsAllowed();
  const values = useConfigValues([
    "current_stt_provider",
    "current_stt_model",
    "current_llm_provider",
    "current_llm_model",
    "intelligence_disabled",
    "spoken_languages",
    "dictation_enabled",
    "capture_enabled",
    "annotate_enabled",
    "profile_role",
    "profile_about_me",
    "personalization_dictionary_terms",
  ] as const);

  const items: (SetupItem | false)[] = [
    allowed !== null && {
      id: "permissions",
      done: allowed,
      place: { tab: "privacy", section: "permissions" },
    },
    {
      id: "transcription",
      done: isConfiguredSttModel(
        values.current_stt_provider,
        values.current_stt_model,
      ),
      place: { tab: "transcription" },
    },
    !values.intelligence_disabled && {
      id: "intelligence",
      done: Boolean(values.current_llm_provider && values.current_llm_model),
      place: { tab: "intelligence" },
    },
    {
      id: "languages",
      done: values.spoken_languages.length > 0,
      place: { tab: "app" },
      row: "main-language",
    },
    {
      id: "dictation",
      done: values.dictation_enabled,
      place: { tab: "dictation", section: "general" },
      row: "enable-dictation",
    },
    captureAvailable() && {
      id: "capture",
      done: values.capture_enabled,
      place: { tab: "capture" },
      row: "enable-screenshots",
    },
    annotateAvailable() && {
      id: "annotate",
      done: values.annotate_enabled,
      place: { tab: "annotate" },
      row: "enable-annotate",
    },
    {
      id: "about-me",
      done: Boolean(
        values.profile_role.trim() || values.profile_about_me.trim(),
      ),
      place: { tab: "assistant" },
      row: "about-me",
    },
    {
      id: "dictionary",
      done: values.personalization_dictionary_terms.length > 0,
      place: { tab: "dictionary" },
    },
  ];
  return items.filter((item) => item !== false);
}
