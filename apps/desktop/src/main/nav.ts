import { useLingui } from "@lingui/react/macro";

import {
  Camera,
  ChartLineUp,
  Clock,
  Code,
  FileText,
  type Icon,
  Lightning,
  ListChecks,
  Microphone,
  Note,
  Users,
} from "@anlg/ui/components/icons";

import { useListPanel } from "./list-panel-store";

import { annotateAvailable } from "~/annotate/system";
import { captureAvailable } from "~/capture/system";
import { useFolderSelection } from "~/folders/selection";
import { screenHistoryAvailable } from "~/screen-history/system";
import { useSidebarNotes } from "~/sidebar/note-filter";
import { type TabInput, useTabs } from "~/store/zustand/tabs";

export type NavDestination = {
  id: string;
  label: string;
  icon: Icon;
  tab: TabInput;
};

/** The app's own screens, in the order the sidebar and the palette list them. */
export function useNavDestinations(): {
  main: NavDestination[];
  library: NavDestination[];
} {
  const { t } = useLingui();
  return {
    main: [
      {
        id: "tasks",
        label: t`Tasks`,
        icon: ListChecks,
        tab: { type: "tasks" },
      },
      { id: "notes", label: t`Notes`, icon: Note, tab: { type: "notes" } },
      {
        id: "dictations",
        label: t`Dictations`,
        icon: Microphone,
        tab: { type: "dictations" },
      },
      ...(captureAvailable() || annotateAvailable()
        ? [
            {
              id: "captures",
              label: t`Captures`,
              icon: Camera,
              tab: { type: "captures" as const },
            },
          ]
        : []),
    ],
    library: [
      {
        id: "contacts",
        label: t`Contacts`,
        icon: Users,
        tab: { type: "contacts" },
      },
      {
        id: "templates",
        label: t`Note templates`,
        icon: FileText,
        tab: { type: "templates" },
      },
      {
        id: "automations",
        label: t`Automations`,
        icon: Lightning,
        tab: { type: "automations" },
      },
      ...(screenHistoryAvailable()
        ? [
            {
              id: "screen_memory",
              label: t`Screen memory`,
              icon: Clock,
              tab: { type: "screen_memory" as const },
            },
          ]
        : []),
      {
        id: "coding_agent",
        label: t`Coding agent`,
        icon: Code,
        tab: { type: "coding_agent" },
      },
      {
        id: "insights",
        label: t`Insights`,
        icon: ChartLineUp,
        tab: { type: "insights" },
      },
    ],
  };
}

/**
 * Opens one of the app's screens. A folder only scopes the notes list while
 * the person is inside it, so going anywhere else drops the filter.
 */
export function openDestination(tab: TabInput) {
  const { folderFilter, setView } = useSidebarNotes.getState();
  if (folderFilter !== null) setView("mine", null);
  useListPanel.setState({ closed: false });
  useTabs.getState().openNew(tab);
}

export function openFolder(path: string) {
  useFolderSelection.getState().setSelectedPath(path);
  useSidebarNotes.getState().setView("mine", path);
  useListPanel.setState({ closed: false });
  useTabs.getState().openNew({ type: "folders" });
}
