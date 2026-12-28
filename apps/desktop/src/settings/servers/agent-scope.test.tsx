import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { expect, it, vi } from "vitest";

vi.mock("~/db", () => ({
  useLiveQuery: ({ sql }: { sql: string }) => ({
    data: sql.includes("FROM tags")
      ? [{ name: "project", folder_path: "Client" }]
      : ["Work", "Client"],
  }),
}));

import { type AgentAccess, AgentAccessEditor, NO_ACCESS } from "./agent-scope";

it("widens earlier access only when asked to", () => {
  let current: AgentAccess = {
    ...NO_ACCESS,
    folders: ["Work"],
    tags: ["project"],
  };
  function Editor() {
    const [value, setValue] = useState(current);
    current = value;
    return <AgentAccessEditor value={value} onChange={setValue} />;
  }
  render(<Editor />);

  fireEvent.click(screen.getByRole("switch", { name: "Annotations" }));
  expect(current).toMatchObject({
    folders: ["Work"],
    wholeFolders: [],
    tags: ["project"],
  });

  fireEvent.click(
    screen.getByRole("button", {
      name: "Include every note in these folders",
    }),
  );
  expect(current).toMatchObject({
    folders: ["Work", "Client"],
    wholeFolders: ["Work", "Client"],
    tags: [],
  });
  expect(screen.queryByText(/Chosen before tags/)).toBeNull();
});
