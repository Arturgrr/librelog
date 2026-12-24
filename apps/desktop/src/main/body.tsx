import { ListPanel } from "./list-panel";
import { useMainAreaTopWindowDrag } from "./main-area-window-drag";
import { PrimarySidebar } from "./primary-sidebar";
import { ClassicMainTabContent } from "./tab-content";
import { useClassicMainShortcuts } from "./useShortcuts";

import { useHomeScreen } from "~/shared/home-screen";
import {
  boundedMinWidthPx,
  getMainContentMinWidth,
} from "~/shared/main/layout-widths";
import { listKindFor } from "~/sidebar/list-tabs";
import { type Tab, uniqueIdfromTab, useTabs } from "~/store/zustand/tabs";

export function ClassicMainBody() {
  const currentTab = useTabs((state) => state.currentTab);
  const home = useHomeScreen();
  useClassicMainShortcuts();
  const isOnboarding = currentTab?.type === "onboarding";
  const hasList = listKindFor(currentTab, home) !== null;
  const contentMinWidth = getMainContentMinWidth(currentTab);
  const topDrag = useMainAreaTopWindowDrag(!isOnboarding);

  return (
    <div className="relative flex h-full min-w-0 flex-1">
      {isOnboarding ? null : <PrimarySidebar />}
      <div className="@container flex h-full min-w-0 flex-1 overflow-hidden">
        {hasList ? (
          <ListPanel detailOpen={currentTab?.type === "sessions"} />
        ) : null}
        <div
          data-main-content-panel
          className="relative h-full min-h-0 min-w-0 flex-1 overflow-auto"
          onClickCapture={topDrag.onClickCapture}
          onDoubleClickCapture={topDrag.onDoubleClickCapture}
          onPointerCancel={topDrag.onPointerEnd}
          onPointerDown={topDrag.onPointerDown}
          onPointerMove={topDrag.onPointerMove}
          onPointerUp={topDrag.onPointerEnd}
        >
          <div
            className="h-full"
            style={{
              minWidth:
                contentMinWidth == null || currentTab?.type === "sessions"
                  ? undefined
                  : boundedMinWidthPx(contentMinWidth),
            }}
          >
            {currentTab ? (
              <ClassicMainTabContent
                key={uniqueIdfromTab(currentTab)}
                tab={currentTab as Tab}
              />
            ) : null}
          </div>
        </div>
      </div>
    </div>
  );
}
