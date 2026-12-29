use std::{path::PathBuf, sync::LazyLock};

use anlg_agent_setup::{
    cli::{BundledCli, EmbeddedCliStatus, command_name_from_identifier, find_binary},
    skills::{self, SkillAgent, SkillAgentStatus},
};
use anlg_local_api::transcription_api::token::SECRET_SCOPE;
use anlg_secure_store::Secret;

use crate::launch::APP_ID;

/// The computer around the servers: its keyring, the command-line tool and the agents
/// that are installed. Each may take a while.
pub trait Outside: Send + Sync {
    fn read_secret(&self, key: &str) -> Result<Option<String>, String>;
    fn write_secret(&self, key: &str, value: &str) -> Result<(), String>;
    /// The command-line tool of this copy of the app.
    fn cli_binary(&self) -> Option<PathBuf>;
    fn cli(&self) -> EmbeddedCliStatus;
    fn install_cli(&self) -> Result<EmbeddedCliStatus, String>;
    /// Installs it when it isn't there or is of another version.
    fn keep_cli(&self);
    fn skills(&self) -> Result<Vec<SkillAgentStatus>, String>;
    fn install_skill(&self, agent: SkillAgent) -> Result<SkillAgentStatus, String>;
}

pub struct ThisComputer;

static CLI: LazyLock<BundledCli> = LazyLock::new(|| {
    let sources = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../desktop/src-tauri/resources");
    BundledCli {
        command_name: command_name_from_identifier(APP_ID),
        app_version: env!("CARGO_PKG_VERSION").into(),
        binary: find_binary(&[sources.join("cli")]),
        unavailable: None,
    }
});

impl Outside for ThisComputer {
    fn read_secret(&self, key: &str) -> Result<Option<String>, String> {
        Secret::new(APP_ID, SECRET_SCOPE, key)?.read()
    }

    fn write_secret(&self, key: &str, value: &str) -> Result<(), String> {
        Secret::new(APP_ID, SECRET_SCOPE, key)?.write(value)
    }

    fn cli_binary(&self) -> Option<PathBuf> {
        CLI.binary.clone()
    }

    fn cli(&self) -> EmbeddedCliStatus {
        CLI.check()
    }

    fn install_cli(&self) -> Result<EmbeddedCliStatus, String> {
        CLI.install()
    }

    fn keep_cli(&self) {
        CLI.install_when_missing();
    }

    fn skills(&self) -> Result<Vec<SkillAgentStatus>, String> {
        skills::list()
    }

    fn install_skill(&self, agent: SkillAgent) -> Result<SkillAgentStatus, String> {
        skills::install(agent)
    }
}
