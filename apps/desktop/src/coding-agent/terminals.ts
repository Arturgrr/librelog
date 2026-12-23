import "@xterm/xterm/css/xterm.css";

import { t } from "@lingui/core/macro";
import { Channel } from "@tauri-apps/api/core";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import { create } from "zustand";

import {
  type CodingAgent,
  commands as agent,
  type TerminalEvent,
} from "@anlg/plugin-agent";
import { agentCommands as database } from "@anlg/plugin-db";
import { commands as notification } from "@anlg/plugin-notification";
import { toast } from "@anlg/ui/components/ui/toast";

import { CODING_AGENT_NAMES } from "./agents";

import { hidePrivateData } from "~/ai/private-data";
import { useTabs } from "~/store/zustand/tabs";

export type RunningAgent = {
  id: string;
  agent: CodingAgent;
  folder: string;
  /** Its exit code once it ended. */
  exited: number | null;
  /** It asked for the person while they were not looking at it. */
  waiting: boolean;
};

/** What the next agent starts with, for the person to check before it runs. */
export type AgentDraft = { task: string; sessionId: string | null };

const EMPTY: AgentDraft = { task: "", sessionId: null };

export const useCodingAgents = create<{
  running: RunningAgent[];
  /** The terminal shown; null while a new agent is prepared. */
  selected: string | null;
  draft: AgentDraft;
}>(() => ({ running: [], selected: null, draft: EMPTY }));

type Screen = { terminal: Terminal; fit: FitAddon; shown: boolean };

// Outside React: an agent keeps working, and its terminal keeps what it
// printed, while another page is open.
const screens = new Map<string, Screen>();

function update(id: string, change: Partial<RunningAgent>) {
  useCodingAgents.setState(({ running }) => ({
    running: running.map((entry) =>
      entry.id === id ? { ...entry, ...change } : entry,
    ),
  }));
}

export function decodeOutput(data: string): Uint8Array {
  return Uint8Array.from(atob(data), (character) => character.charCodeAt(0));
}

/** Shows the new-agent form with `draft`, which runs only once the person says so. */
export function prepareCodingAgent(draft: Partial<AgentDraft>) {
  useCodingAgents.setState({ selected: null, draft: { ...EMPTY, ...draft } });
  useTabs.getState().openNew({ type: "coding_agent" });
}

export function selectCodingAgent(id: string | null) {
  useCodingAgents.setState({ selected: id });
}

function unwrap<T>(
  result: { status: "ok"; data: T } | { status: "error"; error: string },
): T {
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/** Tells the person an agent asks for them, unless they are looking at it. */
function askForPerson(id: string) {
  if (screens.get(id)?.shown && document.hasFocus()) return;
  const entry = useCodingAgents
    .getState()
    .running.find((running) => running.id === id);
  if (!entry || entry.waiting) return;
  update(id, { waiting: true });
  const name = CODING_AGENT_NAMES[entry.agent];
  if (document.hasFocus()) {
    toast.info(t`${name} is waiting for you`, {
      action: {
        label: t`See`,
        onClick: () => {
          selectCodingAgent(id);
          useTabs.getState().openNew({ type: "coding_agent" });
        },
      },
    });
    return;
  }
  notification
    .showNotification({
      key: `coding-agent-${id}`,
      title: t`${name} is waiting for you`,
      message: t`Open Librelog to answer it.`,
      timeout: { secs: 20, nanos: 0 },
      source: null,
      start_time: null,
      participants: null,
      event_details: null,
      action_label: t`Open Librelog`,
      action: null,
      action_menu: null,
      action_variant: null,
      options: null,
      footer: null,
      icon: null,
    })
    .catch((error) => console.error("[coding-agent] notification", error));
}

export async function runCodingAgent({
  agent: kind,
  folder,
  draft,
}: {
  agent: CodingAgent;
  folder: string;
  draft: AgentDraft;
}) {
  // Sensitive meetings are refused there, as for every agent.
  const original = draft.sessionId
    ? unwrap(await database.meetingMarkdown(draft.sessionId))
    : null;
  // The agent sends what it reads to its own service. The task is what the
  // person wrote to it, as in the terminal, so it goes as it is.
  const meeting = original
    ? (await hidePrivateData([original])).texts[0]
    : original;
  const id = crypto.randomUUID();
  const terminal = new Terminal({
    cols: 100,
    rows: 30,
    cursorBlink: true,
    fontFamily: "ui-monospace, Menlo, Consolas, monospace",
    fontSize: 12,
    // Agents colour their screens for a dark terminal.
    theme: { background: "#16181c", foreground: "#e6e6e6" },
  });
  const fit = new FitAddon();
  terminal.loadAddon(fit);
  const report = (result: Promise<{ status: string; error?: string }>) =>
    void result.then(
      (answer) => {
        if (answer.status === "error")
          console.error("[coding-agent] terminal", answer.error);
      },
      (error) => console.error("[coding-agent] terminal", error),
    );
  terminal.onData((data) => {
    update(id, { waiting: false });
    report(agent.writeTerminal(id, data));
  });
  terminal.onResize(({ cols, rows }) =>
    report(agent.resizeTerminal(id, cols, rows)),
  );
  terminal.onBell(() => askForPerson(id));
  // How Codex and others notify in terminals that support it. `9;4` is a
  // progress bar.
  terminal.parser.registerOscHandler(9, (data) => {
    if (!data.startsWith("4;")) askForPerson(id);
    return true;
  });

  // An agent can end before it is listed.
  let exited: number | null = null;
  const events = new Channel<TerminalEvent>();
  events.onmessage = (event) => {
    if (!screens.has(id)) return;
    if (event.type === "output") {
      terminal.write(decodeOutput(event.data));
      return;
    }
    exited = event.code;
    update(id, { exited, waiting: false });
    terminal.options.disableStdin = true;
    terminal.options.cursorBlink = false;
  };
  screens.set(id, { terminal, fit, shown: false });
  try {
    unwrap(
      await agent.openTerminal(
        {
          id,
          agent: kind,
          folder,
          task: draft.task.trim() || null,
          meeting,
          cols: terminal.cols,
          rows: terminal.rows,
        },
        events,
      ),
    );
  } catch (error) {
    screens.delete(id);
    terminal.dispose();
    throw error;
  }
  useCodingAgents.setState(({ running }) => ({
    running: [...running, { id, agent: kind, folder, exited, waiting: false }],
    selected: id,
    draft: EMPTY,
  }));
}

/** Ends the agent if it still runs, and forgets its terminal. */
export async function closeCodingAgent(id: string) {
  unwrap(await agent.closeTerminal(id));
  useCodingAgents.setState(({ running, selected }) => ({
    running: running.filter((entry) => entry.id !== id),
    selected: selected === id ? null : selected,
  }));
  screens.get(id)?.terminal.dispose();
  screens.delete(id);
}

/** Puts the agent's terminal in `host` until the returned function is called. */
export function showTerminal(id: string, host: HTMLElement) {
  const screen = screens.get(id);
  if (!screen) return () => {};
  const { terminal, fit } = screen;
  if (terminal.element) host.append(terminal.element);
  else terminal.open(host);
  screen.shown = true;
  update(id, { waiting: false });
  const resized = new ResizeObserver(() => {
    if (host.clientWidth > 0 && host.clientHeight > 0) fit.fit();
  });
  resized.observe(host);
  terminal.focus();
  return () => {
    resized.disconnect();
    screen.shown = false;
    terminal.element?.remove();
  };
}
