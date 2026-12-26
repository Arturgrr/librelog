// Carries the compiled workspace crates from one CI run to the next. rust-cache
// keeps the dependencies and drops the workspace's own crates, because Cargo
// compares modification times and a fresh checkout makes every file look new.
//
//   node scripts/workspace-cache.mjs restore <cache-dir> <target-dir>
//   node scripts/workspace-cache.mjs save    <cache-dir> <target-dir>
//
// `save` stores the crates next to a manifest of every tracked file: its git
// hash and its modification time. `restore` gives a file whose hash did not
// change the time it had, and any other file the current time. Cargo then
// rebuilds what depends on a changed file, and nothing else. The recorded
// time, not just "old", matters: a crate that a run did not build stays older
// than the change that run saw, so a later run still rebuilds it.

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const MANIFEST = "manifest.json";
// The manifest of this run's own checkout, which `save` stores.
const ASSIGNED = "assigned.json";
const ARCHIVE = "crates.tar";
// Older than anything a build writes.
const EPOCH = Date.UTC(2020, 0, 1) / 1000;

// What build scripts write outside the target directory. Cargo does not run a
// fresh build script again, so these have to come back with it.
const BUILD_SCRIPT_OUTPUTS = ["apps/desktop/src-tauri/resources/mlx.metallib"];

// The app depends on every other crate and embeds the frontend and the version,
// so hardly any run could reuse it, and it is the largest by far.
const ALWAYS_REBUILT = new Set(["desktop"]);

const git = (root, ...args) =>
  execFileSync("git", ["-C", root, ...args], {
    encoding: "utf8",
    maxBuffer: 1 << 28,
  });

// Every tracked file and directory with the hash of its content; a directory's
// covers everything under it, for build scripts that watch directories.
export function trackedHashes(root) {
  const hashes = new Map();
  for (const line of git(root, "ls-tree", "-r", "-t", "-z", "HEAD").split(
    "\0",
  )) {
    if (!line) continue;
    const tab = line.indexOf("\t");
    const [mode, , hash] = line.slice(0, tab).split(" ");
    hashes.set(line.slice(tab + 1), `${mode} ${hash}`);
  }
  return hashes;
}

// Files a job changed after checkout, and the directories around them: their
// crates were built from something other than HEAD.
function changedInJob(root) {
  const changed = new Set();
  const names = git(root, "diff", "--name-only", "-z", "HEAD").split("\0");
  for (let name of names.filter(Boolean)) {
    for (; name && name !== "."; name = path.posix.dirname(name)) {
      changed.add(name);
    }
  }
  return changed;
}

export function restore(root, cacheDir, targetDir) {
  const manifestPath = path.join(cacheDir, MANIFEST);
  const previous = fs.existsSync(manifestPath)
    ? JSON.parse(fs.readFileSync(manifestPath, "utf8"))
    : null;
  const now = Math.floor(Date.now() / 1000);

  const changed = [];
  const assigned = {};
  for (const [name, hash] of trackedHashes(root)) {
    let time = EPOCH;
    if (previous) {
      const entry = previous[name];
      if (entry?.[0] === hash) {
        time = entry[1];
      } else {
        time = now;
        changed.push(name);
      }
    }
    const file = path.join(root, name);
    if (fs.lstatSync(file, { throwIfNoEntry: false })) {
      fs.lutimesSync(file, time, time);
      assigned[name] = [hash, time];
    }
  }
  fs.mkdirSync(cacheDir, { recursive: true });
  fs.writeFileSync(path.join(cacheDir, ASSIGNED), JSON.stringify(assigned));

  if (!previous) {
    console.log("No workspace crates cached; Cargo builds all of them.");
    return;
  }
  fs.mkdirSync(targetDir, { recursive: true });
  const archive = path.join(cacheDir, ARCHIVE);
  execFileSync("tar", ["-xf", archive, "-C", targetDir], { stdio: "inherit" });
  const outputs = path.join(cacheDir, "outputs");
  if (fs.existsSync(outputs)) {
    fs.cpSync(outputs, root, { recursive: true, preserveTimestamps: true });
  }
  fs.rmSync(archive);
  console.log(
    `Restored the workspace crates; ${changed.length} files changed since.`,
  );
  for (const name of changed.slice(0, 40)) console.log(`  ${name}`);
}

function* walk(directory) {
  if (!fs.existsSync(directory)) return;
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    const file = path.join(directory, entry.name);
    if (entry.isDirectory()) yield* walk(file);
    else yield file;
  }
}

// A build directory holds a Swift package's whole checkout and object files,
// gigabytes of them, but the crate only links the archives.
const inSwiftBuild = /\/out\/swift-rs\//;
const swiftOutput = /\.(a|metallib)$/;

