import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  connections: [] as {
    id: string;
    name: string;
    url: string;
    personal: boolean;
  }[],
  models: [] as { id: string; kind: string; inUse: boolean }[],
  offline: false,
  // The space of each note, as the database returns it.
  homes: {} as Record<string, object[]>,
  baseUrl: "",
}));

vi.mock("@anlg/plugin-server", () => ({
  events: { serverSynced: { listen: async () => () => {} } },
  commands: {
    connections: async () => ({ status: "ok", data: mocks.connections }),
    aiEndpoint: async (id: string) => ({
      status: "ok",
      data: { baseUrl: `https://${id}.test/openai/v1`, apiKey: `key-${id}` },
    }),
    request: async () =>
      mocks.offline
        ? { status: "error", error: "offline" }
        : { status: "ok", data: mocks.models },
  },
}));
vi.mock("~/db", () => ({
  liveQueryClient: {
    execute: async (_sql: string, [id]: [string]) => mocks.homes[id] ?? [],
  },
  useLiveQuery: ({
    params = [],
    enabled = true,
    mapRows,
  }: {
    params?: string[];
    enabled?: boolean;
    mapRows: (rows: object[]) => unknown;
  }) => ({
    data: enabled ? mapRows(mocks.homes[params[0] ?? ""] ?? []) : undefined,
    isLoading: false,
  }),
}));
vi.mock("~/settings/queries", () => ({ useSettingsReady: () => true }));
vi.mock("~/settings/providers", () => ({
  providerRowId: (type: string, id: string) => `${type}:${id}`,
  useAiProvider: () => ({ base_url: mocks.baseUrl, api_key: "own" }),
  useAiProviders: () => ({}),
  useAiProvidersState: () => ({
    isReady: true,
    providers: {
      "stt:openai_compatible": { base_url: mocks.baseUrl, api_key: "own" },
    },
  }),
}));
vi.mock("~/shared/config", () => ({
  useConfigValues: () => ({
    intelligence_disabled: false,
    current_llm_provider: "custom",
    current_llm_model: "mine",
    current_stt_provider: "openai_compatible",
    current_stt_model: "mine",
  }),
}));

import {
  assertNoteMayUse,
  blockedServer,
  companyServerAt,
  type ModelUse,
} from "./models";
import type { Team } from "./queries";

import { useLLMConnection } from "~/ai/hooks";
import { useSTTConnection } from "~/stt/useSTTConnection";

const OWN = "http://localhost:8000/v1";
const ACME = "https://acme.test/openai/v1";

function home(connection: string, models: "team" | "own" = "team") {
  return [
    {
      home_id: `space-${connection}`,
      held: 1,
      space_id: `space-${connection}`,
      connection_id: connection,
      name: connection,
      role: "editor",
      member_count: 3,
      root_folder: connection,
      models,
    },
  ];
}

function render<T>(hook: () => T) {
  const client = new QueryClient();
  return renderHook(hook, {
    wrapper: ({ children }: { children: ReactNode }) =>
      createElement(QueryClientProvider, { client }, children),
  }).result;
}

const url = (use: ModelUse, sessionId?: string) =>
  use === "llm"
    ? render(() => useLLMConnection(sessionId).conn?.baseUrl ?? null)
    : render(() => useSTTConnection(sessionId).conn?.baseUrl ?? null);

beforeEach(() => {
  mocks.connections = [
    { id: "mine", name: "Home", url: "https://mine.test", personal: true },
    { id: "acme", name: "Acme", url: "https://acme.test/", personal: false },
    { id: "beta", name: "Beta", url: "https://beta.test", personal: false },
  ];
  mocks.models = [
    { id: "whisper", kind: "transcription", inUse: true },
    { id: "qwen", kind: "llm", inUse: true },
  ];
  mocks.offline = false;
  mocks.homes = { acme: home("acme"), own: home("acme", "own") };
  mocks.baseUrl = OWN;
});

describe.each(["llm", "transcription"] as const)("models for %s", (use) => {
  it("uses the company's for its notes and the person's for the others", async () => {
    const company = url(use, "acme");
    const personal = url(use, "personal");
    const none = url(use);
    await waitFor(() => {
      expect(company.current).toBe(ACME);
      expect(personal.current).toBe(OWN);
      expect(none.current).toBe(OWN);
    });
  });

  it("follows the person's choice to use their own", async () => {
    const own = url(use, "own");
    await waitFor(() => expect(own.current).toBe(OWN));
  });

  it("never reaches a company's server with what is personal", async () => {
    mocks.baseUrl = ACME;
    const seen: (string | null)[] = [];
    const record = (sessionId?: string) =>
      render(() => {
        const conn =
          use === "llm"
            ? useLLMConnection(sessionId).conn
            : useSTTConnection(sessionId).conn;
        seen.push(conn?.baseUrl ?? null);
        return conn;
      });
    record("personal");
    record();
    const own = url(use, "own");
    await waitFor(() => expect(own.current).toBe(ACME));
    // Not even while the list of servers was still loading.
    expect(seen.every((value) => value === null)).toBe(true);
  });

  it("falls back to the person's when the company has no model", async () => {
    mocks.models = [];
    const company = url(use, "acme");
    await waitFor(() => expect(company.current).toBe(OWN));
  });

  it("keeps to the company's while its server is away", async () => {
    mocks.offline = true;
    const company = url(use, "acme");
    await waitFor(() => expect(company.current).toBe(ACME));
  });
});

describe("company servers", () => {
  it("are told apart by their whole address", () => {
    const connections = mocks.connections as never;
    expect(companyServerAt(`${ACME}/`, connections)?.id).toBe("acme");
    expect(companyServerAt("https://ACME.test", connections)?.id).toBe("acme");
    for (const other of [
      "https://acme.test.evil.example/v1",
      "https://acme.test:8443/v1",
      "https://mine.test/openai/v1",
      "",
      null,
    ]) {
      expect(companyServerAt(other, connections)).toBeNull();
    }
    const beta = { connectionId: "beta" } as Team;
    expect(blockedServer(ACME, beta, connections)?.id).toBe("acme");
  });

  it("refuse the audio of notes that are not theirs", async () => {
    await expect(assertNoteMayUse("personal", ACME)).rejects.toThrow("Acme");
    await assertNoteMayUse("acme", ACME);
    await assertNoteMayUse("personal", OWN);
    await assertNoteMayUse("personal", "soniqo://local");
  });
});
