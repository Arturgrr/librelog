import type { ReactNode } from "react";

import { AutomationsNav } from "./automations";
import { CapturesNav } from "./captures";
import { ContactsNav } from "./contacts";
import { DictationsNav } from "./dictations";
import { type ListKind, listKindFor } from "./list-tabs";
import { NotesNav } from "./notes-list";
import { SettingsNav } from "./settings";
import { TemplatesNav } from "./templates";

import { useHomeScreen } from "~/shared/home-screen";
import { useTabs } from "~/store/zustand/tabs";

const LISTS: Record<ListKind, () => ReactNode> = {
  notes: NotesNav,
  settings: SettingsNav,
  contacts: ContactsNav,
  templates: TemplatesNav,
  automations: AutomationsNav,
  dictations: DictationsNav,
  captures: CapturesNav,
};

export function LeftSidebar() {
  const home = useHomeScreen();
  const kind = useTabs((state) => listKindFor(state.currentTab, home));
  if (!kind) return null;
  const List = LISTS[kind];
  return (
    <div className="h-full w-full min-w-0 overflow-hidden px-1.5">
      <List />
    </div>
  );
}
