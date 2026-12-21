import { describe, expect, it } from "vitest";

import { parseInputChannels } from "./input-channels";

describe("parseInputChannels", () => {
  it("keeps each device's whole input number", () => {
    expect(
      parseInputChannels('{"Scarlett 2i2":2,"Bad":0,"Odd":1.5,"Text":"1"}'),
    ).toEqual({ "Scarlett 2i2": 2 });
  });

  it("records the mix for anything that is not a map of devices", () => {
    expect(parseInputChannels("not json")).toEqual({});
    expect(parseInputChannels("[1,2]")).toEqual({});
    expect(parseInputChannels("null")).toEqual({});
  });
});
