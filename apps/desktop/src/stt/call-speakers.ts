import type { CallSpeaker } from "@anlg/plugin-transcription";

/** Who one look at the call showed, and which of them was marked as speaking. */
export type CallLook = {
  people: Array<{ name: string; isSelf: boolean }>;
  speaking: number | null;
};

/**
 * A mark comes on a little after someone starts and stays a little after they
 * stop. These move it back to the speech, per place it was read.
 */
export type MarkLag = {
  onsetMs: number;
  tailMs: number;
  /** Looks further apart than this don't join into one stretch. */
  gapMs: number;
};
export const APP_MARK_LAG: MarkLag = {
  onsetMs: 500,
  tailMs: 1_000,
  gapMs: 3_000,
};
/** The extension reports changes, and repeats itself every 5 seconds. */
export const PAGE_MARK_LAG: MarkLag = {
  onsetMs: 300,
  tailMs: 500,
  gapMs: 7_000,
};

const MAX_PEOPLE = 200;
const MAX_NAME_CHARS = 120;

type Hold = { name: string; from: number; to: number; lag: MarkLag };

/**
 * Collects when each other person on a call was seen speaking, in the
 * recording's own time. Names are kept as shown; whatever renders them cleans
 * them (`clean_call_name` in crates/transcript).
 */
export class CallSpeakerLog {
  private people = new Map<string, Array<[number, number]>>();
  private hold: Hold | null = null;
  private changed = false;

  constructor(saved: CallSpeaker[] = []) {
    for (const person of saved)
      this.people.set(person.name, [...(person.spans ?? [])]);
  }

  look(at: number, look: CallLook, lag: MarkLag): void {
    for (const person of look.people) {
      if (!person.isSelf) this.meet(person.name);
    }
    const speaker =
      look.speaking === null ? undefined : look.people[look.speaking];
    const name =
      speaker && !speaker.isSelf && speaker.name.trim()
        ? speaker.name.slice(0, MAX_NAME_CHARS)
        : null;
    const hold = this.hold;
    if (hold && at - hold.to > hold.lag.gapMs) this.release();
    if (this.hold?.name === name) {
      this.hold!.to = Math.max(this.hold!.to, at);
      this.changed = true;
      return;
    }
    if (this.hold) {
      // Someone else's mark, or none, ends it at this look.
      this.hold.to = Math.max(this.hold.to, at);
      this.release();
    }
    if (name) {
      this.hold = { name, from: at, to: at, lag };
      this.changed = true;
    }
  }

  /** The mark can't be read any more: what was seen stands, nothing is added. */
  release(): void {
    const hold = this.hold;
    this.hold = null;
    if (!hold) return;
    const span = settle(hold);
    this.meet(hold.name);
    this.people.get(hold.name)?.push(span);
    this.changed = true;
  }

  /** What to save when anything is new since the last call, else null. */
  take(): CallSpeaker[] | null {
    if (!this.changed) return null;
    this.changed = false;
    return [...this.people].map(([name, spans]) => ({
      name,
      spans:
        this.hold?.name === name ? [...spans, settle(this.hold)] : [...spans],
    }));
  }

  private meet(shown: string): void {
    const name = shown.slice(0, MAX_NAME_CHARS);
    if (this.people.has(name) || this.people.size >= MAX_PEOPLE) return;
    this.people.set(name, []);
    this.changed = true;
  }
}

function settle({ from, to, lag }: Hold): [number, number] {
  const start = Math.round(from - lag.onsetMs);
  return [start, Math.max(start + lag.onsetMs, Math.round(to - lag.tailMs))];
}
