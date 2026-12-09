//! Sentence embeddings computed on this computer, for search by meaning.
//! The model is downloaded on demand; nothing here fetches it.

mod tokenizer;

use std::path::{Path, PathBuf};

use anlg_onnx::ort::{session::Session, value::Tensor};

pub use tokenizer::Tokenizer;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Tokenizer(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Onnx(#[from] anlg_onnx::Error),
    #[error(transparent)]
    Ort(#[from] anlg_onnx::ort::Error),
    #[error("the embedding model returned an unexpected shape")]
    Shape,
}

pub type Result<T> = std::result::Result<T, Error>;

pub struct ModelFile {
    pub name: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size_bytes: u64,
}

pub struct ModelSpec {
    /// Names the model's folder and the vectors it made.
    pub id: &'static str,
    pub display_name: &'static str,
    pub files: &'static [ModelFile],
    pub dimensions: usize,
    pub max_tokens: usize,
    pub query_prefix: &'static str,
    pub passage_prefix: &'static str,
}

impl ModelSpec {
    pub fn dir(&self, models_base: &Path) -> PathBuf {
        models_base.join(self.id)
    }

    pub fn size_bytes(&self) -> u64 {
        self.files.iter().map(|file| file.size_bytes).sum()
    }

    /// Every file is in place at its full size; the downloader verified its
    /// checksum before moving it there.
    pub fn is_downloaded(&self, models_base: &Path) -> bool {
        let dir = self.dir(models_base);
        self.files.iter().all(|file| {
            std::fs::metadata(dir.join(file.name))
                .is_ok_and(|meta| meta.is_file() && meta.len() == file.size_bytes)
        })
    }
}

macro_rules! e5_url {
    ($path:literal) => {
        concat!(
            "https://huggingface.co/Xenova/multilingual-e5-small/resolve/761b726dd34fb83930e26aab4e9ac3899aa1fa78",
            $path
        )
    };
}

/// multilingual-e5-small (MIT, Microsoft), quantized to 8 bits: about 100
/// languages, Portuguese and English among them, in 384 dimensions.
pub const MULTILINGUAL_E5_SMALL: ModelSpec = ModelSpec {
    id: "multilingual-e5-small-int8",
    display_name: "Multilingual E5 Small",
    files: &[
        ModelFile {
            name: "model.onnx",
            url: e5_url!("/onnx/model_quantized.onnx"),
            sha256: "f80102d3f2a1229f387d3c81909990d8945513e347b0eab049f7de3c6f98c193",
            size_bytes: 118_308_185,
        },
        ModelFile {
            name: "tokenizer.json",
            url: e5_url!("/tokenizer.json"),
            sha256: "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39",
            size_bytes: 17_082_730,
        },
    ],
    dimensions: 384,
    max_tokens: 512,
    query_prefix: "query: ",
    passage_prefix: "passage: ",
};

const BATCH_SIZE: usize = 8;

pub struct Embedder {
    session: Session,
    tokenizer: Tokenizer,
    spec: &'static ModelSpec,
}

impl Embedder {
    pub fn load(spec: &'static ModelSpec, models_base: &Path) -> Result<Self> {
        let dir = spec.dir(models_base);
        let tokenizer = Tokenizer::from_file(&dir.join("tokenizer.json"))?;
        let session = anlg_onnx::load_model_from_path(dir.join("model.onnx"))?;
        Ok(Self {
            session,
            tokenizer,
            spec,
        })
    }

    pub fn spec(&self) -> &'static ModelSpec {
        self.spec
    }

    pub fn embed_query(&mut self, query: &str) -> Result<Vec<f32>> {
        let input = format!("{}{query}", self.spec.query_prefix);
        self.embed(&[input])?.pop().ok_or(Error::Shape)
    }

    pub fn embed_passages(&mut self, passages: &[String]) -> Result<Vec<Vec<f32>>> {
        let inputs = passages
            .iter()
            .map(|passage| format!("{}{passage}", self.spec.passage_prefix))
            .collect::<Vec<_>>();
        self.embed(&inputs)
    }

    fn embed(&mut self, inputs: &[String]) -> Result<Vec<Vec<f32>>> {
        let mut vectors = Vec::with_capacity(inputs.len());
        for batch in inputs.chunks(BATCH_SIZE) {
            let encoded = batch
                .iter()
                .map(|input| self.tokenizer.encode(input, self.spec.max_tokens))
                .collect::<Vec<_>>();
            let (ids, mask, width) = pad(&encoded);
            let shape = vec![encoded.len(), width];
            let token_types = vec![0i64; ids.len()];
            let outputs = self.session.run(vec![
                (
                    "input_ids",
                    Tensor::from_array((shape.clone(), ids))?.into_dyn(),
                ),
                (
                    "attention_mask",
                    Tensor::from_array((shape.clone(), mask.clone()))?.into_dyn(),
                ),
                (
                    "token_type_ids",
                    Tensor::from_array((shape, token_types))?.into_dyn(),
                ),
            ])?;
            let (out_shape, hidden) = outputs[0].try_extract_tensor::<f32>()?;
            if out_shape.len() != 3
                || out_shape[0] as usize != encoded.len()
                || out_shape[1] as usize != width
                || out_shape[2] as usize != self.spec.dimensions
            {
                return Err(Error::Shape);
            }
            vectors.extend(mean_pool(hidden, &mask, width, self.spec.dimensions));
        }
        Ok(vectors)
    }
}

fn pad(encoded: &[Vec<i64>]) -> (Vec<i64>, Vec<i64>, usize) {
    let width = encoded.iter().map(Vec::len).max().unwrap_or(0);
    let mut ids = Vec::with_capacity(encoded.len() * width);
    let mut mask = Vec::with_capacity(encoded.len() * width);
    for tokens in encoded {
        ids.extend(tokens);
        ids.extend(std::iter::repeat_n(tokenizer::PAD_ID, width - tokens.len()));
        mask.extend(std::iter::repeat_n(1i64, tokens.len()));
        mask.extend(std::iter::repeat_n(0i64, width - tokens.len()));
    }
    (ids, mask, width)
}

/// Averages each row's unmasked token states, then scales to unit length so
/// a dot product is the cosine similarity.
fn mean_pool(hidden: &[f32], mask: &[i64], width: usize, dimensions: usize) -> Vec<Vec<f32>> {
    mask.chunks(width)
        .enumerate()
        .map(|(row, row_mask)| {
            let mut sum = vec![0f32; dimensions];
            let mut count = 0f32;
            for (token, &keep) in row_mask.iter().enumerate() {
                if keep == 0 {
                    continue;
                }
                let offset = (row * width + token) * dimensions;
                for (total, value) in sum.iter_mut().zip(&hidden[offset..offset + dimensions]) {
                    *total += value;
                }
                count += 1.0;
            }
            for value in &mut sum {
                *value /= count.max(1.0);
            }
            normalize(&mut sum);
            sum
        })
        .collect()
}

pub fn normalize(vector: &mut [f32]) {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if norm > 0.0 {
        for value in vector {
            *value /= norm;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mean_pooling_ignores_padding_and_returns_unit_vectors() {
        // Two rows of width 3 in 2 dimensions; the second row's last token is
        // padding with a large value that must not count.
        let hidden = [
            1.0, 0.0, 3.0, 0.0, 2.0, 0.0, 0.0, 1.0, 0.0, 3.0, 100.0, 100.0,
        ];
        let mask = [1, 1, 1, 1, 1, 0];
        let pooled = mean_pool(&hidden, &mask, 3, 2);
        assert_eq!(pooled[0], vec![1.0, 0.0]);
        assert_eq!(pooled[1], vec![0.0, 1.0]);
    }
}
