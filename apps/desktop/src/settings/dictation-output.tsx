import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { save } from "@tauri-apps/plugin-dialog";

import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";

const MODES = ["paste", "copy", "file"] as const;

/** Where a dictation goes: into the focused field, or only to the clipboard. */
export function DictationOutputSettings() {
  const { t } = useLingui();
  const stored = useConfigValue("dictation_output_mode");
  const mode = MODES.find((mode) => mode === stored) ?? "paste";
  const setMode = useSetSettingValue("dictation_output_mode");
  const returnToApp = useConfigValue("dictation_return_to_app");
  const setReturnToApp = useSetSettingValue("dictation_return_to_app");
  const labels = {
    paste: t`Paste`,
    copy: t`Copy only`,
    file: t`Add to a file`,
  };

  return (
    <div className="flex flex-col gap-6">
      <SettingRow
        id="dictation-output"
        title={<Trans>Output</Trans>}
        description={
          mode === "file" ? (
            <Trans>
              Each dictation is added to the end of a text file, with its time,
              and nothing is typed.
            </Trans>
          ) : mode === "copy" ? (
            <Trans>
              Each dictation goes to the clipboard, and nothing is typed. Paste
              it where you want it.
            </Trans>
          ) : (
            <Trans>
              Each dictation is inserted into the focused text field.
            </Trans>
          )
        }
      >
        {(labelProps) => (
          <Select value={mode} onValueChange={setMode}>
            <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {MODES.map((option) => (
                <SelectItem key={option} value={option}>
                  {labels[option]}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        )}
      </SettingRow>
      {mode === "file" && <OutputFileRow />}
      {mode === "paste" && (
        <SettingSwitchRow
          id="return-to-app"
          title={<Trans>Return to the app you started in</Trans>}
          description={
            <Trans>
              If you move to another app before the text is ready, Librelog
              switches back before inserting. When it can't, the text goes where
              the focus is.
            </Trans>
          }
          checked={returnToApp}
          onChange={setReturnToApp}
        />
      )}
    </div>
  );
}

function OutputFileRow() {
  const path = useConfigValue("dictation_output_file");
  const setPath = useSetSettingValue("dictation_output_file");
  const choose = useMutation({
    mutationFn: async () => {
      const picked = await save({
        defaultPath: path || "dictations.md",
        filters: [{ name: "Text", extensions: ["md", "txt"] }],
      });
      if (picked) setPath(picked);
    },
  });

  return (
    <SettingRow
      id="dictation-output-file"
      title={<Trans>File</Trans>}
      description={
        path ? (
          <span className="break-all">{path}</span>
        ) : (
          <Trans>Choose a file. Until then, dictations are copied.</Trans>
        )
      }
    >
      {(labelProps) => (
        <Button
          {...labelProps}
          type="button"
          variant="outline"
          className={SETTING_CONTROL_CLASS}
          disabled={choose.isPending}
          onClick={() => choose.mutate()}
        >
          <Trans>Choose file…</Trans>
        </Button>
      )}
    </SettingRow>
  );
}