// The files of the workspace's own crates under `targetDir`, relative to it.
export function workspaceFiles(targetDir, packages) {
  const names = new Set();
  const artifacts = new Set();
  for (const { name, targets } of packages) {
    names.add(name);
    for (const target of targets) {
      const artifact = target.replaceAll("-", "_");
      artifacts.add(artifact).add(`lib${artifact}`);
    }
  }
  const isUnitOf = (set, entry) => {
    const match = /^(.+)-[0-9a-f]{16}(?:\..*)?$/.exec(entry);
    return match !== null && set.has(match[1]);
  };

  const files = [];
  const visit = (directory) => {
    for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue;
      const child = path.join(directory, entry.name);
      if (entry.name === ".fingerprint" || entry.name === "build") {
        for (const unit of fs.readdirSync(child)) {
          if (!isUnitOf(names, unit)) continue;
          for (const file of walk(path.join(child, unit))) {
            const portable = file.replaceAll(path.sep, "/");
            if (
              inSwiftBuild.test(portable) &&
              !swiftOutput.test(portable) &&
              !fs.lstatSync(file).isSymbolicLink()
            ) {
              continue;
            }
            files.push(file);
          }
        }
      } else if (entry.name === "deps") {
        for (const file of fs.readdirSync(child)) {
          // Test programs, without an extension, are large; Cargo links them
          // again. Object files are left over from an interrupted build.
          if (
            /\.[a-z]+$/.test(file) &&
            !file.endsWith(".o") &&
            isUnitOf(artifacts, file)
          ) {
            files.push(path.join(child, file));
          }
        }
      } else if (fs.existsSync(path.join(child, "deps"))) {
        visit(child);
      } else if (/^[a-z0-9_]+-[a-z0-9_]+-[a-z0-9_-]+$/.test(entry.name)) {
        // A target triple's directory.
        visit(child);
      }
    }
  };
  visit(targetDir);
  for (const file of walk(targetDir)) {
    if (path.basename(file) === "mlx.metallib") files.push(file);
  }
  // Sorted, so that a crate's .rlib and .rmeta compress together.
  return [...new Set(files)]
    .map((file) => path.relative(targetDir, file))
    .sort();
}

// The crates of Cargo.lock that come from this repository.
export function localPackages(lock) {
  return lock
    .split("[[package]]")
    .slice(1)
    .filter((entry) => !/^source = /m.test(entry))
    .map((entry) => /^name = "(.+)"$/m.exec(entry)[1]);
}

export function save(root, cacheDir, targetDir) {
  const manifest = JSON.parse(
    fs.readFileSync(path.join(cacheDir, ASSIGNED), "utf8"),
  );
  for (const name of changedInJob(root)) delete manifest[name];
  fs.rmSync(cacheDir, { recursive: true });
  fs.mkdirSync(cacheDir, { recursive: true });
  fs.writeFileSync(path.join(cacheDir, MANIFEST), JSON.stringify(manifest));

  const metadata = JSON.parse(
    execFileSync(
      "cargo",
      ["metadata", "--no-deps", "--locked", "--format-version", "1"],
      { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 },
    ),
  );
  const packages = metadata.packages.map(({ name, targets }) => ({
    name,
    targets: targets.map((target) => target.name),
  }));
  // A crate the workspace excludes, such as a vendored one, is not in the
  // metadata, but rebuilding it would rebuild everything above it.
  const lock = fs.readFileSync(path.join(root, "Cargo.lock"), "utf8");
  for (const name of localPackages(lock)) {
    if (!packages.some((member) => member.name === name)) {
      packages.push({ name, targets: [name] });
    }
  }
  const files = workspaceFiles(
    targetDir,
    packages.filter(({ name }) => !ALWAYS_REBUILT.has(name)),
  );
  const list = path.join(cacheDir, "files");
  fs.writeFileSync(list, files.join("\0") + "\0");
  execFileSync(
    "tar",
    // pax keeps the fractions of a second that Cargo compares.
    [
      "--format=pax",
      "-cf",
      path.join(cacheDir, ARCHIVE),
      "-C",
      targetDir,
      "--null",
      "-T",
      list,
    ],
    { stdio: "inherit" },
  );
  fs.rmSync(list);

  for (const name of BUILD_SCRIPT_OUTPUTS) {
    if (!fs.existsSync(path.join(root, name))) continue;
    const copy = path.join(cacheDir, "outputs", name);
    fs.mkdirSync(path.dirname(copy), { recursive: true });
    fs.cpSync(path.join(root, name), copy, { preserveTimestamps: true });
  }
  const size = fs.statSync(path.join(cacheDir, ARCHIVE)).size;
  console.log(
    `Stored ${files.length} files of ${packages.length} crates, ${Math.round(size / 1e6)} MB.`,
  );
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [command, cacheDir, targetDir] = process.argv.slice(2);
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
  const commands = { restore, save };
  if (!commands[command] || !cacheDir || !targetDir) {
    console.error(
      "Usage: workspace-cache.mjs restore|save <cache-dir> <target-dir>",
    );
    process.exit(1);
  }
  commands[command](root, path.resolve(cacheDir), path.resolve(targetDir));
}
