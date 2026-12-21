import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, test, vi } from "vitest";

import { TooltipProvider } from "@anlg/ui/components/ui/tooltip";

vi.mock("~/session/citations/citation-chip", async (importOriginal) => ({
  ...(await importOriginal<
    typeof import("~/session/citations/citation-chip")
  >()),
  MeetingCitationPreview: () => null,
}));

import { NormalMessage } from "./normal";

import type { AnlgUIMessage } from "~/chat/types";

afterEach(cleanup);

test("renders citation markers as source chips and keeps malformed ones as text", async () => {
  const message = {
    id: "m1",
    role: "assistant",
    parts: [
      {
        type: "text",
        state: "done",
        text: "Ship **Friday** [m:abc@12:34]. Odd [m:abc@12:99] and [docs](https://example.com).",
      },
    ],
  } as AnlgUIMessage;

  render(
    <TooltipProvider>
      <NormalMessage message={message} />
    </TooltipProvider>,
  );

  expect(
    await screen.findByRole("button", { name: "Open source 1" }),
  ).toBeTruthy();
  expect(screen.getByText("Friday")).toBeTruthy();
  expect(screen.getByText(/Odd \[m:abc@12:99\] and/)).toBeTruthy();
  expect(screen.getByRole("link", { name: "docs" })).toBeTruthy();
});

describe("answerFileName", () => {
  test("names the file after the answer's first line", async () => {
    const { answerFileName } = await import("./normal");
    expect(answerFileName("## Próximos passos da reunião\n\n- a")).toBe(
      "proximos-passos-da-reuniao.md",
    );
    expect(answerFileName("   \n")).toBe("answer.md");
  });
});
