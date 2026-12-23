import { useEffect } from "react";

import { sendAgentPrivacy } from "./agent-privacy";
import { useConnections } from "./api";

import { useSettingsReady } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";

const RETRY_MS = 60_000;

/** Keeps what the servers hide from agents the same as in Privacy. */
export function AgentPrivacySync() {
  const ready = useSettingsReady();
  const setting = useConfigValue("privacy_redact_kinds");
  const { data: connections } = useConnections();
  const ids = (connections ?? []).map((connection) => connection.id).join("\n");

  useEffect(() => {
    if (!ready || !ids) return;
    let retry: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    const send = async () => {
      const told = await sendAgentPrivacy(ids.split("\n"), setting).catch(
        (error: unknown) => {
          // A setting that can't be read is not one to send.
          console.error("[agents] private data choice", error);
          return true;
        },
      );
      if (!told && !stopped) retry = setTimeout(() => void send(), RETRY_MS);
    };
    void send();
    return () => {
      stopped = true;
      clearTimeout(retry);
    };
  }, [ready, ids, setting]);

  return null;
}
