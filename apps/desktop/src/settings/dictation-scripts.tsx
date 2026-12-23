import { Trans, useLingui } from "@lingui/react/macro";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { commands as dictation } from "@anlg/plugin-dictation";
import {
  ArrowDown,
  ArrowUp,
  Pencil,
  Plus,
  Trash,
} from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@anlg/ui/components/ui/dialog";
import { Input } from "@anlg/ui/components/ui/input";
import { Switch } from "@anlg/ui/components/ui/switch";
import { Textarea } from "@anlg/ui/components/ui/textarea";

import {
  type DictationScript,
  dictationScriptName,
  MAX_DICTATION_SCRIPTS,
  SCRIPT_TEMPLATE,
  useDictationScripts,
} from "~/dictation/scripts";
import { setSettingValue } from "~/settings/queries";
import { SettingRow } from "~/settings/setting-row";

const saveAll = (scripts: DictationScript[]) =>
  setSettingValue("dictation_scripts", JSON.stringify(scripts));

async function checkScript(source: string) {
  const result = await dictation.checkDictationScript(source);
  if (result.status === "error") throw new Error(result.error);
  return result.data;
}

/**
 * The person's own TypeScript over each dictation, in the order listed. A
 * script that asks for the network runs without it until allowed, and again
 * after any change to it.
 */
export function DictationScriptSettings() {
  const { t } = useLingui();
  const scripts = useDictationScripts();
  const [editing, setEditing] = useState<DictationScript | null>(null);
  const change = (next: DictationScript) =>
    void saveAll(scripts.map((entry) => (entry.id === next.id ? next : entry)));
  const move = (index: number, by: number) => {
    const next = [...scripts];
    const [script] = next.splice(index, 1);
    next.splice(index + by, 0, script);
    void saveAll(next);
  };

  return (
    <div className="flex flex-col gap-3">
      <SettingRow
        id="dictation-scripts"
        title={<Trans>Scripts</Trans>}
        description={
          <Trans>
            Change each dictation's text with your own TypeScript, after cleanup
            and translation and before your signature. Scripts run in order, cut
            off from your files and from Librelog, and can't use the network
            unless you allow it. If one fails, the text stays as it was.
          </Trans>
        }
      >
        {() => (
          <Button
            variant="outline"
            size="sm"
            disabled={scripts.length >= MAX_DICTATION_SCRIPTS}
            onClick={() =>
              setEditing({
                id: crypto.randomUUID(),
                name: "",
                source: SCRIPT_TEMPLATE,
                enabled: true,
                approved: null,
              })
            }
          >
            <Plus className="size-4" />
            <Trans>Add script</Trans>
          </Button>
        )}
      </SettingRow>
      {scripts.length > 0 && (
        <ul className="flex flex-col gap-2">
          {scripts.map((script, index) => {
            const name = dictationScriptName(script);
            return (
              <li
                key={script.id}
                className="border-border flex flex-col gap-2 rounded-lg border px-3 py-2"
              >
                <div className="flex items-center gap-1">
                  <p className="min-w-0 flex-1 truncate text-sm">{name}</p>
                  <Button
                    variant="ghost"
                    size="icon"
                    disabled={index === 0}
                    aria-label={t`Run ${name} earlier`}
                    onClick={() => move(index, -1)}
                  >
                    <ArrowUp className="size-4" />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon"
                    disabled={index === scripts.length - 1}
                    aria-label={t`Run ${name} later`}
                    onClick={() => move(index, 1)}
                  >
                    <ArrowDown className="size-4" />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon"
                    aria-label={t`Edit ${name}`}
                    onClick={() => setEditing(script)}
                  >
                    <Pencil className="size-4" />
                  </Button>
                  <Button
                    variant="ghost"
                    size="icon"
                    aria-label={t`Remove ${name}`}
                    onClick={() =>
                      void saveAll(
                        scripts.filter((entry) => entry.id !== script.id),
                      )
                    }
                  >
                    <Trash className="size-4" />
                  </Button>
                  <Switch
                    className="ml-2"
                    aria-label={t`Run ${name}`}
                    checked={script.enabled}
                    onCheckedChange={(enabled) =>
                      change({ ...script, enabled })
                    }
                  />
                </div>
                <ScriptNetwork script={script} onChange={change} />
              </li>
            );
          })}
        </ul>
      )}
      <Dialog
        open={editing !== null}
        onOpenChange={(open) => {
          if (!open) setEditing(null);
        }}
      >
        {editing && (
          <ScriptEditor
            key={editing.id}
            script={editing}
            onSave={(next) => {
              void saveAll(
                scripts.some((entry) => entry.id === next.id)
                  ? scripts.map((entry) =>
                      entry.id === next.id ? next : entry,
                    )
                  : [...scripts, next],
              );
              setEditing(null);
            }}
            onCancel={() => setEditing(null)}
          />
        )}
      </Dialog>
    </div>
  );
}

