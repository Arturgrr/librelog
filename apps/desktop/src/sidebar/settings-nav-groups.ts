import { useLingui } from "@lingui/react/macro";

import {
  Bell,
  BookOpen,
  Camera,
  ChatCircle,
  ChartLineUp,
  ClockCounterClockwise,
  Cloud,
  Code,
  Cpu,
  FileText,
  FolderSimple,
  HardDrive,
  Gear,
  Highlighter,
  Lightning,
  Link,
  ListBullets,
  ListChecks,
  LockKey,
  type Icon,
  Lock,
  MagnifyingGlass,
  Megaphone,
  Microphone,
  Plugs,
  ShieldCheck,
  Sparkle,
  Stethoscope,
  Sun,
  Trash,
  Users,
  UsersThree,
  VideoCamera,
  Waveform,
  Wrench,
} from "@anlg/ui/components/icons";

import { annotateAvailable } from "~/annotate/system";
import { captureAvailable } from "~/capture/system";
import { screenHistoryAvailable } from "~/screen-history/system";
import { privacyMessages } from "~/settings/general/app-settings";
import { type SettingsTab, type TabInput } from "~/store/zustand/tabs";

type SettingsNavItem =
  | {
      id: SettingsTab;
      label: string;
      icon: Icon;
    }
  | {
      id: "automations" | "contacts" | "folders" | "tasks" | "templates";
      label: string;
      icon: Icon;
      destination: TabInput;
    };

export type SettingsNavGroup = { label: string; items: SettingsNavItem[] };

export function useSettingsNavGroups(): SettingsNavGroup[] {
  const { i18n, t } = useLingui();

  return [
    {
      label: t`App`,
      items: [
        { id: "app", label: t`General`, icon: Gear },
        { id: "insights", label: t`Insights`, icon: ChartLineUp },
        { id: "appearance", label: t`Appearance`, icon: Sun },
        { id: "notifications", label: t`Notifications`, icon: Bell },
        { id: "release-notes", label: t`What's new`, icon: Megaphone },
      ],
    },
    {
      label: t`AI`,
      items: [
        { id: "transcription", label: t`Transcription`, icon: Waveform },
        { id: "dictation", label: t`Dictation`, icon: Microphone },
        {
          id: "dictation-history",
          label: t`Dictation history`,
          icon: ClockCounterClockwise,
        },
        ...(annotateAvailable()
          ? [{ id: "annotate" as const, label: t`Annotate`, icon: Highlighter }]
          : []),
        ...(captureAvailable()
          ? [{ id: "capture" as const, label: t`Screenshots`, icon: Camera }]
          : []),
        ...(screenHistoryAvailable()
          ? [
              {
                id: "screen-memory" as const,
                label: t`Screen memory`,
                icon: MagnifyingGlass,
              },
            ]
          : []),
        { id: "intelligence", label: t`Intelligence`, icon: Sparkle },
        { id: "assistant", label: t`Assistant`, icon: ChatCircle },
        { id: "dictionary", label: t`Dictionary`, icon: BookOpen },
      ],
    },
    {
      label: t`Servers`,
      items: [
        { id: "servers", label: t`Servers`, icon: HardDrive },
        { id: "cloud", label: "Librelog Cloud", icon: Cloud },
        { id: "spaces", label: t`Spaces`, icon: UsersThree },
        { id: "links", label: t`Links and files`, icon: Link },
        { id: "agents", label: t`Agents (MCP)`, icon: Cpu },
        { id: "encryption", label: t`Encryption`, icon: LockKey },
        { id: "integrations", label: t`Integrations`, icon: Plugs },
      ],
    },
    {
      label: t`Workspace`,
      items: [
        { id: "meetings", label: t`Meetings`, icon: VideoCamera },
        {
          id: "folders",
          label: t`Folders`,
          icon: FolderSimple,
          destination: { type: "folders" },
        },
        {
          id: "tasks",
          label: t`Tasks`,
          icon: ListChecks,
          destination: { type: "tasks" },
        },
        {
          id: "contacts",
          label: t`Contacts`,
          icon: Users,
          destination: { type: "contacts" },
        },
        {
          id: "templates",
          label: t`Templates`,
          icon: FileText,
          destination: { type: "templates" },
        },
        {
          id: "automations",
          label: t`Automations`,
          icon: Lightning,
          destination: { type: "automations" },
        },
        { id: "note-types", label: t`Note types`, icon: ListBullets },
        { id: "recovery", label: t`Recovery`, icon: Wrench },
        { id: "trash", label: t`Trash`, icon: Trash },
      ],
    },
    {
      label: t`Advanced`,
      items: [
        {
          id: "privacy",
          label: i18n._(privacyMessages.title),
          icon: ShieldCheck,
        },
        { id: "permissions", label: t`Permissions`, icon: Lock },
        { id: "diagnostics", label: t`Diagnostics`, icon: Stethoscope },
        { id: "developers", label: t`Developers`, icon: Code },
      ],
    },
  ];
}
