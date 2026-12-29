use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use anlg_agent_setup::{
    cli::{EmbeddedCliState, EmbeddedCliStatus},
    skills::{SkillAgent, SkillAgentStatus},
};

use super::Outside;

/// What a made up computer has.
#[derive(Default)]
pub struct Computer {
    pub secrets: HashMap<String, String>,
    pub cli: Option<PathBuf>,
    pub cli_installed: bool,
    /// The agents that are used here, and whether they have the skill.
    pub skills: Vec<(SkillAgent, bool)>,
    /// The ones that are not.
    pub missing: Vec<SkillAgent>,
}

/// A computer that touches nothing of the one it runs on.
#[derive(Clone, Default)]
pub struct FakeOutside(Arc<Mutex<Computer>>);

impl FakeOutside {
    pub fn computer(&self) -> MutexGuard<'_, Computer> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn skill((agent, installed): (SkillAgent, bool)) -> SkillAgentStatus {
    let (name, folder) = match agent {
        SkillAgent::ClaudeCode => ("Claude Code", ".claude"),
        SkillAgent::Codex => ("Codex", ".codex"),
        SkillAgent::Cursor => ("Cursor", ".cursor"),
        SkillAgent::Opencode => ("OpenCode", ".config/opencode"),
    };
    SkillAgentStatus {
        agent,
        display_name: name.into(),
        detected: true,
        installed,
        skill_path: format!("/home/ana/{folder}/skills/librelog"),
    }
}

impl Outside for FakeOutside {
    fn read_secret(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.computer().secrets.get(key).cloned())
    }

    fn write_secret(&self, key: &str, value: &str) -> Result<(), String> {
        self.computer().secrets.insert(key.into(), value.into());
        Ok(())
    }

    fn cli_binary(&self) -> Option<PathBuf> {
        self.computer().cli.clone()
    }

    fn cli(&self) -> EmbeddedCliStatus {
        let installed = self.computer().cli_installed;
        EmbeddedCliStatus {
            supported: true,
            command_name: "librelog-native-cli".into(),
            install_path: "/home/ana/.local/bin/librelog-native-cli".into(),
            state: if installed {
                EmbeddedCliState::Installed
            } else {
                EmbeddedCliState::Missing
            },
            details: None,
        }
    }

    fn install_cli(&self) -> Result<EmbeddedCliStatus, String> {
        self.computer().cli_installed = true;
        Ok(self.cli())
    }

    fn keep_cli(&self) {}

    fn skills(&self) -> Result<Vec<SkillAgentStatus>, String> {
        let computer = self.computer();
        let missing = computer.missing.iter().map(|agent| SkillAgentStatus {
            detected: false,
            ..skill((*agent, false))
        });
        let here = computer.skills.iter().copied().map(skill);
        Ok(here.chain(missing).collect())
    }

    fn install_skill(&self, agent: SkillAgent) -> Result<SkillAgentStatus, String> {
        for (other, installed) in &mut self.computer().skills {
            *installed |= *other == agent;
        }
        Ok(skill((agent, true)))
    }
}
