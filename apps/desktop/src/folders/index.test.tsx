import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  folders: [] as string[],
  materials: [] as { id: string; filename: string; relativePath: string }[],
  deleteNamedFolder: vi.fn(),
  renameNamedFolder: vi.fn(),
  updateFolderIcon: vi.fn(),
  setFolderDefaults: vi.fn(),
  upload: vi.fn(),
  removeMaterial: vi.fn(),
}));

vi.mock("~/session/queries", () => ({
  useFolderIcons: () => ({}),
  useFolderPaths: () => mocks.folders,
}));
vi.mock("~/session/folder-catalog", () => ({
  deleteNamedFolder: mocks.deleteNamedFolder,
  renameNamedFolder: mocks.renameNamedFolder,
  updateFolderIcon: mocks.updateFolderIcon,
}));
vi.mock("~/session/folder-attachments", () => ({
  deleteLocalFolderMaterial: mocks.removeMaterial,
  diskAttachmentId: (path: string) => path.split("/").pop(),
  useFolderMaterials: () => mocks.materials,
}));
vi.mock("~/session/folder-instructions", () => ({
  FolderInstructionsField: ({ folderPath }: { folderPath: string }) => (
    <textarea aria-label={`Context of ${folderPath}`} />
  ),
}));
vi.mock("./defaults", () => ({
  setFolderDefaults: mocks.setFolderDefaults,
  useFolderDefaults: () => ({ tags: ["client/aurora"], templateId: "" }),
}));
vi.mock("~/templates/queries", () => ({ useUserTemplates: () => [] }));
vi.mock("~/tags/tag-picker", () => ({
  TagRow: ({
    tags,
    onAdd,
  }: {
    tags: string[];
    onAdd: (tag: string) => void;
  }) => (
    <button type="button" onClick={() => onAdd("weekly")}>
      {tags.join(" ")}
    </button>
  ),
}));
vi.mock("~/main/folder-tree", () => ({
  useFolderNoteCounts: () => new Map([["Work/Design", 3]]),
}));
vi.mock("~/session/components/note-rows", () => ({
  NoteRows: ({ notes }: { notes: { id: string }[] }) => (
    <p>{notes.map(({ id }) => id).join(" ")}</p>
  ),
}));
vi.mock("~/sidebar/timeline/queries", () => ({
  useTimelineSessionsTable: () => ({
    inside: { title: "Kickoff", created_at: "", folder_id: "Work" },
    outside: { title: "Other", created_at: "", folder_id: "Personal" },
  }),
}));
vi.mock("~/tasks/queries", () => ({
  useActionItems: () => [
    { id: "send the plan", sessionId: "inside", done: false },
    { id: "already sent", sessionId: "inside", done: true },
    { id: "of another folder", sessionId: "outside", done: false },
  ],
}));
vi.mock("~/tasks/task-row", () => ({
  TaskRow: ({ item }: { item: { id: string } }) => <li>{item.id}</li>,
}));
vi.mock("~/shared/hooks/useFileUpload", () => ({
  useFolderMaterialUpload: () => mocks.upload,
}));
vi.mock("~/shared/main", () => ({
  StandardContentWrapper: ({ children }: { children: React.ReactNode }) =>
    children,
}));
vi.mock("~/shared/owner-user", () => ({ useLocalUserId: () => "me" }));
vi.mock("~/shared/useNewNote", () => ({ useNewNote: () => vi.fn() }));
vi.mock("@tauri-apps/plugin-os", () => ({ platform: () => "macos" }));

import { TabContentFolders } from "./index";
import { useFolderSelection } from "./selection";

import { openFolder } from "~/main/nav";
import { useTabs } from "~/store/zustand/tabs";

function open(path: string) {
  openFolder(path);
  render(
    <QueryClientProvider client={new QueryClient()}>
      <TabContentFolders />
    </QueryClientProvider>,
  );
}

const showPart = (name: string) =>
  fireEvent.click(screen.getByRole("button", { name }));