/** Asks before a script that mentions `fetch` may use the network. */
function ScriptNetwork({
  script,
  onChange,
}: {
  script: DictationScript;
  onChange: (script: DictationScript) => void;
}) {
  const [asking, setAsking] = useState(false);
  const check = useQuery({
    queryKey: ["dictation-script", script.source],
    queryFn: () => checkScript(script.source),
    staleTime: Infinity,
  });
  if (check.data?.error) {
    return (
      <p role="alert" className="text-destructive text-xs break-words">
        {check.data.error}
      </p>
    );
  }
  const access = check.data?.access;
  if (!access?.network) return null;
  const allowed = script.approved === access.hash;
  const hosts = access.hosts.join(", ");
  const name = dictationScriptName(script);
  return (
    <div className="flex items-center gap-2">
      <p className="text-muted-foreground min-w-0 flex-1 text-xs break-words">
        {allowed ? (
          <Trans>
            Can use the network, so it can send your dictations out.
          </Trans>
        ) : (
          <Trans>Wants to use the network. It can't until you allow it.</Trans>
        )}
      </p>
      {allowed ? (
        <Button
          variant="outline"
          size="sm"
          onClick={() => onChange({ ...script, approved: null })}
        >
          <Trans>Block network</Trans>
        </Button>
      ) : (
        <Button variant="outline" size="sm" onClick={() => setAsking(true)}>
          <Trans>Allow network…</Trans>
        </Button>
      )}
      <Dialog open={asking} onOpenChange={setAsking}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>
              <Trans>Let {name} use the network?</Trans>
            </DialogTitle>
            <DialogDescription>
              <Trans>
                It will be able to send the text of every dictation, the app you
                dictate into and its language to other computers. Allow it only
                if you wrote it or have read it. If the script changes, Librelog
                asks again.
              </Trans>
            </DialogDescription>
          </DialogHeader>
          {hosts && (
            <p className="text-sm break-words">
              <Trans>It connects to: {hosts}</Trans>
            </p>
          )}
          {access.partial && (
            <p className="text-destructive text-sm">
              <Trans>
                It puts some addresses together as it runs, so it may connect to
                others that can't be listed here.
              </Trans>
            </p>
          )}
          <DialogFooter>
            <Button variant="outline" onClick={() => setAsking(false)}>
              <Trans>Cancel</Trans>
            </Button>
            <Button
              onClick={() => {
                onChange({ ...script, approved: access.hash });
                setAsking(false);
              }}
            >
              <Trans>Allow network</Trans>
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function ScriptEditor({
  script,
  onSave,
  onCancel,
}: {
  script: DictationScript;
  onSave: (script: DictationScript) => void;
  onCancel: () => void;
}) {
  const { t } = useLingui();
  const [sample, setSample] = useState("");
  const save = useMutation({
    mutationFn: async (value: { name: string; source: string }) => {
      const { error } = await checkScript(value.source);
      if (error) throw new Error(error);
      onSave({ ...script, name: value.name.trim(), source: value.source });
    },
  });
  const attempt = useMutation({
    mutationFn: async (source: string) => {
      const result = await dictation.runDictationScripts(
        sample,
        [{ id: script.id, source, approved: script.approved }],
        { app: null, language: null },
      );
      if (result.status === "error") throw new Error(result.error);
      const { text, failures, logs } = result.data;
      if (failures.length > 0) throw new Error(failures[0].message);
      return { text, logs };
    },
  });
  const form = useForm({
    defaultValues: { name: script.name, source: script.source },
    onSubmit: ({ value }) => save.mutate(value),
  });
  const error = save.error ?? attempt.error;

  return (
    <DialogContent className="max-h-[85vh] overflow-y-auto sm:max-w-2xl">
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          event.stopPropagation();
          attempt.reset();
          void form.handleSubmit();
        }}
      >
        <DialogHeader>
          <DialogTitle>
            <Trans>Dictation script</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              Export a function that takes the dictated text and returns what to
              type. It may be async, and has two seconds, or ten once you let it
              use the network with fetch.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        <form.Field name="name">
          {(field) => (
            <label className="flex flex-col gap-2 text-sm">
              <span>
                <Trans>Name</Trans>
              </span>
              <Input
                value={field.state.value}
                placeholder={t`Arrows`}
                onChange={(event) => field.handleChange(event.target.value)}
              />
            </label>
          )}
        </form.Field>
        <form.Field name="source">
          {(field) => (
            <label className="flex flex-col gap-2 text-sm">
              <span>
                <Trans>TypeScript</Trans>
              </span>
              <Textarea
                className="min-h-56 font-mono text-xs"
                spellCheck={false}
                autoCorrect="off"
                autoCapitalize="off"
                value={field.state.value}
                onChange={(event) => field.handleChange(event.target.value)}
              />
            </label>
          )}
        </form.Field>
        <div className="flex flex-col gap-2 text-sm">
          <label className="flex flex-col gap-2">
            <span>
              <Trans>Try it</Trans>
            </span>
            <Textarea
              value={sample}
              placeholder={t`Text to run the script on`}
              onChange={(event) => setSample(event.target.value)}
            />
          </label>
          <Button
            type="button"
            className="self-start"
            variant="outline"
            size="sm"
            disabled={!sample.trim() || attempt.isPending}
            onClick={() => {
              save.reset();
              attempt.mutate(form.state.values.source);
            }}
          >
            <Trans>Run</Trans>
          </Button>
          {attempt.data && (
            <div role="status" className="flex flex-col gap-2">
              <p className="border-border rounded-lg border p-3 whitespace-pre-wrap">
                {attempt.data.text}
              </p>
              {attempt.data.logs.length > 0 && (
                <pre className="text-muted-foreground max-h-32 overflow-auto text-xs whitespace-pre-wrap">
                  {attempt.data.logs.join("\n")}
                </pre>
              )}
            </div>
          )}
        </div>
        {error && (
          <p role="alert" className="text-destructive text-sm break-words">
            {error.message}
          </p>
        )}
        <DialogFooter>
          <Button type="button" variant="outline" onClick={onCancel}>
            <Trans>Cancel</Trans>
          </Button>
          <Button type="submit" disabled={save.isPending}>
            <Trans>Save</Trans>
          </Button>
        </DialogFooter>
      </form>
    </DialogContent>
  );
}
