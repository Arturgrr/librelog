import features from "~/settings/managed-features.json";
import type { SettingKey } from "~/settings/schema";
import type { SettingId } from "~/settings/search-index";
import { commands } from "~/types/tauri.gen";

export type ManagedFeature = keyof typeof features;

type FeatureLock = {
  settings: Partial<Record<SettingKey, boolean | string>>;
  rows: SettingId[];
};

const LOCKS = features as unknown as Record<ManagedFeature, FeatureLock>;

let locked: ManagedFeature[] = [];

/** Reads what the organization locks on this computer, once, at startup. */
export async function initializeManagedPolicy(): Promise<void> {
  const ids: string[] = await commands.managedFeatures().catch((error) => {
    console.error("[startup] failed to read the managed policy", error);
    return [];
  });
  locked = (Object.keys(LOCKS) as ManagedFeature[]).filter((feature) =>
    ids.includes(feature),
  );
}

/** Whether the organization that manages this computer turned `feature` off. */
export function isManaged(feature: ManagedFeature): boolean {
  return locked.includes(feature);
}

/**
 * The value a locked setting reads as. What the person chose stays stored, so
 * it is back once the policy is lifted.
 */
export function managedValue(key: SettingKey): boolean | string | undefined {
  for (const feature of locked) {
    const value = LOCKS[feature].settings[key];
    if (value !== undefined) return value;
  }
  return undefined;
}

export function managedSettings(): [SettingKey, boolean | string][] {
  return locked.flatMap(
    (feature) =>
      Object.entries(LOCKS[feature].settings) as [
        SettingKey,
        boolean | string,
      ][],
  );
}

export function isManagedRow(id: SettingId | undefined): boolean {
  return (
    id !== undefined &&
    locked.some((feature) => LOCKS[feature].rows.includes(id))
  );
}
