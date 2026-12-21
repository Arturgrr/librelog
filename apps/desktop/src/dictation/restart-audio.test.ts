import { describe, expect, it } from "vitest";

import { isMicrophoneOpenFailure } from "./restart-audio";

describe("isMicrophoneOpenFailure", () => {
  it("is the recorder's failure to open the microphone", () => {
    expect(
      isMicrophoneOpenFailure(
        "microphone capture failed: microphone capture initialization failed: timeout",
      ),
    ).toBe(true);
    expect(isMicrophoneOpenFailure("voice recording failed: disk full")).toBe(
      false,
    );
  });
});
