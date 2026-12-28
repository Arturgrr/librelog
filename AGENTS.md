# Overview

Librelog is a pnpm and Rust workspace. Read the nearest `AGENTS.md` before changing a component.

- `apps/desktop/`: Tauri 2 with React, TypeScript, Vite, and Tailwind. Zustand owns UI state; TanStack Query/Form own queries, mutations, and forms.
- `apps/native/`: the native GPUI app that will replace `apps/desktop`, not released yet; a Cargo workspace of its own, checked by `native_ci.yaml`. `docs/design/native-upgrade.mdx` lists its stages. `tr("...")` takes messages from `apps/desktop/src/i18n/locales`, or from `apps/native/locales` for those only it has.
- `apps/cli/`: Rust CLI/TUI and MCP entry point (`librelog-cli` package, `librelog` binary).
- `apps/site/`: the public website, a Next.js, React and Tailwind static export in English and Portuguese (`@anlg/site`); see `apps/site/AGENTS.md`.
- `crates/db-app/`: canonical SQLite schema and migrations shared by desktop and the CLI. `db-core` owns runtime initialization, `db-migrate` owns migration execution, and `plugins/db/` exposes the desktop transport. React consumes these through `packages/db-runtime`, `packages/db-react`, and `packages/db-tauri`; `packages/db` is the Drizzle adapter.
- `crates/settings-core/`: every setting's key, path, type and default, and which ones agents may change. `apps/desktop/src/settings/schema.gen.ts` and `agent-editable.json` are written from it by `UPDATE_SETTINGS=1 cargo test -p settings-core`; add or change a setting there, never in the generated files.
- `crates/dictation-runtime/`, `crates/automation-runtime/`, `crates/ai-task-runtime/`: pure reducers that own the state of dictation, the automations and the AI's summaries and titles, without Tauri. A plugin holds each one, and the main window only carries out its effects (`dictation/controller.ts`, `automations/executor.ts`, `store/zustand/ai-task/executor.ts`), so a change of order, timing or state goes in the reducer. See `docs/design/gpui-runtime-split.mdx`.
- `crates/meeting-runtime/`: the decisions after a recording stops (transcribe again, retry, summary, when the audio may go), pure and without state. `stt/capture-lifecycle.ts` asks for them through `plugins/transcription` and carries them out; `stt/after-stop-test-core.ts` stands in for the crate in vitest and must agree with its `tests/vectors.jsonl`.

Sessions are the core entity: all notes are backed by sessions. ProseMirror powers the editor (`packages/editor`, via `@handlewithcare/react-prosemirror`); documents use TipTap-dialect ProseMirror JSON, with converters/validation in `crates/tiptap`.

## Commands

- Install: `pnpm install --frozen-lockfile`. Match CI's Node 22, `package.json#packageManager`, and `rust-toolchain.toml`; keep lockfiles in sync with intentional dependency changes.
- Format: `pnpm exec dprint fmt --allow-no-files <changed-files>`; check: `pnpm exec dprint check --allow-no-files <changed-files>`. Whole-repository check: `pnpm fmt:check`.
- Typecheck (TS): `pnpm -F <package-name> typecheck`; use `pnpm -r typecheck` for changes spanning packages. Use actual names from package manifests, such as `@anlg/desktop`.
- Typecheck (Rust): `cargo check --locked -p <package>`; match the relevant workflow's features and target. A root `cargo check` does not cover every platform.
- Build shared UI before desktop checks: `pnpm -F @anlg/ui build`.
- Desktop dev: `pnpm dev:desktop` (`pnpm dev` runs the same stack). Process Compose 1.122.0+ owns process lifecycle and logs; Turbo owns the shared UI build. See `CONTRIBUTING.md` for control ports and headless use.
- Website: `pnpm dev:site` runs the Next.js dev server on http://127.0.0.1:4321; `pnpm build:site` exports the static site to `apps/site/out`.
- Docs: the Mintlify site in `docs/` (navigation in `docs/docs.json`).

## Pre-commit verification

Treat `.github/workflows/` and their composite actions as the source of truth for commands, setup, features, targets, and exclusions. Re-read them when changing this guide or CI. Run locally reproducible checks before committing; include affected consumers of shared packages even when workflow path filters miss them. A skipped workflow/job is not passing coverage.

### Common checks