async function chooseAction(name: string) {
  fireEvent.pointerDown(
    screen.getByRole("button", { name: "Folder actions" }),
    { button: 0, ctrlKey: false },
  );
  fireEvent.click(await screen.findByRole("menuitem", { name }));
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.folders = ["Work", "Work/Design", "Personal"];
  mocks.materials = [];
  useTabs.setState({ tabs: [], currentTab: null });
  useFolderSelection.setState({
    selectedPath: null,
    deletedPrefixes: [],
    iconOverrides: {},
  });
});
afterEach(cleanup);

it("shows the folder's notes, open tasks, files and context, and opens its folders", () => {
  mocks.materials = [
    {
      id: "mat-1",
      filename: "syllabus.pdf",
      relativePath: "materials/syllabus.pdf",
    },
  ];
  open("Work");
  expect(screen.getByText("inside")).toBeTruthy();

  showPart("Tasks");
  expect(
    screen.getAllByRole("listitem").map((item) => item.textContent),
  ).toEqual(["send the plan"]);

  showPart("Materials");
  expect(screen.getByText("syllabus.pdf")).toBeTruthy();
  showPart("Context");
  expect(screen.getByLabelText("Context of Work")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: /Design/ }));
  expect(screen.getByRole("heading", { name: "Design" })).toBeTruthy();
});

it("adds and removes files", async () => {
  mocks.materials = [
    { id: "mat-1", filename: "plan.pdf", relativePath: "materials/plan.pdf" },
  ];
  open("Work");
  showPart("Materials");
  fireEvent.click(screen.getByRole("button", { name: "Remove plan.pdf" }));
  await waitFor(() =>
    expect(mocks.removeMaterial).toHaveBeenCalledWith({
      folderPath: "Work",
      attachmentId: "plan.pdf",
    }),
  );
  const file = new File(["week 1"], "notes.txt", { type: "text/plain" });
  fireEvent.change(document.querySelector('input[type="file"]')!, {
    target: { files: [file] },
  });
  await waitFor(() => expect(mocks.upload.mock.calls[0]?.[0]).toBe(file));
});

it("keeps a nested folder under its parent when renaming it, with its tags", async () => {
  mocks.renameNamedFolder.mockResolvedValue("Work/Research");
  open("Work/Design");
  await chooseAction("Edit folder");
  const name = screen.getByRole("textbox", { name: "Folder name" });

  fireEvent.change(name, { target: { value: "a/b" } });
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "Save" })).toHaveProperty(
      "disabled",
      true,
    ),
  );

  fireEvent.change(name, { target: { value: "Research" } });
  fireEvent.click(screen.getByRole("button", { name: "client/aurora" }));
  fireEvent.click(screen.getByRole("button", { name: "Save" }));

  await waitFor(() =>
    expect(mocks.renameNamedFolder).toHaveBeenCalledWith(
      "Work/Design",
      "Work/Research",
    ),
  );
  expect(mocks.setFolderDefaults).toHaveBeenCalledWith({
    path: "Work/Design",
    tags: ["client/aurora", "weekly"],
    templateId: "",
  });
  expect(mocks.updateFolderIcon).not.toHaveBeenCalled();
  // The page follows the folder to its new name.
  expect(await screen.findByRole("heading", { name: "Research" })).toBeTruthy();
});

it("asks before deleting a folder, then leaves it", async () => {
  mocks.deleteNamedFolder.mockResolvedValue(undefined);
  open("Work");
  await chooseAction("Delete folder");
  expect(screen.getByText(/Notes stay in All notes/)).toBeTruthy();
  expect(mocks.deleteNamedFolder).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Delete folder" }));
  await waitFor(() =>
    expect(mocks.deleteNamedFolder).toHaveBeenCalledWith("Work"),
  );
  await waitFor(() =>
    expect(useTabs.getState().currentTab?.type).toBe("notes"),
  );
});
