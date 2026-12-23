import { spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = path.dirname(fileURLToPath(import.meta.url));

// The Tauri CLI leaves what --config changed in TAURI_CONFIG.
function bundleIdentifier() {
  const changed = JSON.parse(process.env.TAURI_CONFIG || "{}");
  const config = JSON.parse(
    readFileSync(path.join(scriptDir, "..", "tauri.conf.json"), "utf8"),
  );
  return changed.identifier ?? config.identifier;
}

function runScript(scriptName, args = []) {
  return new Promise((resolve, reject) => {
    const child = spawn("bash", [path.join(scriptDir, scriptName), ...args], {
      stdio: "inherit",
    });

    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) {
        resolve();
        return;
      }

      reject(new Error(`${scriptName} exited with code ${code ?? "unknown"}`));
    });
  });
}

if (process.platform === "win32") {
  console.log("[before-bundle] Windows detected, skipping shell bundle hooks.");
  process.exit(0);
}

if (process.platform === "darwin") {
  await runScript("compile-icons.sh");
  await runScript("app-intents.sh", [bundleIdentifier()]);
}

await runScript("fix-dylib.sh");
