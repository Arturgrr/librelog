import { commands as fs2Commands } from "@anlg/plugin-fs2";

/** One dictation as a block of the file: its time, then its text. */
export function dictationFileEntry(text: string, at: Date): string {
  const pad = (value: number) => String(value).padStart(2, "0");
  const stamp = `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())} ${pad(at.getHours())}:${pad(at.getMinutes())}`;
  return `[${stamp}] ${text.trim()}\n`;
}

/** Adds a dictation to the end of `path`, creating the file when missing. */
export async function appendDictationToFile(path: string, text: string) {
  const result = await fs2Commands.appendTextFile(
    path,
    dictationFileEntry(text, new Date()),
  );
  if (result.status === "error") throw new Error(result.error);
}