- Format the changed files, then check the same files. `fmt.yaml` checks added/copied/modified/renamed files against the PR base and falls back to `pnpm fmt:check` when no base is available. Use the complete branch diff for final verification, not only the last commit. Respect `dprint.json` associations/exclusions: `--allow-no-files` permits excluded paths but does not validate them. Avoid formatting unrelated work in a shared workspace.
- `lint.yaml`: `pnpm exec oxlint --quiet --format=github apps/desktop/src/`. The root `pnpm lint` also runs type-aware Oxlint and ESLint; it is broader than this CI job. Run configured ESLint checks for touched desktop query code with `pnpm exec eslint <changed-files>`.
- CI reuses compiled crates between runs: dependencies through `rust_install`, the workspace's own crates through `scripts/workspace-cache.mjs`. GitHub evicts caches over 10 GB per repository, so a new job shares an existing `cache-key` or goes without one, and a change to a job's cargo commands or to the profiles in `Cargo.toml` bumps the key. A build script that writes outside `OUT_DIR` needs its output listed in `workspace-cache.mjs`.
- `ci.yaml`: run the complete `node --test` command listed there. These run on every PR, including documentation-only changes.
- `zizmor.yaml` runs on every PR. Reproduce `uvx zizmor --format sarif .` (save output outside the repository) with read-only GitHub access; report unavailable authenticated checks. Inspect the SARIF findings: a successful scan/upload does not mean zero findings. Fix findings introduced by workflow/action changes and report existing findings separately.
- For TypeScript changes, run affected packages' typechecks and existing test scripts. For Rust changes, run affected crate checks/tests with the workflow's flags; retain `--locked`, feature selections, test filters, and Clippy's `-D warnings`. Add regression coverage for changed behavior, especially persistence, auth, and recording lifecycles.
- Decide what to test, delete, or leave untested with `.agents/skills/testing/SKILL.md`: one regression test per fix, no tests for CSS, copy, mock call counts, private state, or file layout. Structural and import-boundary rules belong in lint rules, not tests.

### Checks by component

This map is a starting point; execute the relevant workflow's full locally reproducible job, including setup and generated-file checks.

| Changed component                                         | Validation and source                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| --------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Desktop frontend and shared UI/editor packages            | Build `@anlg/ui`, then `pnpm -F @anlg/desktop typecheck`, `pnpm -F @anlg/desktop test`, lint, and i18n validation. Run changed packages' own scripts too. See `desktop_ci.yaml`.                                                                                                                                                                                                                                                                                 |
| Desktop Rust and plugins                                  | See `desktop_ci.yaml`. Its native jobs run on pull requests that touch Rust, Swift or Cargo files, `crates/`, `plugins/`, `apps/cli/`, `apps/desktop/src-tauri/` or `skills/`. Crate tests run on Linux unless they need macOS: `linux_ci` tests the app and every crate outside the workflow's `MACOS_TESTS`, `CLI_TESTS` (tested in `cli_ci.yaml`) and `SKIP_TESTS` lists. macOS is one job on purpose, because hosted macOS runners are scarce: it tests the app with `MACOS_TESTS`, checks both `direct-distribution` and `app-store` features, and on the daily schedule or a manual run tests the whole workspace as before. Add a crate with macOS-specific code or tests to `MACOS_TESTS`, a crate with code for both macOS and Linux (such as `transcribe-gguf`) to `MACOS_AND_LINUX_TESTS`, which both jobs test, and keep the other lists. Windows installs the Vulkan SDK and SPIR-V headers, builds the app's tests and checks that they only delay-load `vulkan-1.dll`; Linux arm64 runs the app's `embedded_cli` tests on the daily schedule or a manual run. Linux jobs that build the app get CMake, the Vulkan headers, `glslc` and the SPIR-V headers from `scripts/setup-linux-others.sh`. Swift window changes also require `swift build --package-path plugins/windows/swift-lib` on macOS; dictation insertion changes require `swift test --package-path crates/dictation-ui-macos/swift-lib`. |
| CLI, agent access, local SQLite schema/migrations, TipTap | See `cli_ci.yaml`: locked tests for `agent-access`, `librelog-cli`, `db-app`, `db-core`, `db-migrate`, and `tiptap`; Clippy with `--all-targets --no-deps -- -D warnings`; CLI build and isolated smoke tests (`linux_bundle` in `desktop_ci.yaml` builds the release one). Preserve the Linux/Windows smoke checks and skill/docs validation.                                                                                                                                                                         |
| Website (`apps/site/`)                                    | See `site.yaml`: `pnpm -F @anlg/site typecheck` (which also catches a missing or extra translation key) and `pnpm -F @anlg/site build`. Check the show, the story and both languages in `pnpm dev:site`; `site.yaml` publishes `main` to GitHub Pages. |

