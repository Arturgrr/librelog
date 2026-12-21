// Keep in sync with plugins/tray/src/feedback.rs and the field ids in
// .github/ISSUE_TEMPLATE.
const NEW_ISSUE_URL = "https://github.com/Arturgrr/librelog/issues/new";

export function isBetaVersion(version: string) {
  return version.includes("-beta.");
}

// Pre-fills the app version, macOS version, and chip, plus any fields the
// person reviewed first. Nothing is sent until they submit the form on GitHub.
export function issueFormUrl(
  template: "bug_report.yml" | "feedback.yml",
  device: { appVersion: string; osVersion: string; arch: string },
  // Other form fields by id, such as `logs` from a scrubbed problem report.
  fields: Record<string, string> = {},
) {
  const url = new URL(NEW_ISSUE_URL);
  url.searchParams.set("template", template);
  url.searchParams.set("version", device.appVersion);
  url.searchParams.set("macos", device.osVersion);
  url.searchParams.set(
    "chip",
    device.arch === "aarch64"
      ? "Apple silicon (arm64 build)"
      : device.arch === "x86_64"
        ? "Intel (x86_64 build)"
        : `${device.arch} build`,
  );
  for (const [id, value] of Object.entries(fields)) {
    url.searchParams.set(id, value);
  }
  return url.toString();
}
