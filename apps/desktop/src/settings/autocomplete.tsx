import { Trans } from "@lingui/react/macro";
import { useQuery } from "@tanstack/react-query";

import { Button } from "@anlg/ui/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@anlg/ui/components/ui/select";

import { builtinQueries } from "./ai/shared/list-builtin";
import { displayLlmModelId } from "./ai/shared/model-display";

import {
  usableBuiltinModels,
  useAutocompleteChoice,
  useAutocompleteStatus,
} from "~/dictation/autocomplete";
import { localizeExternalMessage } from "~/i18n/external-messages";
import { openSettingsPage } from "~/settings/links";
import { useSetSettingValue } from "~/settings/queries";
import {
  SETTING_CONTROL_CLASS,
  SettingRow,
  SettingSwitchRow,
} from "~/settings/setting-row";
import { useConfigValue } from "~/shared/config";
import { RowCard } from "~/shared/ui/page";
import { ShortcutRow } from "~/shortcuts/row";

/** Suggesting how the text goes on, in any app, with a model on this computer. */
export function AutocompleteSettings() {
  const enabled = useConfigValue("autocomplete_enabled");
  const setEnabled = useSetSettingValue("autocomplete_enabled");
  const windowText = useConfigValue("autocomplete_window_text");
  const setWindowText = useSetSettingValue("autocomplete_window_text");

  return (
    <>
      <SettingSwitchRow
        id="autocomplete"
        title={<Trans>Autocomplete (experimental)</Trans>}
        description={
          <Trans>
            While you type in any app, suggests how the sentence goes on after a
            short pause. It reads the text around the cursor and gives it only
            to a model on this computer; nothing is saved or sent. It never
            reads password fields, nor the apps and websites kept out of
            dictation.
          </Trans>
        }
        checked={enabled}
        onChange={setEnabled}
      />
      {enabled && (
        <>
          <AutocompleteStatusLine />
          <RowCard>
            <ShortcutRow shortcut="autocomplete_shortcut" />
          </RowCard>
          <AutocompleteModelSetting />
          <SettingSwitchRow
            id="autocomplete-window-text"
            title={<Trans>Use the window's text</Trans>}
            description={
              <Trans>
                Also gives the model the title and visible text of the window
                you type in, for suggestions closer to the subject. Not read in
                web browsers.
              </Trans>
            }
            checked={windowText}
            onChange={setWindowText}
          />
        </>
      )}
    </>
  );
}

/** The built-in model used when the selected AI model isn't on this computer. */
function AutocompleteModelSetting() {
  const chosen = useConfigValue("autocomplete_model");
  const setChosen = useSetSettingValue("autocomplete_model");
  const choice = useAutocompleteChoice();
  const builtin = useQuery({ ...builtinQueries.models(), retry: false });
  const models = usableBuiltinModels(builtin.data);
  if (!choice) return null;
  if (choice.type === "server" || models.length < 2)
    return (
      <p className="text-muted-foreground -mt-2 text-xs">
        <ModelInUse
          name={
            choice.type === "server"
              ? choice.model.model
              : displayLlmModelId(choice.model)
          }
        />
      </p>
    );
  return (
    <SettingRow
      title={<Trans>Autocomplete model</Trans>}
      description={
        <Trans>
          Used while your selected AI model isn't one on this computer. A
          smaller model answers sooner.
        </Trans>
      }
    >
      {(labelProps) => (
        <Select
          value={models.some(({ id }) => id === chosen) ? chosen : choice.model}
          onValueChange={setChosen}
        >
          <SelectTrigger {...labelProps} className={SETTING_CONTROL_CLASS}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {models.map((entry) => (
              <SelectItem key={entry.id} value={entry.id}>
                {entry.displayName}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      )}
    </SettingRow>
  );
}

function ModelInUse({ name }: { name: string }) {
  return <Trans>Uses {name}, on this computer.</Trans>;
}

function AutocompleteStatusLine() {
  const state = useAutocompleteStatus((current) => current.state);
  if (state.type === "noModel")
    return (
      <div
        role="status"
        className="-mt-4 flex flex-wrap items-center gap-3 text-xs"
      >
        <span className="text-muted-foreground">
          <Trans>
            Off until there's a model on this computer. Download one in
            Intelligence, or select one from Ollama or LM Studio.
          </Trans>
        </span>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => openSettingsPage("intelligence")}
        >
          <Trans>Choose an AI model</Trans>
        </Button>
      </div>
    );
  return (
    <p role="status" className="text-muted-foreground -mt-4 text-xs">
      {state.type === "running" ? (
        <Trans>On: reading the field you type in.</Trans>
      ) : state.type === "starting" ? (
        <Trans>Loading the model…</Trans>
      ) : state.type === "failed" ? (
        <span className="text-destructive">
          <Trans>
            Can't suggest: {localizeExternalMessage(state.message)} It tries
            again by itself.
          </Trans>
        </span>
      ) : state.type === "noExclusions" ? (
        <Trans>
          Off until you save again the apps and websites never to read.
        </Trans>
      ) : state.type === "paused" ? (
        state.reason === "meeting" ? (
          <Trans>Paused while a meeting records.</Trans>
        ) : (
          <Trans>Paused with your shortcuts.</Trans>
        )
      ) : (
        <Trans>Off while AI is turned off.</Trans>
      )}
    </p>
  );
}