### Generated files and data compatibility

- Desktop i18n has its own `desktop_ci.yaml` job. When translated copy, extraction, or catalogs change, run `pnpm -F @anlg/desktop exec lingui extract --clean --workers 1` and `pnpm -F @anlg/desktop exec lingui compile --strict --workers 1`; include the resulting `apps/desktop/src/i18n/locales` changes and rerun until stable. `pnpm -F @anlg/desktop i18n:check` includes a diff against HEAD, so an intentional uncommitted catalog change will fail that final diff. Run it when catalogs are committed/clean; do not discard intended translations to make it pass.
- Regenerate native bindings and permissions using their owning Rust build/generator; do not hand-edit generated output. The Linux and macOS desktop jobs check `plugins/db/js/bindings.gen.ts`, `plugins/db/permissions/autogenerated`, and `plugins/db/permissions/schemas/schema.json` for drift; the db plugin's tests, which regenerate the bindings, run on Linux. Generated bindings differ when `prettier` is on `PATH`, so regenerate them without it.
- Keep shipped SQLite migration IDs/SQL append-only, and update the Drizzle adapter when schema changes affect it. Follow `crates/db-app/AGENTS.md` for schema rules and databases left by the removed sync. Test upgrades from supported older schemas as well as fresh initialization.

Fix failures caused by the change before committing. If an existing unrelated failure or unavailable platform, secrets, hardware, or infrastructure prevents a check, record the exact command, result, and reason in the handoff. Keep focused passes separate from full-suite failures; do not report full validation or release readiness with unresolved gates.

## Guidelines

- JavaScript/TypeScript formatting runs through `oxfmt` via dprint's exec plugin.
- Use `useForm` (tanstack-form) and `useQuery`/`useMutation` (tanstack-query) for form/mutation state. Avoid manual state management (e.g. `setError`).
- Keep schema creation, migrations, and DB initialization on the Rust side. TypeScript consumes the shared transport contracts; the Drizzle adapter uses `executeProxy` and must not parse SQL or remap named rows into positional rows.
- New SQLite migrations must be downgrade-safe (older builds tolerate newer schemas): additive only, new columns nullable or with a DEFAULT. If a migration can't be downgrade-safe, add a `-- breaking` line to the leading comment block of its `.sql` file so older builds refuse the database with an update prompt. Nightly and stable desktop builds share one database, so a breaking migration published in Nightly locks stable out until stable ships it.
- Branch naming: `fix/`, `chore/`, `refactor/` prefixes.
- PR titles and commit messages: the title summarizes intent, not the diff or a ticket number. The description is a short summary of what changed, not a generated commit log or file-by-file recap. See `.github/PULL_REQUEST_TEMPLATE.md` for the Intent/How tested structure.

## Code Style

- Avoid creating types/interfaces unless shared. Inline function props.
- Do not write comments unless code is non-obvious. Comments should explain "why", not "what".
- Use `cn` from `@anlg/utils` for conditional classNames. Always pass an array, split by logical grouping.
- Use `motion/react` instead of `framer-motion`.
- Prefer DOM order for local overlap and portals for cross-tree floating UI. Use `z-index` only inside a bounded stacking context with explicit sibling ordering; do not add arbitrary global or escalating values.

## CLI TUI Command Architecture

Choose the lightest command structure that fits the workflow.

Use the full reducer/effect/runtime split only when the command has async orchestration, a multi-step workflow, or substantial state transitions that benefit from reducer-style tests.

```
commands/<name>/
  mod.rs        -- Screen impl, Args, run()          [glue]
  app.rs        -- App or screen-local state          [optional]
  action.rs     -- Action enum                        [optional]
  effect.rs     -- Effect enum                        [optional]
  runtime.rs    -- Runtime, RuntimeEvent              [async I/O]
  ui.rs         -- draw(frame, app)                   [rendering]
```

Naming rules:

- Types drop the command prefix: `App`, `Action`, `Effect`, `Runtime`, `RuntimeEvent`
- `app.rs` → `app/mod.rs` with private submodules when state is complex
- `ui.rs` → `ui/mod.rs` with sub-files when rendering is complex
- `action.rs`/`effect.rs` are siblings of `mod.rs` when they exist; do not create them by default for simple list/detail screens
- `app.rs` contains no rendering logic, no API calls, no async code when using the reducer pattern
- Prefer `screen.rs` plus a small local state struct for simple browse/select flows
- Do not add parent-level action/effect translation layers that proxy child workflows through another command's reducer

## Misc

- Do not create summary docs or example code files unless requested.
