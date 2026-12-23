import { takeSentences } from "./speakable";

export type VoiceState =
  | "starting"
  | "listening"
  /** Someone is talking. */
  | "hearing"
  | "thinking"
  | "speaking"
  /** A dictation has the microphone. */
  | "paused";

export type VoiceEnd =
  | { reason: "stopped" }
  /** Nobody talked for a while. */
  | { reason: "quiet" }
  | { reason: "failed"; error: unknown };

/** What a turn's microphone reports. */
export type TurnUpdate = "speechStarted" | "ended" | "yielded";

/** The answer to the last question, as far as it is written. */
export type Answer = {
  /** Null until it has begun. */
  id: string | null;
  text: string;
  done: boolean;
  error?: unknown;
};

/** Ends on its own after this long without anyone talking. */
export const QUIET_LIMIT_MS = 60_000;
/** Speakers, wireless ones above all, play on for a moment after the end. */
export const ECHO_MS = 300;

/**
 * A spoken conversation with the chat: listen, send what was said once the
 * person stops, read the answer aloud, listen again. Only one side has the
 * floor. While it reads, the microphone is closed, unless `canInterrupt`
 * says the computer's own voice can be taken out of it; talking then stops
 * the reading.
 */
export class VoiceConversation {
  private state: VoiceState = "starting";
  private over = false;
  private paused = false;
  /** Tells the turn the microphone is open for from earlier ones. */
  private turn = 0;
  private open = false;
  /** Opens and closes the microphone one at a time, in order. */
  private microphone: Promise<void> = Promise.resolve();
  private transcribing = false;
  private quiet: ReturnType<typeof setTimeout> | undefined;
  /** Between a question and the end of its answer. */
  private awaiting = false;
  /** The chat's last answer, and the one before the question. */
  private latest: string | null = null;
  private previous: string | null = null;
  private finished = false;
  private read = 0;
  /** The microphone was opened, or tried, to be interrupted. */
  private interruptible = false;
  private queue: string[] = [];
  /** The sentence being read; replaced or cleared when it is cut short. */
  private saying: object | null = null;

  constructor(
    private readonly deps: {
      canInterrupt: boolean;
      listen: (
        withoutEcho: boolean,
        onUpdate: (update: TurnUpdate) => void,
      ) => Promise<void>;
      /** Closes the microphone and throws away what it heard. */
      cancel: () => Promise<void>;
      /** Closes the microphone; what was said, or "" for nothing. */
      transcribe: () => Promise<string>;
      send: (text: string) => void;
      /** Stops an answer still being written. */
      stopAnswer: () => void;
      /** `wanted` turns false once it is cut short. */
      say: (sentence: string, wanted: () => boolean) => Promise<void>;
      hush: () => void;
      onState: (state: VoiceState) => void;
      onEnd: (end: VoiceEnd) => void;
    },
  ) {}

  start() {
    return this.listen(false);
  }

  end(end: VoiceEnd = { reason: "stopped" }) {
    if (this.over) return;
    this.over = true;
    this.hush();
    void this.close();
    this.deps.onEnd(end);
  }

  /** Cuts the answer short and listens. */
  interrupt() {
    if (this.over || !this.awaiting) return;
    this.dropAnswer();
    void this.listen(false);
  }

  /** A dictation takes the microphone, and the quiet it needs. */
  pause() {
    if (this.over || this.paused) return;
    this.paused = true;
    // Read again from its start once the dictation ends.
    this.hush();
    void this.close();
    this.set("paused");
  }

  resume() {
    if (this.over || !this.paused) return;
    this.paused = false;
    if (this.awaiting || this.transcribing) {
      this.set("thinking");
      this.speak();
    } else {
      void this.listen(false);
    }
  }

  /** The chat's last answer, whenever it changes. */
  answer({ id, text, done, error }: Answer) {
    this.latest = id;
    if (this.over || !this.awaiting) return;
    if (error !== undefined) {
      this.end({ reason: "failed", error });
      return;
    }
    // Still the answer to the question before.
    if (id === null || id === this.previous) return;
    const { sentences, end } = takeSentences(text, this.read, done);
    this.read = end;
    this.queue.push(...sentences);
    this.finished = done;
    this.speak();
  }

  private set(state: VoiceState) {
    clearTimeout(this.quiet);
    if (state === "listening")
      this.quiet = setTimeout(
        () => this.end({ reason: "quiet" }),
        QUIET_LIMIT_MS,
      );
    if (this.state === state) return;
    this.state = state;
    this.deps.onState(state);
  }

  private change(run: () => Promise<void>) {
    this.microphone = this.microphone.then(run).catch(console.error);
    return this.microphone;
  }

  private close() {
    this.turn += 1;
    this.interruptible = false;
    return this.change(() => this.release());
  }

  private async release() {
    if (!this.open) return;
    this.open = false;
    await this.deps.cancel();
  }

  private listen(withoutEcho: boolean, after = 0) {
    if (this.over || this.paused) return Promise.resolve();
    const turn = ++this.turn;
    const current = () => turn === this.turn && !this.over;
    this.interruptible = withoutEcho;
    if (!withoutEcho) this.set("starting");
    return this.change(async () => {
      await this.release();
      if (after) await new Promise((resolve) => setTimeout(resolve, after));
      if (!current()) return;
      try {
        await this.deps.listen(withoutEcho, (update) => {
          if (current()) this.heard(update);
        });
      } catch (error) {
        if (!current()) return;
        // Reading on without being interruptible beats ending.
        if (withoutEcho) console.error("[voice-chat] can't interrupt", error);
        else this.end({ reason: "failed", error });
        return;
      }
      this.open = true;
      if (!current()) await this.release();
      else if (!withoutEcho && this.state === "starting") this.set("listening");
    });
  }

  private heard(update: TurnUpdate) {
    switch (update) {
      case "speechStarted":
        if (this.awaiting) this.dropAnswer();
        this.set("hearing");
        return;
      case "ended":
        void this.finishTurn();
        return;
      case "yielded":
        // Its microphone is already gone.
        this.open = false;
        this.pause();
    }
  }

  private async finishTurn() {
    this.open = false;
    this.turn += 1;
    this.transcribing = true;
    this.set("thinking");
    try {
      const text = await this.deps.transcribe();
      if (this.over) return;
      if (!text) {
        void this.listen(false);
        return;
      }
      this.previous = this.latest;
      this.finished = false;
      this.read = 0;
      this.awaiting = true;
      this.deps.send(text);
    } catch (error) {
      this.end({ reason: "failed", error });
    } finally {
      this.transcribing = false;
    }
  }

  private hush() {
    if (!this.saying) return;
    this.saying = null;
    this.deps.hush();
  }

  private dropAnswer() {
    this.awaiting = false;
    this.queue = [];
    this.hush();
    if (!this.finished) this.deps.stopAnswer();
  }

  private speak() {
    if (this.over || this.paused || this.saying || !this.awaiting) return;
    const sentence = this.queue[0];
    if (sentence === undefined) {
      if (!this.finished) return;
      this.awaiting = false;
      void this.listen(false, ECHO_MS);
      return;
    }
    const saying = {};
    this.saying = saying;
    this.set("speaking");
    if (this.deps.canInterrupt && !this.interruptible) void this.listen(true);
    this.deps
      .say(sentence, () => this.saying === saying)
      .then(
        () => {
          if (this.saying !== saying) return;
          this.saying = null;
          this.queue.shift();
          this.speak();
        },
        (error) => {
          if (this.saying === saying) this.end({ reason: "failed", error });
        },
      );
  }
}
