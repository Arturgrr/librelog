import { useLingui } from "@lingui/react/macro";

import {
  Bell,
  BookOpen,
  Camera,
  ChatCircle,
  Flask,
  Gear,
  Highlighter,
  type Icon,
  Keyboard,
  Microphone,
  Note,
  Package,
  Plugs,
  ShieldCheck,
  Sparkle,
  Stethoscope,
  Sun,
  Waveform,
} from "@anlg/ui/components/icons";

import { annotateSupported } from "~/annotate/system";
import { captureAvailable } from "~/capture/system";
import { screenHistoryAvailable } from "~/screen-history/system";
import type { SettingsTab } from "~/store/zustand/tabs";

export type SettingsNavGroup = {
  label: string;
  items: { id: SettingsTab; label: string; icon: Icon }[];
};

export function useSettingsNavGroups(): SettingsNavGroup[] {
  const { t } = useLingui();

  return [
    {
      label: t`App`,
      items: [
        { id: "app", label: t`General`, icon: Gear },
        { id: "appearance", label: t`Appearance`, icon: Sun },
        { id: "notifications", label: t`Notifications`, icon: Bell },
        { id: "shortcuts", label: t`Shortcuts`, icon: Keyboard },
      ],
    },
    {
      label: t`Models`,
      items: [
        { id: "transcription", label: t`Transcription`, icon: Waveform },
        { id: "intelligence", label: t`Intelligence`, icon: Sparkle },
        { id: "other-models", label: t`Other models`, icon: Package },
      ],
    },
    {
      label: t`Features`,
      items: [
        { id: "notes", label: t`AI notes`, icon: Note },
        { id: "dictation", label: t`Dictation`, icon: Microphone },
        ...(annotateSupported()
          ? [{ id: "annotate" as const, label: t`Annotate`, icon: Highlighter }]
          : []),
        ...(captureAvailable() || screenHistoryAvailable()
          ? [{ id: "capture" as const, label: t`Captures`, icon: Camera }]
          : []),
        { id: "assistant", label: t`Assistant`, icon: ChatCircle },
        { id: "dictionary", label: t`Dictionary`, icon: BookOpen },
      ],
    },
    {
      label: t`Integrations`,
      items: [
        {
          id: "integrations",
          label: t`Agents and integrations`,
          icon: Plugs,
        },
      ],
    },
    {
      label: t`System`,
      items: [
        {
          id: "privacy",
          label: t`Privacy and permissions`,
          icon: ShieldCheck,
        },
        {
          id: "diagnostics",
          label: t`Diagnostics and recovery`,
          icon: Stethoscope,
        },
        { id: "labs", label: t`Labs`, icon: Flask },
      ],
    },
  ];
}
