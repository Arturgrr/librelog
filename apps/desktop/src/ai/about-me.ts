export const MAX_ABOUT_ME_LENGTH = 1_000;
export const MAX_ROLE_LENGTH = 120;

/** The user's own description, as a system prompt section; empty when unset. */
export function formatAboutMe({
  role,
  aboutMe,
}: {
  role: string | undefined;
  aboutMe: string | undefined;
}): string {
  const trimmedRole = role?.trim().slice(0, MAX_ROLE_LENGTH) ?? "";
  const trimmedAbout = aboutMe?.trim().slice(0, MAX_ABOUT_ME_LENGTH) ?? "";
  if (!trimmedRole && !trimmedAbout) return "";

  return [
    "# About the User",
    "",
    "The user described themselves as below. Use it to judge what matters to them and to write from their point of view. Never attribute anything to them that the source material does not show.",
    "",
    trimmedRole ? `Role: ${trimmedRole}` : null,
    trimmedAbout ? `About them: ${trimmedAbout}` : null,
  ]
    .filter((line) => line !== null)
    .join("\n");
}

export function appendAboutMe(prompt: string, aboutMe: string): string {
  return aboutMe ? `${prompt.trimEnd()}\n\n${aboutMe}` : prompt;
}
