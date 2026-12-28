import { memo } from "react";

import { ClassicMainBody } from "./body";
import { WindowsTitleBar } from "./windows-title-bar";

import { DevtoolsStatusBar } from "~/devtools-bar";
import { FolderDialogs } from "~/folders/dialogs";
import { usesWindowsStyleTitleBar } from "~/shared/hooks/useWindowControlsGutter";
import { MainShellBodyFrame, MainShellScaffold } from "~/shared/main";
import { ToastNotifications } from "~/sidebar/toast";
import { useTabs } from "~/store/zustand/tabs";

export function ClassicMainShellFrame() {
  const isOnboarding = useTabs(
    (state) => state.currentTab?.type === "onboarding",
  );

  return (
    <div className="bg-background flex h-full min-h-0 flex-col">
      {usesWindowsStyleTitleBar() ? <WindowsTitleBar /> : null}
      <div className="min-h-0 flex-1">
        <MainShellScaffold edgeToEdge={isOnboarding}>
          <ClassicMainBodyHost />
          <ToastNotifications />
          <FolderDialogs />
        </MainShellScaffold>
      </div>
      <DevtoolsStatusBar />
    </div>
  );
}

const ClassicMainBodyHost = memo(function ClassicMainBodyHost() {
  return (
    <MainShellBodyFrame>
      <ClassicMainBody />
    </MainShellBodyFrame>
  );
});
