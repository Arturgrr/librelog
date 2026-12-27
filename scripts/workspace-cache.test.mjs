import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import {
  localPackages,
  restore,
  save,
  workspaceFiles,
} from "./workspace-cache.mjs";

const temporary = (t) => {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), "workspace-cache-"));
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }));
  return directory;
};

const run = (cwd, command, ...args) =>
  execFileSync(command, args, { cwd, encoding: "utf8", stdio: "pipe" });

function commit(root, files) {
  for (const [name, content] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(root, name)), { recursive: true });
    fs.writeFileSync(path.join(root, name), content);
  }
  run(root, "git", "add", "-A");
  run(
    root,
    "git",
    "-c",
    "user.name=t",
    "-c",
    "user.email=t@example.com",
    "commit",
    "-qm",
    "x",
  );
}

// A checkout like a CI run's: every file is new.
function checkout(origin, directory) {
  run(path.dirname(directory), "git", "clone", "-q", origin, directory);
  return directory;
}

const mtime = (...parts) => fs.statSync(path.join(...parts)).mtimeMs / 1000;

test("a file a run saw change stays newer than what that run did not rebuild", (t) => {
  const base = temporary(t);
  const origin = path.join(base, "origin");
  fs.mkdirSync(origin);
  run(origin, "git", "init", "-q");
  const manifest = '[package]\nname = "one"\nversion = "0.1.0"\n';
  commit(origin, {
    "Cargo.toml": manifest,
    "Cargo.lock":
      'version = 4\n\n[[package]]\nname = "one"\nversion = "0.1.0"\n',
    "src/lib.rs": "a",
    "other/x.rs": "x",
  });
  const cache = path.join(base, "cache");

  const first = checkout(origin, path.join(base, "first"));
  restore(first, cache, path.join(first, "target"));
  const unit = path.join(first, "target/debug/deps/one-0123456789abcdef.d");
  fs.mkdirSync(path.dirname(unit), { recursive: true });
  fs.writeFileSync(unit, "");
  const built = mtime(unit) - 100;
  fs.utimesSync(unit, built, built);
  save(first, cache, path.join(first, "target"));

  commit(origin, { "src/lib.rs": "b" });
  const second = checkout(origin, path.join(base, "second"));
  restore(second, cache, path.join(second, "target"));
  const restored = "target/debug/deps/one-0123456789abcdef.d";
  assert.ok(mtime(second, "src/lib.rs") > mtime(second, restored));
  assert.ok(mtime(second, "src") > mtime(second, restored));
  assert.ok(mtime(second, "other/x.rs") < mtime(second, restored));
  // This run builds nothing, yet its checkout is the one the cache describes.
  save(second, cache, path.join(second, "target"));

  const third = checkout(origin, path.join(base, "third"));
  restore(third, cache, path.join(third, "target"));
  assert.ok(mtime(third, "src/lib.rs") > mtime(third, restored));
});

test("only the workspace's crates are stored, without programs or Swift checkouts", (t) => {
  const target = temporary(t);
  const hash = "0123456789abcdef";
  const files = [
    `debug/.fingerprint/my-crate-${hash}/invoked.timestamp`,
    `debug/.fingerprint/serde-${hash}/invoked.timestamp`,
    `debug/build/my-crate-${hash}/output`,
    `debug/build/my-crate-${hash}/out/swift-rs/lib/debug/liblib.a`,
    `debug/build/my-crate-${hash}/out/swift-rs/lib/checkouts/a.swift`,
    `debug/deps/libmy_crate-${hash}.rlib`,
    `debug/deps/my_crate-${hash}`,
    `debug/deps/libserde-${hash}.rlib`,
    `aarch64-apple-darwin/release/deps/libmy_crate-${hash}.rmeta`,
  ];
  for (const file of files) {
    fs.mkdirSync(path.dirname(path.join(target, file)), { recursive: true });
    fs.writeFileSync(path.join(target, file), "");
  }
  assert.deepEqual(
    workspaceFiles(target, [
      { name: "my-crate", targets: ["my-crate"] },
    ]).sort(),
    [files[0], files[2], files[3], files[5], files[8]].sort(),
  );
});

test("a vendored crate outside the workspace counts as this repository's", () => {
  const lock = `version = 4

[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "vendored"
version = "0.0.2"
dependencies = [
 "serde",
]
`;
  assert.deepEqual(localPackages(lock), ["vendored"]);
});
