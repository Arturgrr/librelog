import { serverRequest } from "./api";

import { parsePrivateDataKinds, type PrivateDataKind } from "~/ai/private-data";
import { SETTING_DEFINITIONS } from "~/settings/schema";

const SENT_KEY = "librelog:agent-privacy-sent";
const DEFAULT = SETTING_DEFINITIONS.privacy_redact_kinds.default;

/**
 * Tells each server which private data to hide from agents, since they read
 * there without this computer. Only a choice made here is sent: a computer
 * still on the default must not undo one made on another. Returns false when a
 * server could not be told, to try again.
 */
export async function sendAgentPrivacy(
  connectionIds: string[],
  setting: string,
  storage: Pick<Storage, "getItem" | "setItem"> = localStorage,
): Promise<boolean> {
  const hide: PrivateDataKind[] = parsePrivateDataKinds(setting);
  const told = await Promise.all(
    connectionIds.map(async (id) => {
      const key = `${SENT_KEY}:${id}`;
      if ((storage.getItem(key) ?? DEFAULT) === setting) return true;
      try {
        await serverRequest(id, "PUT", "/v1/mcp/privacy", { hide });
        storage.setItem(key, setting);
        return true;
      } catch (error) {
        console.error("[agents] private data choice not sent", error);
        return false;
      }
    }),
  );
  return told.every(Boolean);
}
