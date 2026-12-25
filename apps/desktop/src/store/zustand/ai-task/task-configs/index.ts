import type { LanguageModel, TextStreamPart } from "ai";

import type { VocabularyEntry } from "@anlg/plugin-dictation";
import type {
  EnhanceSystem,
  EnhanceUser,
  TitleSystem,
  TitleUser,
  SummaryLengthPolicy,
} from "@anlg/plugin-template";

import type { EnhanceImageContext } from "./enhance-images";
import { enhanceSuccess } from "./enhance-success";
import { enhanceTransform } from "./enhance-transform";
import { enhanceWorkflow } from "./enhance-workflow";
import { titleSuccess } from "./title-success";
import { titleTransform } from "./title-transform";
import { titleWorkflow } from "./title-workflow";

import type { ModelParameters } from "~/ai/model-parameters";
import type { SettingValues } from "~/settings/schema";
import { StreamTransform } from "~/store/zustand/ai-task/shared/transform_infra";
import type { TaskState, TaskStepInfo } from "~/store/zustand/ai-task/tasks";
import type { MeetingSpelling } from "~/stt/meeting-spelling";

export type TaskType = "enhance" | "title";

export interface TaskArgsMap {
  enhance: {
    sessionId: string;
    enhancedNoteId: string;
    templateId?: string;
    // A one-off request for this generation only, such as "shorter".
    instruction?: string;
    // A few sentences without a template, for a very short meeting.
    brief?: boolean;
    // The model picked for this generation; the configured one when unset.
    llm?: { provider: string; model: string };
    pendingAutoEnhance?: {
      generation: string;
      expectedBody: string;
      expectedContentFormat: string;
    };
  };
  title: {
    sessionId: string;
    enhancedNote?: string;
    skipPersist?: boolean;
  };
}

export interface TaskArgsMapTransformed {
  enhance: EnhanceSystem &
    EnhanceUser & {
      imageContext: EnhanceImageContext[];
      lengthPolicy: SummaryLengthPolicy | null;
      dictionaryTerms: VocabularyEntry[];
      meetingSpelling?: MeetingSpelling | null;
      aboutMe: string;
      instruction: string;
      brief?: boolean;
      transcriptSignature: string;
      llm?: { provider: string; model: string } | null;
      modelParameters?: ModelParameters;
    };
  title: TitleSystem & TitleUser & { dictionaryTerms: VocabularyEntry[] };
}

export type TaskId<T extends TaskType = TaskType> = `${string}-${T}`;

export function createTaskId<T extends TaskType>(
  entityId: string,
  taskType: T,
): TaskId<T> {
  return `${entityId}-${taskType}` as TaskId<T>;
}

export interface TaskConfig<T extends TaskType = TaskType> {
  transformArgs: (
    args: TaskArgsMap[T],
    settingsValues: SettingValues,
  ) => Promise<TaskArgsMapTransformed[T]>;
  executeWorkflow: (params: {
    model: LanguageModel;
    args: TaskArgsMapTransformed[T];
    onProgress: (step: TaskStepInfo<T>) => void;
    signal: AbortSignal;
  }) => AsyncIterable<TextStreamPart<any>>;
  transforms?: StreamTransform[];
  onSuccess?: (params: {
    taskId: TaskId<T>;
    text: string;
    model: LanguageModel;
    /** Set when `model` is the fallback, written in place of a failed one. */
    fallback?: { provider: string; model: string } | null;
    args: TaskArgsMap[T];
    transformedArgs: TaskArgsMapTransformed[T];
    signal: AbortSignal;
    startTask: <K extends TaskType>(
      taskId: TaskId<K>,
      config: {
        model: LanguageModel;
        taskType: K;
        args: TaskArgsMap[K];
        onComplete?: (text: string) => void;
      },
    ) => Promise<void>;
    getTaskState: <K extends TaskType>(
      taskId: TaskId<K>,
    ) => TaskState<K> | undefined;
  }) => Promise<void> | void;
}

type TaskConfigMap = {
  [K in TaskType]: TaskConfig<K>;
};

export const TASK_CONFIGS: TaskConfigMap = {
  enhance: {
    ...enhanceWorkflow,
    ...enhanceTransform,
    ...enhanceSuccess,
  },
  title: {
    ...titleWorkflow,
    ...titleTransform,
    ...titleSuccess,
  },
};
