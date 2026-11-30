import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.mock("@lingui/react/macro", () => ({
  Trans: ({ children }: { children?: ReactNode }) => <>{children}</>,
  useLingui: () => ({
    t: (
      input: TemplateStringsArray | { message?: string } | string,
      ...values: unknown[]
    ) => {
      if (typeof input === "string") return input;
      if (Array.isArray(input)) {
        return (input as readonly string[]).reduce(
          (message: string, part: string, index: number) =>
            `${message}${part}${index < values.length ? String(values[index]) : ""}`,
          "",
        );
      }
      return (input as { message?: string }).message ?? "";
    },
  }),
}));

vi.mock("~/settings/queries", () => ({
  useSetSettingValue: () => vi.fn(),
  useSetSettingValues: () => vi.fn(),
}));

vi.mock("~/shared/config", () => ({
  useConfigValue: () => [],
  useDictionaryEntries: () => [],
}));

import { requestDictionaryDraft } from "./draft";
import { DictionarySettings } from "./index";

const entries = (...terms: string[]) =>
  terms.map((term) => ({ term, soundsLike: [] as string[] }));

describe("DictionarySettings", () => {
  afterEach(cleanup);

  const termInput = () => screen.getByRole("textbox", { name: "Spell as" });
  const misheardInput = () =>
    screen.getByRole("textbox", { name: "Misheard as (optional)" });
  const addButton = () =>
    screen.getByRole("button", { name: "Add" }) as HTMLButtonElement;

  it("adds entered terms and keeps them normalized", async () => {
    const onSave = vi.fn();
    render(
      <DictionarySettings entries={entries("Librelog")} onSave={onSave} />,
    );

    fireEvent.change(termInput(), {
      target: { value: " FastConformer, Parakeet TDT " },
    });
    await waitFor(() => expect(addButton().disabled).toBe(false));
    fireEvent.click(addButton());

    await waitFor(() =>
      expect(onSave).toHaveBeenCalledWith(
        entries("Librelog", "FastConformer", "Parakeet TDT"),
      ),
    );
  });

  it("adds a term with the spellings it is misheard as, and more to a saved term", async () => {
    const onSave = vi.fn();
    const { rerender } = render(
      <DictionarySettings entries={[]} onSave={onSave} />,
    );

    fireEvent.change(termInput(), { target: { value: "Arturgrr" } });
    fireEvent.change(misheardInput(), {
      target: { value: "arthur gr,  artur , Arturgrr" },
    });
    await waitFor(() => expect(addButton().disabled).toBe(false));
    fireEvent.click(addButton());
    await waitFor(() =>
      expect(onSave).toHaveBeenLastCalledWith([
        { term: "Arturgrr", soundsLike: ["arthur gr", "artur"] },
      ]),
    );

    rerender(
      <DictionarySettings
        entries={[{ term: "Arturgrr", soundsLike: ["arthur gr"] }]}
        onSave={onSave}
      />,
    );
    fireEvent.change(termInput(), { target: { value: "arturgrr" } });
    fireEvent.change(misheardInput(), { target: { value: "art grr" } });
    await waitFor(() => expect(addButton().disabled).toBe(false));
    fireEvent.click(addButton());
    await waitFor(() =>
      expect(onSave).toHaveBeenLastCalledWith([
        { term: "Arturgrr", soundsLike: ["arthur gr", "art grr"] },
      ]),
    );
  });

  it("does not add a term or spelling longer than 64 characters", async () => {
    const onSave = vi.fn();
    render(<DictionarySettings entries={[]} onSave={onSave} />);

    fireEvent.change(termInput(), { target: { value: "Arturgrr" } });
    fireEvent.change(misheardInput(), { target: { value: "a".repeat(65) } });

    await waitFor(() => expect(screen.getByRole("alert")).toBeTruthy());
    expect(addButton().disabled).toBe(true);
  });

  it("removes saved terms", () => {
    const onSave = vi.fn();
    render(
      <DictionarySettings
        entries={entries("Librelog", "Parakeet TDT")}
        onSave={onSave}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Remove Librelog" }));

    expect(onSave).toHaveBeenCalledWith(entries("Parakeet TDT"));
  });

  it("edits a saved term and its spellings inline", () => {
    const onSave = vi.fn();
    render(
      <DictionarySettings
        entries={entries("Librelog", "Parakeet TDT")}
        onSave={onSave}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Edit: Librelog" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Edit: Librelog" }), {
      target: { value: " Librelog AI " },
    });
    fireEvent.change(
      screen.getByRole("textbox", { name: "Misheard as: Librelog" }),
      { target: { value: "libre log" } },
    );
    fireEvent.click(screen.getByRole("button", { name: "Save" }));

    expect(onSave).toHaveBeenCalledWith([
      { term: "Librelog AI", soundsLike: ["libre log"] },
      { term: "Parakeet TDT", soundsLike: [] },
    ]);
  });

  it("does not save an edit that duplicates another term", () => {
    const onSave = vi.fn();
    render(
      <DictionarySettings
        entries={entries("Librelog", "Parakeet TDT")}
        onSave={onSave}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Edit: Librelog" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Edit: Librelog" }), {
      target: { value: "parakeet tdt" },
    });

    expect(
      (screen.getByRole("button", { name: "Save" }) as HTMLButtonElement)
        .disabled,
    ).toBe(true);
    expect(onSave).not.toHaveBeenCalled();
  });

  it("cancels inline edits with Escape", () => {
    const onSave = vi.fn();
    render(
      <DictionarySettings entries={entries("Librelog")} onSave={onSave} />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Edit: Librelog" }));
    const input = screen.getByRole("textbox", { name: "Edit: Librelog" });
    fireEvent.change(input, { target: { value: "Librelog AI" } });
    fireEvent.keyDown(input, { key: "Escape" });

    expect(screen.getByText("Librelog")).toBeTruthy();
    expect(onSave).not.toHaveBeenCalled();
  });

  it("does not enable adding duplicate terms", async () => {
    const onSave = vi.fn();
    render(
      <DictionarySettings entries={entries("Librelog")} onSave={onSave} />,
    );

    fireEvent.change(termInput(), { target: { value: "librelog" } });

    await waitFor(() => expect(addButton().disabled).toBe(true));
    fireEvent.click(addButton());
    expect(onSave).not.toHaveBeenCalled();
  });

  it("filters saved terms while typing", async () => {
    render(
      <DictionarySettings
        entries={entries("Librelog", "FastConformer", "Parakeet TDT")}
        onSave={vi.fn()}
      />,
    );

    fireEvent.change(termInput(), { target: { value: "fast" } });

    await waitFor(() => expect(screen.getByText("FastConformer")).toBeTruthy());
    expect(screen.queryByText("Librelog")).toBeNull();
    expect(screen.queryByText("Parakeet TDT")).toBeNull();
  });

  it("fills and focuses the term field with a term the tray asked to add", async () => {
    render(<DictionarySettings entries={[]} onSave={vi.fn()} />);

    act(() => requestDictionaryDraft("Ottobit"));

    await waitFor(() =>
      expect((termInput() as HTMLInputElement).value).toBe("Ottobit"),
    );
    expect(document.activeElement).toBe(termInput());
  });
});
