import { existsSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";

import { manifestFor } from "../build.mjs";

const folder = join(__dirname, "../extension");

it("each browser gets a manifest whose files exist and whose version it accepts", () => {
  const chrome = manifestFor("chrome", "0.22.0-beta.3");
  const firefox = manifestFor("firefox", "0.22.0-beta.3");
  expect(chrome.version).toBe("0.22.0.3");
  expect(manifestFor("chrome", "0.22.0").version).toBe("0.22.0.9999");
  expect(firefox).not.toHaveProperty("key");
  expect(firefox.background).not.toHaveProperty("service_worker");
  for (const file of [
    chrome.background.service_worker,
    ...firefox.background.scripts,
    ...Object.values(chrome.icons as Record<string, string>),
  ])
    expect(existsSync(join(folder, file)), file).toBe(true);
  expect(readdirSync(folder)).not.toContain("manifest.json");
});
