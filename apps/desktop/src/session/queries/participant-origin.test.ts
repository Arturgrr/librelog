import { describe, expect, it, vi } from "vitest";

vi.mock("~/db", () => ({ useLiveQuery: () => ({ data: undefined }) }));

import { participantOrigins } from "./participant-origin";

describe("participant origins", () => {
  const transcript =
    "Thanks everyone. Ana will send the deck, and we wait for Bob's answer.";

  it("tells speakers, mentioned people and the rest apart", () => {
    expect(
      participantOrigins(
        [
          { humanId: "maria", name: "Maria Souza", spoke: true },
          { humanId: "ana", name: "Ana Lima", spoke: false },
          { humanId: "joao", name: "João Pereira", spoke: false },
          { humanId: "bob", name: "Bob", spoke: false },
        ],
        transcript,
      ),
    ).toEqual({
      maria: "spoke",
      ana: "mentioned",
      joao: "invited",
      bob: "mentioned",
    });
  });

  it("ignores names too short to look for", () => {
    expect(
      participantOrigins(
        [{ humanId: "al", name: "Al", spoke: false }],
        "Al said it all",
      ),
    ).toEqual({ al: "invited" });
  });
});
