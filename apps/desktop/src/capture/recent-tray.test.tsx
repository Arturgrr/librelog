import { i18n } from "@lingui/core";
import { I18nProvider } from "@lingui/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, render, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  setMenu: vi.fn(),
  locked: true,
  lockApp: true,
  stop: vi.fn(),
  listen: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => "linux" }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
vi.mock("@anlg/plugin-capture", () => ({
  commands: {
    listCaptures: async () => ({
      status: "ok",
      data: [{ id: "cap-1-0000", kind: "gif", createdMs: 1, path: "/a.gif" }],
    }),
  },
  events: { captureEvent: { listen: async () => () => {} } },
}));
vi.mock("@anlg/plugin-tray", () => ({
  commands: { setTrayRecentCaptures: mocks.setMenu },
  events: { openRecentCaptureEvent: { listen: mocks.listen } },
}));
vi.mock("@anlg/plugin-opener2", () => ({ commands: {} }));
vi.mock("@anlg/plugin-windows", () => ({ commands: {} }));
vi.mock("~/shared/config", () => ({ useConfigValue: () => mocks.lockApp }));
vi.mock("~/shared/hooks/useDateTimeText", () => ({
  useDateTimeText: () => () => "today",
}));
vi.mock("~/lock/store", async () => {
  const { create } = await import("zustand");
  return {
    useAppLock: create(() => ({ available: true, appUnlocked: false })),
    isAppContentLocked: () => mocks.locked,
  };
});

import { RecentCapturesTray } from "./recent-tray";

import { useAppLock } from "~/lock/store";

it("lists nothing and opens nothing while the app is locked", async () => {
  mocks.setMenu.mockResolvedValue({ status: "ok", data: null });
  mocks.listen.mockResolvedValue(mocks.stop);
  i18n.loadAndActivate({ locale: "en", messages: {} });
  const ids = () =>
    mocks.setMenu.mock.lastCall?.[0]?.items.map(
      (item: { id: string }) => item.id,
    );
  render(
    <I18nProvider i18n={i18n}>
      <QueryClientProvider client={new QueryClient()}>
        <RecentCapturesTray />
      </QueryClientProvider>
    </I18nProvider>,
  );
  await waitFor(() => expect(ids()).toEqual([]));
  expect(mocks.listen).not.toHaveBeenCalled();

  mocks.locked = false;
  act(() => useAppLock.setState({ appUnlocked: true }));
  await waitFor(() => expect(ids()).toEqual(["cap-1-0000"]));
  expect(mocks.listen).toHaveBeenCalledTimes(1);

  mocks.locked = true;
  act(() => useAppLock.setState({ appUnlocked: false }));
  await waitFor(() => expect(ids()).toEqual([]));
  expect(mocks.stop).toHaveBeenCalled();
});
