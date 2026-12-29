//! A model that takes two texts for alike when they share words of a small
//! list, whatever the language.

use std::{path::Path, sync::Arc};

use anlg_db_core::Db;
use anlg_semantic_index::{Config, Embed, ModelFile, ModelSpec, SemanticIndex};
use futures::channel::mpsc::unbounded;

use super::{Engine, Teller};

/// Words of one meaning are in one line.
const ALIKE: &[&[&str]] = &[
    &["budget", "money", "orçamento", "dinheiro", "custos"],
    &["launch", "release", "lançamento", "anúncio", "estreia"],
    &["kitchen", "cozinha", "reforma"],
];
const FILE: &[u8] = b"a made up model";

struct Fake;

impl Fake {
    fn vector(text: &str) -> Vec<f32> {
        let text = text.to_lowercase();
        let has = |words: &&[&str]| words.iter().any(|word| text.contains(word));
        let mut vector: Vec<f32> = ALIKE
            .iter()
            .map(|it| f32::from(u8::from(has(it))))
            .collect();
        // What has none of them is alike to nothing else.
        vector.push(if vector.contains(&1.) { 0. } else { 1. });
        let length = vector.iter().map(|it| it * it).sum::<f32>().sqrt();
        vector.iter().map(|it| it / length).collect()
    }
}

impl Embed for Fake {
    fn query(&mut self, text: &str) -> Result<Vec<f32>, String> {
        Ok(Self::vector(text))
    }

    fn passages(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        Ok(texts.iter().map(|text| Self::vector(text)).collect())
    }
}

/// The made-up model, to download from a server that has `file`.
pub fn engine(address: &str, sha256: &str) -> Engine {
    let files = vec![ModelFile {
        name: "model.onnx",
        url: Box::leak(format!("{address}/model.onnx").into_boxed_str()),
        sha256: Box::leak(sha256.to_owned().into_boxed_str()),
        size_bytes: FILE.len() as u64,
    }];
    Engine {
        model: Box::leak(Box::new(ModelSpec {
            id: "made-up",
            display_name: "Made Up",
            files: files.leak(),
            dimensions: ALIKE.len() + 1,
            max_tokens: 512,
            query_prefix: "",
            passage_prefix: "",
        })),
        load: Arc::new(|_, _| Ok(Box::new(Fake))),
        shared: Vec::new(),
    }
}

pub fn file() -> Vec<u8> {
    FILE.to_vec()
}

/// Puts the model in the folder of a profile.
pub fn put_model(profile: &Path) {
    let folder = profile.join("models/made-up");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("model.onnx"), FILE).unwrap();
}

impl Engine {
    /// An index that tells nobody.
    pub fn index(self, db: Arc<Db>, profile: &Path) -> SemanticIndex {
        let config = Config {
            db,
            models_base: profile.join("models"),
            shared_models_bases: self.shared,
            model: self.model,
            load: self.load,
        };
        SemanticIndex::new(config, Arc::new(Teller(unbounded().0)))
    }
}
