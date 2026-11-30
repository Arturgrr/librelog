import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";

vi.mock("@lingui/react/macro", () => ({
  Trans: ({ children }: { children?: ReactNode }) => <>{children}</>,
  Plural: ({ value }: { value: number }) => <>{value}</>,
  useLingui: () => ({
    t: (input: TemplateStringsArray, ...values: unknown[]) =>
      input.reduce(
        (message, part, index) =>
          `${message}${part}${index < values.length ? String(values[index]) : ""}`,
        "",
      ),
  }),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn() }));
vi.mock("@anlg/plugin-fs2", () => ({ commands: { writeTextFile: vi.fn() } }));

import { mergeDictionary, parseDictionaryCsv } from "./csv";
import { CsvFileActions } from "./files";

afterEach(cleanup);

// jsdom's File can't read its bytes back.
function csvFile(text: string) {
  const bytes = new TextEncoder().encode(text);
  return Object.assign(new File([bytes], "a.csv"), {
    arrayBuffer: async () => bytes.buffer,
  });
}

it("previews what a picked file adds and saves it only once confirmed", async () => {
  const save = vi.fn();
  const entries = [{ term: "Rune", soundsLike: [] }];
  render(
    <QueryClientProvider client={new QueryClient()}>
      <CsvFileActions
        noun="term"
        fileName="librelog-dictionary.csv"
        count={entries.length}
        render={() => ""}
        preview={(text) => {
          const merged = mergeDictionary(entries, parseDictionaryCsv(text));
          return {
            summary: merged.summary,
            apply: () => save(merged.entries),
          };
        }}
      />
    </QueryClientProvider>,
  );

  fireEvent.change(screen.getByTestId("term-csv-input"), {
    target: {
      files: [csvFile("Term (required)\nOttobit,otto bit\nRune,roon\n")],
    },
  });
  const preview = await screen.findByRole("group", { name: "Import preview" });
  expect(preview.textContent).toContain("Ottobit");
  expect(save).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: "Import" }));
  await waitFor(() =>
    expect(save).toHaveBeenCalledWith([
      { term: "Rune", soundsLike: ["roon"] },
      { term: "Ottobit", soundsLike: ["otto bit"] },
    ]),
  );
});
