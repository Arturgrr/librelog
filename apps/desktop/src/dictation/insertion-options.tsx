import {
  type InsertMethod,
  commands as dictation,
} from "@anlg/plugin-dictation";
import { useMountEffect } from "@anlg/ui/hooks/use-mount-effect";

import { useConfigValue } from "~/shared/config";

export const INSERT_METHODS = [
  "auto",
  "controlV",
  "controlShiftV",
  "shiftInsert",
  "type",
  "keys",
] as const satisfies readonly InsertMethod[];

export function normalizeInsertMethod(value: unknown): InsertMethod {
  return INSERT_METHODS.find((method) => method === value) ?? "auto";
}

// Applies the options one change at a time, in order.
let applied: Promise<unknown> = Promise.resolve();

/**
 * Hands Settings > Dictation's insertion method, Shift+Enter apps and typing
 * into terminals to every insertion from now on.
 */
export function InsertionOptions() {
  const method = normalizeInsertMethod(
    useConfigValue("dictation_insert_method"),
  );
  const shiftEnter = useConfigValue("dictation_shift_enter");
  const shiftEnterApps = useConfigValue("dictation_shift_enter_apps");
  const typeInTerminals = useConfigValue("dictation_type_in_terminals");
  const copyWithoutField = useConfigValue("dictation_copy_without_field");
  const apps =
    shiftEnter === "all"
      ? []
      : shiftEnter === "apps" && shiftEnterApps.length > 0
        ? shiftEnterApps
        : null;
  return (
    <Apply
      key={JSON.stringify([method, apps, typeInTerminals, copyWithoutField])}
      method={method}
      shiftEnter={apps}
      typeInTerminals={typeInTerminals}
      copyWithoutField={copyWithoutField}
    />
  );
}

function Apply(options: {
  method: InsertMethod;
  shiftEnter: string[] | null;
  typeInTerminals: boolean;
  copyWithoutField: boolean;
}) {
  useMountEffect(() => {
    applied = applied
      .then(() => dictation.setDictationInsertion(options))
      .catch((error: unknown) => {
        console.warn("[dictation] the insertion options did not apply", error);
      });
  });
  return null;
}
