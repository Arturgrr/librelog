import { create } from "zustand";

import type { LocalModel } from "@anlg/plugin-local-stt";

import type { SttFeature } from "~/stt/features";

export const usePendingSttSelection = create<{
  /** The model to select once it is downloaded, for the notes or `feature`. */
  selection: {
    provider: string;
    model: LocalModel;
    feature?: SttFeature;
  } | null;
  queuedDownloads: LocalModel[];
  failedDownloads: Partial<Record<LocalModel, string>>;
}>()(() => ({ selection: null, queuedDownloads: [], failedDownloads: {} }));
