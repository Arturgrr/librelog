//! Whether the models chosen in the setup can be used yet.

use anlg_local_llm::Fit;
use anlg_local_stt_engine::LocalModel;
use gpui::{App, SharedString};

use crate::{
    i18n::{fill, tr},
    models::{For, Model, TextEntry, models},
    providers::{
        Kind, Setup, Writes, chosen_model, provider, providers, speech_of, text_model_name, text_of,
    },
    views::settings::ai::speech_name,
};

/// The last hundredth is of unpacking and loading, which tell nothing.
const PREPARING_FROM: u8 = 99;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Ready,
    /// With how much of it is here, in hundredths.
    Installing(u8),
    Checking,
    Broken(SharedString),
}

/// The model that was chosen, and the provider that has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    model: SharedString,
    provider: SharedString,
    pub state: State,
}

impl Chosen {
    pub fn name(&self) -> String {
        if self.model == self.provider {
            self.model.to_string()
        } else {
            format!("{} · {}", self.model, self.provider)
        }
    }

    pub fn may_go_on(&self) -> bool {
        matches!(self.state, State::Ready | State::Installing(_))
    }

    pub fn says(&self) -> SharedString {
        match &self.state {
            State::Ready => tr("ready"),
            State::Installing(0) => tr("starting download…"),
            State::Installing(done) => {
                fill(tr("installing {percent}"), "percent", &format!("{done}%"))
            }
            State::Checking => tr("Checking the connection…"),
            State::Broken(why) => why.clone(),
        }
    }
}

fn provider_name(kind: Kind, id: &str) -> SharedString {
    provider(kind, id).map_or_else(|| id.to_owned().into(), |provider| provider.name.into())
}

/// The model that is downloaded to be the one of the notes.
fn awaited(kind: Kind, cx: &App) -> Option<(Model, u8)> {
    let models = models(cx);
    let models = models.read(cx);
    let catalog = models.catalog();
    let all: Vec<Model> = match kind {
        Kind::Speech => (catalog.speech.iter())
            .map(|entry| Model::Speech(entry.info.key.clone()))
            .collect(),
        Kind::Text => (catalog.text.iter())
            .map(|entry| Model::Text(entry.info.id))
            .collect(),
    };
    all.into_iter()
        .filter(|model| models.is_wanted(model, For::Notes))
        .find_map(|model| models.progress(&model).map(|done| (model, done)))
}

pub fn chosen(kind: Kind, cx: &mut App) -> Option<Chosen> {
    if let Some((model, done)) = awaited(kind, cx) {
        return Some(Chosen {
            model: models(cx).read(cx).display_name(&model),
            provider: provider_name(kind, model.names().0),
            state: State::Installing(done),
        });
    }
    let all = providers(cx);
    let settings = all.read(cx).settings(cx);
    let (id, model) = match kind {
        Kind::Speech => speech_of(&settings, For::Notes).0,
        Kind::Text => text_of(&settings, Writes::Notes).0,
    }?;
    let known = provider(kind, &id)?;
    let name = match kind {
        Kind::Speech => speech_name(&settings, &id, &model, models(cx).read(cx)),
        Kind::Text => text_model_name(&model).into(),
    };
    all.update(cx, |all, cx| all.look(kind, known, cx));
    let state = match all.read(cx).setup(kind, known) {
        Setup::Ready | Setup::Unsure => on_this_computer(kind, &id, &model, cx),
        Setup::Checking => State::Checking,
        Setup::Rejected => State::Broken(tr("The key was rejected. Check it above.")),
        Setup::Stopped => State::Broken(tr("Server stopped")),
        Setup::Missing { .. } => {
            State::Broken(tr("Finish the connection above to use these models."))
        }
    };
    Some(Chosen {
        model: name,
        provider: provider_name(kind, &id),
        state,
    })
}

/// Whether a model that runs here is still here.
fn on_this_computer(kind: Kind, provider: &str, model: &str, cx: &App) -> State {
    let Some(local) = local_model(kind, provider, model) else {
        return State::Ready;
    };
    let models = models(cx);
    let models = models.read(cx);
    if !models.loaded() {
        State::Checking
    } else if models.is_here(&local) {
        State::Ready
    } else {
        State::Broken(tr("Download stopped"))
    }
}

fn local_model(kind: Kind, provider: &str, model: &str) -> Option<Model> {
    match kind {
        Kind::Speech if ["gguf", "soniqo"].contains(&provider) => {
            serde_json::from_value::<LocalModel>(model.into())
                .ok()
                .map(Model::Speech)
        }
        Kind::Text if provider == "builtin" => {
            serde_json::from_value(model.into()).ok().map(Model::Text)
        }
        _ => None,
    }
}

/// A chosen speech model of this computer that isn't here yet.
pub struct Install {
    pub model: Model,
    pub name: SharedString,
    pub provider: SharedString,
    pub size: Option<u64>,
    pub state: InstallState,
}

pub enum InstallState {
    Queued,
    Downloading(u8),
    Preparing(u8),
    Failed(SharedString),
    Stopped,
}

impl InstallState {
    pub fn done(&self) -> u8 {
        match self {
            Self::Downloading(done) | Self::Preparing(done) => *done,
            _ => 0,
        }
    }

    pub fn says(&self) -> SharedString {
        match self {
            Self::Queued => tr("Queued"),
            Self::Downloading(_) => tr("Downloading"),
            Self::Preparing(_) => tr("Preparing…"),
            Self::Failed(_) => tr("Couldn’t install"),
            Self::Stopped => tr("Download stopped"),
        }
    }
}

pub fn install(cx: &mut App) -> Option<Install> {
    let settings = providers(cx).read(cx).settings(cx);
    let model = awaited(Kind::Speech, cx)
        .map(|(model, _)| model)
        .or_else(|| {
            let (provider, model) = chosen_model(&settings, "current_stt")?;
            local_model(Kind::Speech, &provider, &model)
        })?;
    let models = models(cx);
    let models = models.read(cx);
    if !models.loaded() || models.is_here(&model) {
        return None;
    }
    let state = match (models.progress(&model), models.failure(&model)) {
        (Some(0), _) => InstallState::Queued,
        (Some(done), _) if done >= PREPARING_FROM => InstallState::Preparing(done),
        (Some(done), _) => InstallState::Downloading(done),
        (None, Some(why)) => InstallState::Failed(why.clone()),
        (None, None) => InstallState::Stopped,
    };
    let Model::Speech(speech) = &model else {
        return None;
    };
    let catalog = models.catalog();
    let entry = catalog.speech.iter().find(|it| it.info.key == *speech);
    Some(Install {
        name: models.display_name(&model),
        provider: provider_name(Kind::Speech, model.names().0),
        size: entry.and_then(|entry| entry.info.size_bytes),
        state,
        model,
    })
}

/// The model of this computer to offer to who has none that writes.
pub fn offered(cx: &App) -> Option<TextEntry> {
    let catalog = models(cx).read(cx).catalog();
    let runs = catalog.text_runtime.as_ref().is_some_and(|it| it.available);
    let usual =
        |entry: &&TextEntry| entry.info.default && entry.info.admission.fit != Fit::TooLarge;
    let mut all = catalog.text.iter();
    let entry = all
        .find(usual)
        .or_else(|| catalog.text.iter().find(|entry| entry.info.best))?;
    (runs && !entry.info.downloaded).then(|| entry.clone())
}
