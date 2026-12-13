# Librelog documentation instructions

## Scope

- This is the Mintlify project for Librelog. There is no hosted documentation site yet; the pages live in this repository.
- Write for Librelog users, developers, and agents using the CLI or local MCP server.
- Configuration lives in `docs.json`; content pages are MDX.
- `skill.md` is generated from the packaged skill in `../skills/librelog/`. Do not edit it by hand.

## Product boundaries

- Librelog is local-first and fully open source. The app needs no account, sign-in or subscription, and sends no telemetry.
- Transcription and Intelligence run on local models, on providers configured with the user's own API keys, or on a Librelog server the user connects.
- The Librelog server is optional. Document it under `server/`, with `crates/server-core` and `crates/server-protocol` as its sources of truth. Librelog Cloud is forthcoming: do not document prices or plans as final.

## Sources of truth

- Treat `apps/cli/src/cli.rs` as the CLI command contract.
- Treat `apps/cli/src/mcp.rs` as the MCP tool and resource contract.
- Treat current release automation as the source of truth for installation channels.
- Do not infer product behavior from the raw SQLite schema.

## Writing

- Use active voice and second person.
- Keep headings and sentences concise.
- Put the result before implementation detail.
- Use `Librelog` for the product and `librelog` for the executable.
- Use root-relative links between Mintlify pages.

## Accuracy boundaries

- Document only commands, options, tools, resources, and output behavior present in the source.
- Mark planned features and distribution channels as forthcoming.
- Never describe Homebrew, standalone release binaries, or package-manager installation as available until release automation publishes them.
- Document desktop-bundled CLI installation only for builds that include the CLI sidecar and installer UI.
- Never tell users or agents to read, migrate, or modify the SQLite database directly.
- Keep transcript examples bounded. CLI and MCP transcript pages default to 200 words and cap at 500 words.

## Verification

- Check `docs.json` after adding or moving a page.
- Run `pnpm exec dprint fmt 'docs/**/*' 'skills/**/*'` from the repository root.
- Run `pnpm exec dprint check 'docs/**/*' 'skills/**/*'` before submitting.
- Run `mint validate` and `mint broken-links --check-anchors --check-redirects` from `docs/`.
