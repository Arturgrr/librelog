use std::sync::Mutex;

use anlg_agent_core::{AntigravityStatus, PromptRequest, PromptTool};
use anlg_apple_foundation::FoundationModelRequest;
use anlg_llm_client::{Program, Question, Work};
use tokio::runtime::Handle;

use super::{ANTIGRAVITY, ANTIGRAVITY_DEFAULT, APPLE, APPLE_MODEL};
use crate::i18n::tr;

const ANTIGRAVITY_PATIENCE: u32 = 10 * 60_000;
const CLEANUP_PATIENCE: u32 = 30_000;
const LONGEST_OF_APPLE: u32 = 4096;

/// Whether a program can be used, and why not.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Standing {
    Ready,
    NotInstalled,
    SignedOut,
    Unavailable(Unavailable),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unavailable {
    System,
    Computer,
    TurnedOff,
    Downloading,
    Other,
}

impl Unavailable {
    pub fn text(self) -> gpui::SharedString {
        match self {
            Self::System => tr("Apple Foundation Models requires macOS 26 or later."),
            Self::Computer => tr("This Mac does not support Apple Intelligence."),
            Self::TurnedOff => tr("Turn on Apple Intelligence in System Settings."),
            Self::Downloading => tr("The Apple Intelligence model is still downloading."),
            Self::Other => tr("Apple Foundation Models is not available."),
        }
    }
}

/// The programs of this computer that have models: Antigravity and Apple's.
pub trait OnComputer: Send + Sync + 'static {
    fn standing(&self, provider: &'static str) -> Work<Standing>;
    fn models(&self, provider: &'static str) -> Work<Vec<String>>;
    /// Whether they are really there to be asked something.
    fn answers(&self) -> bool {
        false
    }
}

/// A computer without any.
pub struct NoPrograms;

impl OnComputer for NoPrograms {
    fn standing(&self, _: &'static str) -> Work<Standing> {
        Box::pin(async { Ok(Standing::NotInstalled) })
    }

    fn models(&self, _: &'static str) -> Work<Vec<String>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub struct ThisComputer;

impl OnComputer for ThisComputer {
    fn answers(&self) -> bool {
        true
    }

    fn standing(&self, provider: &'static str) -> Work<Standing> {
        Box::pin(async move {
            Ok(match provider {
                ANTIGRAVITY => match anlg_agent_core::antigravity_status().await {
                    AntigravityStatus::Ready => Standing::Ready,
                    AntigravityStatus::SignedOut => Standing::SignedOut,
                    AntigravityStatus::NotInstalled => Standing::NotInstalled,
                },
                _ => {
                    let asked = tokio::task::spawn_blocking(anlg_apple_foundation::availability);
                    let found = asked.await.map_err(|error| error.to_string())??;
                    match (&*found.status, found.reason.as_deref()) {
                        ("available", _) => Standing::Ready,
                        (_, Some("unsupported_os")) => Standing::Unavailable(Unavailable::System),
                        (_, Some("device_not_eligible")) => {
                            Standing::Unavailable(Unavailable::Computer)
                        }
                        (_, Some("apple_intelligence_not_enabled")) => {
                            Standing::Unavailable(Unavailable::TurnedOff)
                        }
                        (_, Some("model_not_ready")) => {
                            Standing::Unavailable(Unavailable::Downloading)
                        }
                        _ => Standing::Unavailable(Unavailable::Other),
                    }
                }
            })
        })
    }

    fn models(&self, provider: &'static str) -> Work<Vec<String>> {
        Box::pin(async move {
            if provider == APPLE {
                return Ok(vec![APPLE_MODEL.to_owned()]);
            }
            let mut models = vec![ANTIGRAVITY_DEFAULT.to_owned()];
            models.extend(anlg_agent_core::antigravity_models().await?);
            Ok(models)
        })
    }
}

/// Does something unless the work it watches over ended first.
struct Unless<F: FnOnce()>(Mutex<Option<F>>);

impl<F: FnOnce()> Unless<F> {
    fn new(stop: F) -> Self {
        Self(Mutex::new(Some(stop)))
    }

    fn ended(&mut self) {
        self.0.get_mut().ok().and_then(Option::take);
    }
}

impl<F: FnOnce()> Drop for Unless<F> {
    fn drop(&mut self) {
        if let Some(stop) = self.0.get_mut().ok().and_then(Option::take) {
            stop();
        }
    }
}

/// A command-line tool that answers a prompt.
pub struct Cli {
    tool: PromptTool,
    model: Option<String>,
}

impl Cli {
    /// The one that a provider and a model of the settings name.
    pub fn of(provider: &str, model: &str) -> Self {
        if provider == ANTIGRAVITY {
            let model = (model != ANTIGRAVITY_DEFAULT).then(|| model.to_owned());
            return Self {
                tool: PromptTool::Antigravity,
                model,
            };
        }
        let (tool, model) = model
            .split_once('/')
            .map_or((model, None), |(tool, model)| {
                (tool, Some(model.to_owned()))
            });
        let tool = if tool == "codex" {
            PromptTool::Codex
        } else {
            PromptTool::Claude
        };
        Self { tool, model }
    }
}

impl Program for Cli {
    fn calls_tools(&self) -> bool {
        self.tool == PromptTool::Antigravity
    }

    fn text_only(&self) -> String {
        tr("Google AI through Antigravity reads text only. Remove the attached image or choose another model.").into()
    }

    fn answer(&self, question: Question) -> Work<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let request = PromptRequest {
            provider: self.tool,
            model: self.model.clone(),
            system: question.system,
            prompt: question.prompt,
            timeout_ms: if self.tool == PromptTool::Antigravity {
                ANTIGRAVITY_PATIENCE
            } else {
                CLEANUP_PATIENCE
            },
            request_id: Some(id.clone()),
        };
        Box::pin(async move {
            // Apart, so that a stop has the time to end all that the tool started.
            let answer = tokio::spawn(anlg_agent_core::run_prompt(request));
            let mut stop = Unless::new(move || anlg_agent_core::cancel_prompt(&id));
            let answer = answer.await;
            stop.ended();
            answer.map_err(|error| error.to_string())?
        })
    }
}

/// The model of macOS.
pub struct Apple;

impl Program for Apple {
    fn calls_tools(&self) -> bool {
        false
    }

    fn text_only(&self) -> String {
        tr("The Apple Foundation Models experiment currently supports text only.").into()
    }

    fn answer(&self, question: Question) -> Work<String> {
        let id = uuid::Uuid::new_v4().to_string();
        let request = FoundationModelRequest {
            request_id: id.clone(),
            instructions: question.system,
            prompt: question.prompt,
            maximum_response_tokens: question.max_tokens.map(|most| most.min(LONGEST_OF_APPLE)),
            temperature: question.temperature,
            use_greedy_sampling: question.temperature == Some(0.),
        };
        Box::pin(async move {
            anlg_apple_foundation::begin(id.clone()).await?;
            let answer = tokio::spawn(anlg_apple_foundation::generate(request));
            let runtime = Handle::current();
            let mut stop = Unless::new(move || {
                runtime.spawn(anlg_apple_foundation::cancel(id));
            });
            let answer = answer.await;
            stop.ended();
            Ok(answer.map_err(|error| error.to_string())??.text)
        })
    }
}
