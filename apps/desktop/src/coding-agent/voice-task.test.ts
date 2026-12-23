import { afterEach, expect, it, vi } from "vitest";

const prepare = vi.hoisted(() => vi.fn());
vi.mock("./terminals", () => ({ prepareCodingAgent: prepare }));
vi.mock("@anlg/plugin-windows", () => ({
  commands: { windowShow: vi.fn() },
}));

import { toggleSpokenTask } from "./voice-task";

import { type DictationPrint, useDictationStatus } from "~/dictation/state";

afterEach(() => useDictationStatus.setState({ control: null }));

it("the second press stops, and the words wait for the person instead of running", () => {
  let print: DictationPrint | undefined;
  const run = vi.fn(async (_command: string, started?: DictationPrint) => {
    print = started ?? print;
    return true;
  });
  useDictationStatus.setState({
    control: { run, stopHeard: vi.fn(), abandon: vi.fn() },
  });

  toggleSpokenTask();
  toggleSpokenTask();
  expect(run.mock.calls.map(([command]) => command)).toEqual(["start", "stop"]);

  print!.settle({ type: "printed", text: "Fix the menu", rawText: "" });
  expect(prepare).toHaveBeenCalledWith({ task: "Fix the menu" });
  toggleSpokenTask();
  expect(run).toHaveBeenLastCalledWith("start", expect.anything());
});
