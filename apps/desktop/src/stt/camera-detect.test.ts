import { describe, expect, it } from "vitest";

import { createCameraWatch } from "./camera-detect";

const app = (id: string) => ({ id, name: id });

describe("createCameraWatch", () => {
  it("offers an app once while it keeps the camera on", () => {
    const watch = createCameraWatch();
    expect(watch([app("zoom")], [])).toEqual([app("zoom")]);
    expect(watch([app("zoom")], [])).toEqual([]);
    expect(watch([], [])).toEqual([]);
    expect(watch([app("zoom")], [])).toEqual([app("zoom")]);
  });

  it("leaves out ignored apps", () => {
    const watch = createCameraWatch();
    expect(watch([app("obs"), app("teams")], ["obs"])).toEqual([app("teams")]);
  });
});
