import { useSidebarNotes } from "~/sidebar/note-filter";
import { useTabs } from "~/store/zustand/tabs";

export function openTag(tag: string) {
  useSidebarNotes.getState().setView("mine", null);
  useSidebarNotes.getState().setList("tags");
  useTabs.getState().openNew({ type: "tag", id: tag });
}
