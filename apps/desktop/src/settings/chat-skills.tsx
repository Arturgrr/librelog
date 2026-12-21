import { Trans, useLingui } from "@lingui/react/macro";
import { useMutation } from "@tanstack/react-query";
import { useRef } from "react";

import { Plus, Trash } from "@anlg/ui/components/icons";
import { Button } from "@anlg/ui/components/ui/button";
import { Switch } from "@anlg/ui/components/ui/switch";

import {
  type ChatSkill,
  MAX_SKILLS,
  parseChatSkills,
  parseSkillMarkdown,
} from "~/chat/skills";
import { useSetSettingValue } from "~/settings/queries";
import { useConfigValue } from "~/shared/config";
import { id } from "~/shared/utils";

export function ChatSkills() {
  const { t } = useLingui();
  const skills = parseChatSkills(useConfigValue("chat_skills"));
  const setStored = useSetSettingValue("chat_skills");
  const store = (next: ChatSkill[]) => setStored(JSON.stringify(next));
  const input = useRef<HTMLInputElement>(null);

  const add = useMutation({
    mutationFn: async (file: File) => {
      if (skills.length >= MAX_SKILLS) {
        throw new Error(t`You can add up to ${MAX_SKILLS} skills.`);
      }
      const parsed = parseSkillMarkdown(await file.text(), file.name);
      if (typeof parsed === "string") throw new Error(parsed);
      const same = skills.find(
        (skill) =>
          skill.name.toLocaleLowerCase() === parsed.name.toLocaleLowerCase(),
      );
      // Adding a skill again under the same name updates it.
      store(
        same
          ? skills.map((skill) =>
              skill.id === same.id ? { ...skill, ...parsed } : skill,
            )
          : [...skills, { id: id(), enabled: true, ...parsed }],
      );
    },
  });

  return (
    <section className="flex flex-col gap-4" data-setting-id="chat-skills">
      <div>
        <h2 className="font-sans text-lg font-semibold">
          <Trans>Skills</Trans>
        </h2>
        <p className="text-muted-foreground text-xs">
          <Trans>
            Teach the chat a workflow with a SKILL.md file. The chat sees each
            skill's name and description, and reads its instructions when a
            request needs them. They're sent to your AI model with the chat.
          </Trans>
        </p>
      </div>
      {skills.length > 0 ? (
        <ul className="flex flex-col gap-2">
          {skills.map((skill) => (
            <li
              key={skill.id}
              className="border-border flex items-start gap-2 rounded-md border px-3 py-2"
            >
              <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="text-sm font-medium">{skill.name}</span>
                {skill.description ? (
                  <span className="text-muted-foreground line-clamp-2 text-xs">
                    {skill.description}
                  </span>
                ) : null}
              </div>
              <Switch
                aria-label={t`Use ${skill.name} in the chat`}
                checked={skill.enabled}
                onCheckedChange={(enabled) =>
                  store(
                    skills.map((other) =>
                      other.id === skill.id ? { ...other, enabled } : other,
                    ),
                  )
                }
              />
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="size-7"
                aria-label={t`Remove ${skill.name}`}
                onClick={() =>
                  store(skills.filter((other) => other.id !== skill.id))
                }
              >
                <Trash className="size-3.5" />
              </Button>
            </li>
          ))}
        </ul>
      ) : null}
      <div className="flex flex-wrap items-center gap-2">
        <input
          ref={input}
          type="file"
          accept=".md,text/markdown"
          className="hidden"
          onChange={(event) => {
            const file = event.target.files?.[0];
            event.target.value = "";
            if (file) add.mutate(file);
          }}
        />
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={add.isPending}
          onClick={() => input.current?.click()}
        >
          <Plus className="size-3.5" aria-hidden="true" />
          <Trans>Add SKILL.md</Trans>
        </Button>
        {add.isError ? (
          <span className="text-danger text-xs">{add.error.message}</span>
        ) : null}
      </div>
    </section>
  );
}
