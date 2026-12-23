#!/usr/bin/env node
// Builds the portable Windows zip from a finished Windows build: the app, the
// programs and files the installer would add, and the `portable` marker that
// makes Librelog keep its data beside itself (crates/portable).
//
//   node scripts/windows-portable.mjs --release-dir target/release \
//     --config apps/desktop/src-tauri/tauri.conf.stable.json \
//     --out Librelog-portable-x64.zip
//
// The command-line tool goes in when `cargo xtask prepare-binaries` built it.
// `--program name.exe=path` adds another program.

import { spawnSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";

const TAURI_DIR = path.join(
  path.dirname(fileURLToPath(import.meta.url)),
  "../apps/desktop/src-tauri",
);

const MARKER = `With this file here, Librelog keeps everything it saves in the "data" folder
beside it. Without it, Librelog uses this computer's own folders.
`;

const isObject = (value) =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** JSON Merge Patch, as Tauri applies --config files. */
export function mergeConfig(base, patch) {
  if (!isObject(patch)) return patch;
  const merged = isObject(base) ? { ...base } : {};
  for (const [key, value] of Object.entries(patch)) {
    if (value === null) delete merged[key];
    else merged[key] = mergeConfig(merged[key], value);
  }
  return merged;
}

/** What goes in the folder: each file's place there and where it comes from. */
export function portableFiles({ config, releaseDir, triple, programs = {} }) {
  const files = {
    [`${config.mainBinaryName}.exe`]: path.join(
      releaseDir,
      `${config.mainBinaryName}.exe`,
    ),
  };
  for (const [from, to] of Object.entries(config.bundle?.resources ?? {})) {
    // Icons of the macOS app.
    if (!from.endsWith(".icns")) files[to] = path.join(TAURI_DIR, from);
  }
  for (const program of config.bundle?.externalBin ?? []) {
    files[`${path.basename(program)}.exe`] = path.join(
      TAURI_DIR,
      `${program}-${triple}.exe`,
    );
  }
  const cli = path.join(TAURI_DIR, `resources/cli/librelog-cli-${triple}.exe`);
  if (existsSync(cli)) files["librelog-cli.exe"] = cli;
  for (const name of existsSync(releaseDir) ? readdirSync(releaseDir) : []) {
    if (name.toLowerCase().endsWith(".dll")) {
      files[name] = path.join(releaseDir, name);
    }
  }
  return { ...files, ...programs };
}

export function writePortableFolder(folder, files) {
  mkdirSync(folder, { recursive: true });
  for (const [to, from] of Object.entries(files)) {
    if (!existsSync(from)) throw new Error(`${to}: ${from} does not exist`);
    cpSync(from, path.join(folder, to), { recursive: true });
  }
  writeFileSync(path.join(folder, "portable"), MARKER.replace(/\n/g, "\r\n"));
}

function zip(parent, folder, out) {
  rmSync(out, { force: true });
  mkdirSync(path.dirname(out), { recursive: true });
  // Windows has bsdtar, which writes a zip for a name that ends so.
  const [command, args] =
    process.platform === "win32"
      ? [
          path.join(
            process.env.SystemRoot ?? "C:\\Windows",
            "System32/tar.exe",
          ),
          ["-a", "-c", "-f", out, folder],
        ]
      : ["zip", ["-q", "-r", out, folder]];
  const { status, error } = spawnSync(command, args, {
    cwd: parent,
    stdio: "inherit",
  });
  if (error || status !== 0) {
    throw error ?? new Error(`${command} exited with code ${status}`);
  }
}

function main() {
  const { values } = parseArgs({
    options: {
      "release-dir": { type: "string" },
      config: { type: "string", multiple: true, default: [] },
      program: { type: "string", multiple: true, default: [] },
      triple: { type: "string", default: "x86_64-pc-windows-msvc" },
      out: { type: "string" },
    },
  });
  if (!values["release-dir"] || !values.out) {
    throw new Error("Pass --release-dir and --out");
  }
  const read = (file) => JSON.parse(readFileSync(file, "utf8"));
  const config = values.config
    .map(read)
    .reduce(mergeConfig, read(path.join(TAURI_DIR, "tauri.conf.json")));
  const programs = Object.fromEntries(
    values.program.map((entry) => {
      const at = entry.indexOf("=");
      if (at <= 0) throw new Error(`--program ${entry}: use name.exe=path`);
      return [entry.slice(0, at), path.resolve(entry.slice(at + 1))];
    }),
  );
  const parent = mkdtempSync(path.join(tmpdir(), "librelog-portable-"));
  try {
    writePortableFolder(
      path.join(parent, config.productName),
      portableFiles({
        config,
        releaseDir: path.resolve(values["release-dir"]),
        triple: values.triple,
        programs,
      }),
    );
    zip(parent, config.productName, path.resolve(values.out));
  } finally {
    rmSync(parent, { recursive: true, force: true });
  }
  console.log(values.out);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
