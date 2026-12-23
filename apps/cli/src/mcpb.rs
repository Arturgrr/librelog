//! `librelog mcp --bundle`: an MCP bundle (.mcpb) that clients such as Claude
//! Desktop install with a click. It holds no copy of the CLI, which would
//! fall behind the app's database: a small launcher starts the one installed.
//! Format: https://github.com/modelcontextprotocol/mcpb/blob/main/MANIFEST.md

use std::io::Write;
use std::path::Path;

use crate::{Error, Result};

const LAUNCHER: &str = r#"const { spawn } = require("node:child_process");

const command = process.env.LIBRELOG_CLI || "librelog";
const child = spawn(command, ["mcp", "--choose-access"], {
  stdio: "inherit",
  windowsHide: true,
});
child.on("error", (error) => {
  console.error(`Could not start ${command}: ${error.message}. Install the CLI in Librelog, in Settings > Agents and integrations.`);
  process.exit(1);
});
child.on("exit", (code) => process.exit(code ?? 1));
for (const signal of ["SIGINT", "SIGTERM"]) {
  process.on(signal, () => child.kill(signal));
}
"#;

fn manifest(cli: &str) -> serde_json::Value {
    serde_json::json!({
        "manifest_version": "0.3",
        "name": "librelog",
        "display_name": "Librelog",
        "version": crate::VERSION,
        "description": "Meetings, notes and screen annotations from Librelog on this computer.",
        "author": { "name": "Librelog", "url": "https://github.com/Arturgrr/librelog" },
        "repository": { "type": "git", "url": "https://github.com/Arturgrr/librelog" },
        "license": "AGPL-3.0-or-later",
        "server": {
            "type": "node",
            "entry_point": "server/index.js",
            "mcp_config": {
                "command": "node",
                "args": ["${__dirname}/server/index.js"],
                "env": { "LIBRELOG_CLI": "${user_config.cli}" },
            },
        },
        "user_config": {
            "cli": {
                "type": "string",
                "title": "Librelog CLI",
                "description": "The librelog command this app installed.",
                "default": cli,
                "required": true,
            },
        },
        "tools_generated": true,
    })
}

pub fn write(out: &Path, cli: &Path) -> Result<()> {
    let failed = |error: String| Error::operation("write the MCP bundle", error);
    let manifest = serde_json::to_vec_pretty(&manifest(&cli.to_string_lossy()))
        .map_err(|error| failed(error.to_string()))?;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, contents) in [
        ("manifest.json", manifest.as_slice()),
        ("server/index.js", LAUNCHER.as_bytes()),
    ] {
        zip.start_file(name, options)
            .map_err(|error| failed(error.to_string()))?;
        zip.write_all(contents)
            .map_err(|error| failed(error.to_string()))?;
    }
    let bytes = zip
        .finish()
        .map_err(|error| failed(error.to_string()))?
        .into_inner();
    std::fs::write(out, bytes).map_err(|error| failed(format!("{}: {error}", out.display())))
}
