import { Outlet, useNavigate } from "@tanstack/react-router";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

import { events as deeplink2Events } from "@anlg/plugin-deeplink2";
import { events as windowsEvents } from "@anlg/plugin-windows";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { EditNoteDialog } from "./edit-note-dialog";
import { NewNoteDialog } from "./new-note-dialog";
import {
  openNewNote,
  openNewNoteAndListen,
  takeTrayMeetingStart,
} from "./useNewNote";

import { takeSettingsLink } from "~/settings/links";
import { openFoldersFromNavigation } from "~/shared/folders-navigation";
import { leaveAllOverlayTabs } from "~/shared/leave-overlay-tab";
import { useZoomShortcuts } from "~/shared/zoom";
import { useSidebarNotes } from "~/sidebar/note-filter";
import { UndoDeleteToast } from "~/sidebar/toast/undo-delete-toast";
import {
  isTabInputSupported,
  RETURN_ORIGIN_TAB_TYPES,
  useTabs,
} from "~/store/zustand/tabs";

// Every window mounts this layout, and the tray's OpenTab is broadcast to all
// of them; only the main window asks for a new note.
const isMainWindow = () => getCurrentWebviewWindow().label === "main";

export default function MainAppLayout() {
  useNavigationEvents();
  useZoomShortcuts();

  return (
    <>
      <Outlet />
      <UndoDeleteToast />
      {isMainWindow() ? (
        <>
          <NewNoteDialog />
          <EditNoteDialog />
        </>
      ) : null}
    </>
  );
}

const useNavigationEvents = () => {
  const navigate = useNavigate();
  const openNew = useTabs((state) => state.openNew);

  useMountEffect(() => {
    const navigateFromNative = (path: string) => {
      const match = path.match(/^\/app\/([^/]+)\/(.+)$/);
      if (!match) return;
      const [, type, id] = match;
      if (type === "session") {
        openNew({ type: "sessions", id });
      } else if (type === "human") {
        openNew({
          type: "contacts",
          state: { selected: { type: "person", id } },
        });
      } else if (type === "organization") {
        openNew({
          type: "contacts",
          state: { selected: { type: "organization", id } },
        });
      } else if (type === "folder") {
        useSidebarNotes.getState().setView("mine", id);
        const tab = useTabs.getState().currentTab;
        if (tab && RETURN_ORIGIN_TAB_TYPES.includes(tab.type)) {
          leaveAllOverlayTabs();
        }
      }
    };
    (window as any).__ANARLOG_NAVIGATE__ = navigateFromNative;

    let unlistenNavigate: (() => void) | undefined;
    let unlistenOpenTab: (() => void) | undefined;
    let cancelled = false;

    const webview = getCurrentWebviewWindow();

    void windowsEvents
      .navigate(webview)
      .listen(({ payload }) => {
        if (payload.path === "/app/new") {
          if (payload.search?.record === "true") {
            openNewNoteAndListen({ behavior: "new" });
          } else {
            openNewNote({ behavior: "new" });
          }
        } else if (payload.path === "/app/settings") {
          const tab = (payload.search?.tab as string) ?? "app";
          openNew({ type: "settings", state: { tab } });
        } else if (!openFoldersFromNavigation(payload, openNew)) {
          void navigate({
            to: payload.path,
            search: payload.search ?? undefined,
          });
        }
      })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlistenNavigate = fn;
        }
      });

    void windowsEvents
      .openTab(webview)
      .listen(({ payload }) => {
        if (payload.tab.type === "sessions" && payload.tab.id === "new") {
          if (!isMainWindow()) {
            return;
          } else if (payload.tab.state?.autoStart) {
            void takeTrayMeetingStart({ fromClick: true });
          } else {
            openNewNote({ behavior: "new" });
          }
        } else if (!isTabInputSupported(payload.tab)) {
          return;
        } else {
          openNew(payload.tab);
        }
      })
      .then((fn) => {
        if (cancelled) {
          fn();
        } else {
          unlistenOpenTab = fn;
          // A menu bar start sent while this window was loading, rebuilding
          // or behind the app lock had no listener to reach.
          if (isMainWindow()) void takeTrayMeetingStart({ fromClick: false });
        }
      });

    let unlistenDeepLink: (() => void) | undefined;
    if (isMainWindow()) {
      void deeplink2Events.deepLinkEvent
        .listen(({ payload }) => {
          if (payload.to === "/settings") void takeSettingsLink();
        })
        .then((fn) => {
          if (cancelled) {
            fn();
          } else {
            unlistenDeepLink = fn;
            void takeSettingsLink();
          }
        });
    }

    return () => {
      cancelled = true;
      unlistenDeepLink?.();
      if ((window as any).__ANARLOG_NAVIGATE__ === navigateFromNative) {
        delete (window as any).__ANARLOG_NAVIGATE__;
      }
      unlistenNavigate?.();
      unlistenOpenTab?.();
    };
  });
};
