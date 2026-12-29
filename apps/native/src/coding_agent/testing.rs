use std::{
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
};

use super::{CodingAgent, Events, OpenTerminal, Outside, Terminals};

/// A script in the place of every agent.
pub struct FakeAgents {
    pub installed: Vec<CodingAgent>,
    program: PathBuf,
    files: PathBuf,
}

impl FakeAgents {
    pub fn new(folder: &Path, script: &str) -> Self {
        let program = folder.join("agent");
        std::fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            installed: vec![CodingAgent::ClaudeCode, CodingAgent::Codex],
            program,
            files: folder.join("files"),
        }
    }
}

impl Outside for FakeAgents {
    fn installed(&self) -> Vec<CodingAgent> {
        self.installed.clone()
    }

    fn open(
        &self,
        terminals: &Terminals,
        request: OpenTerminal,
        events: Events,
    ) -> Result<(), String> {
        terminals.open_program(&self.program, request, &self.files, events)
    }
}
