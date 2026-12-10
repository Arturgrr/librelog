//! The SentencePiece Unigram tokenizer of XLM-RoBERTa models, read from a
//! Hugging Face `tokenizer.json`. NFKC stands in for the file's precompiled
//! character map, which differs only on rare characters.

use std::collections::HashMap;
use std::path::Path;

use serde::Deserialize;
use unicode_normalization::UnicodeNormalization;

use crate::{Error, Result};

const SPACE: char = '\u{2581}';
/// What Hugging Face's Unigram model subtracts from the lowest piece score
/// for a character no piece covers.
const UNK_PENALTY: f64 = 10.0;

pub(crate) const BOS_ID: i64 = 0;
pub(crate) const PAD_ID: i64 = 1;
pub(crate) const EOS_ID: i64 = 2;

#[derive(Deserialize)]
struct TokenizerFile {
    model: UnigramFile,
}

#[derive(Deserialize)]
struct UnigramFile {
    #[serde(rename = "type")]
    kind: String,
    unk_id: usize,
    vocab: Vec<(String, f64)>,
}

pub struct Tokenizer {
    pieces: HashMap<String, (i64, f64)>,
    unk_id: i64,
    unk_score: f64,
    max_piece_chars: usize,
}

impl Tokenizer {
    pub fn from_file(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path)?;
        Self::from_json(&bytes)
    }

    pub fn from_json(bytes: &[u8]) -> Result<Self> {
        let file: TokenizerFile = serde_json::from_slice(bytes)
            .map_err(|error| Error::Tokenizer(format!("unreadable tokenizer: {error}")))?;
        if file.model.kind != "Unigram" {
            return Err(Error::Tokenizer(format!(
                "unsupported tokenizer model {}",
                file.model.kind
            )));
        }
        let min_score = file
            .model
            .vocab
            .iter()
            .map(|(_, score)| *score)
            .fold(f64::INFINITY, f64::min);
        let max_piece_chars = file
            .model
            .vocab
            .iter()
            .map(|(piece, _)| piece.chars().count())
            .max()
            .unwrap_or(1);
        let pieces = file
            .model
            .vocab
            .into_iter()
            .enumerate()
            .map(|(id, (piece, score))| (piece, (id as i64, score)))
            .collect();
        Ok(Self {
            pieces,
            unk_id: file.model.unk_id as i64,
            unk_score: min_score - UNK_PENALTY,
            max_piece_chars,
        })
    }

    /// Token ids between `<s>` and `</s>`, cut to `max_tokens` in all.
    pub fn encode(&self, text: &str, max_tokens: usize) -> Vec<i64> {
        let mut ids = vec![BOS_ID];
        let budget = max_tokens.saturating_sub(1);
        'words: for word in pre_tokenize(&normalize(text)) {
            for id in self.encode_word(&word) {
                if ids.len() >= budget {
                    break 'words;
                }
                ids.push(id);
            }
        }
        ids.push(EOS_ID);
        ids
    }

    /// Viterbi over the pieces that spell `word`, fusing unknown characters
    /// into one unknown token.
    fn encode_word(&self, word: &str) -> Vec<i64> {
        let bounds = word
            .char_indices()
            .map(|(index, _)| index)
            .chain([word.len()])
            .collect::<Vec<_>>();
        let chars = bounds.len() - 1;
        // best[i]: score of the best split of the first i chars, the start of
        // its last piece and that piece's id.
        let mut best: Vec<Option<(f64, usize, i64)>> = vec![None; chars + 1];
        best[0] = Some((0.0, 0, self.unk_id));
        for start in 0..chars {
            let Some((base, _, _)) = best[start] else {
                continue;
            };
            let mut single = false;
            for len in 1..=self.max_piece_chars.min(chars - start) {
                let end = start + len;
                let Some(&(id, score)) = self.pieces.get(&word[bounds[start]..bounds[end]]) else {
                    continue;
                };
                single |= len == 1;
                let total = base + score;
                if best[end].is_none_or(|(current, _, _)| total > current) {
                    best[end] = Some((total, start, id));
                }
            }
            if !single {
                let total = base + self.unk_score;
                if best[start + 1].is_none_or(|(current, _, _)| total > current) {
                    best[start + 1] = Some((total, start, self.unk_id));
                }
            }
        }

        let mut ids = Vec::new();
        let mut end = chars;
        while end > 0 {
            let Some((_, start, id)) = best[end] else {
                break;
            };
            if !(id == self.unk_id && ids.last() == Some(&self.unk_id)) {
                ids.push(id);
            }
            end = start;
        }
        ids.reverse();
        ids
    }
}

fn normalize(text: &str) -> String {
    let mut normalized = String::with_capacity(text.len());
    let mut space = false;
    for c in text.trim().nfkc() {
        if c.is_whitespace() {
            if !space {
                normalized.push(' ');
            }
            space = true;
        } else if !c.is_control() {
            normalized.push(c);
            space = false;
        }
    }
    normalized
}

/// Metaspace: every word starts with `▁`, the first one included.
fn pre_tokenize(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    for word in text.split(' ').filter(|word| !word.is_empty()) {
        let mut piece = String::with_capacity(word.len() + SPACE.len_utf8());
        piece.push(SPACE);
        piece.push_str(word);
        words.push(piece);
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokenizer() -> Tokenizer {
        let vocab = [
            ("<s>", 0.0),
            ("<pad>", 0.0),
            ("</s>", 0.0),
            ("<unk>", 0.0),
            ("\u{2581}", -3.0),
            ("\u{2581}reun", -6.0),
            ("ião", -6.0),
            ("\u{2581}reunião", -8.0),
            ("\u{2581}de", -4.0),
            ("\u{2581}plan", -5.0),
            ("ning", -5.0),
            ("\u{2581}planning", -12.0),
            ("a", -7.0),
        ];
        let json = serde_json::json!({
            "model": {
                "type": "Unigram",
                "unk_id": 3,
                "vocab": vocab,
            }
        });
        Tokenizer::from_json(json.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn picks_the_most_likely_split_and_fuses_unknown_characters() {
        let tokenizer = tokenizer();
        // "▁reunião" (-8) beats "▁reun" + "ião" (-12); "▁plan" + "ning"
        // (-10) beats "▁planning" (-12); "xyz" is unknown and becomes one
        // token after the bare "▁".
        assert_eq!(
            tokenizer.encode("  reunião\n de   planning xyz", 64),
            vec![0, 7, 8, 9, 10, 4, 3, 2]
        );
        assert_eq!(tokenizer.encode("reunião de planning", 4), vec![0, 7, 8, 2]);
    }
}
