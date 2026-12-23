import { useHomeScreen } from "~/shared/home-screen";
import { MainTabContent } from "~/shared/main/tab-content";
import { type Tab } from "~/store/zustand/tabs";

export function ClassicMainTabContent({ tab }: { tab: Tab }) {
  const home = useHomeScreen();
  return (
    <MainTabContent tab={tab.type === "empty" ? { ...tab, type: home } : tab} />
  );
}
