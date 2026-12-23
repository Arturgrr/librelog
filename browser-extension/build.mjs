// Builds the extension for Chromium browsers (.zip) and Firefox (.xpi):
//   node browser-extension/build.mjs <version> [output folder]
// Load the result as docs/browser-extension.mdx says. Nothing is uploaded to
// a store.
import { execFileSync } from "node:child_process";
import {
  cpSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));

const read = (name) =>
  JSON.parse(readFileSync(join(here, "manifests", `${name}.json`), "utf8"));

/** Browsers take only numbers here; Chrome can also show the full version. */
export function manifestFor(browser, version) {
  const match = /^(\d+)\.(\d+)\.(\d+)(?:-[a-z]+\.(\d+))?$/.exec(version);
  if (!match) throw new Error(`unexpected version: ${version}`);
  const [, major, minor, patch, pre] = match;
  // A release has to sort above its betas, which carry 1 and up.
  const last = pre ?? "9999";
  return {
    ...read("base"),
    version: [major, minor, patch, last].join("."),
    ...(browser === "chrome" ? { version_name: version } : {}),
    ...read(browser),
  };
}

export function build(version, output) {
  mkdirSync(output, { recursive: true });
  return ["chrome", "firefox"].map((browser) => {
    const folder = join(output, `unpacked-${browser}`);
    rmSync(folder, { recursive: true, force: true });
    cpSync(join(here, "extension"), folder, { recursive: true });
    // Firefox loads the scripts from its manifest instead.
    if (browser === "firefox") rmSync(join(folder, "background.js"));
    writeFileSync(
      join(folder, "manifest.json"),
      `${JSON.stringify(manifestFor(browser, version), null, 2)}\n`,
    );
    const extension = browser === "firefox" ? "xpi" : "zip";
    const file = join(
      output,
      `Librelog-extension-${browser}_${version}.${extension}`,
    );
    rmSync(file, { force: true });
    execFileSync("zip", ["-q", "-X", "-r", file, "."], { cwd: folder });
    return file;
  });
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [version, output = join(here, "dist")] = process.argv.slice(2);
  if (!version) {
    console.error("usage: node browser-extension/build.mjs <version> [folder]");
    process.exit(2);
  }
  for (const file of build(version, resolve(output))) console.log(file);
}
