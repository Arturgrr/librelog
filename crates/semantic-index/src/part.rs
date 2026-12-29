use std::path::{Path, PathBuf};

use anlg_model_downloader::{DownloadableModel, Error};
use anlg_text_embedding::{ModelFile, ModelSpec};

/// One file of the model, downloaded on its own.
#[derive(Clone, Copy)]
pub(crate) struct ModelPart {
    model: &'static ModelSpec,
    pub(crate) index: usize,
}

impl ModelPart {
    pub(crate) fn all(model: &'static ModelSpec) -> impl Iterator<Item = Self> {
        (0..model.files.len()).map(move |index| Self { model, index })
    }

    pub(crate) fn file(self) -> &'static ModelFile {
        &self.model.files[self.index]
    }
}

impl DownloadableModel for ModelPart {
    fn download_key(&self) -> String {
        format!("semantic:{}/{}", self.model.id, self.file().name)
    }

    fn download_url(&self) -> Option<String> {
        Some(self.file().url.to_string())
    }

    fn download_sha256(&self) -> Option<String> {
        Some(self.file().sha256.to_string())
    }

    fn download_size(&self) -> Option<u64> {
        Some(self.file().size_bytes)
    }

    fn download_destination(&self, models_base: &Path) -> PathBuf {
        self.model.dir(models_base).join(self.file().name)
    }

    fn is_downloaded(&self, models_base: &Path) -> Result<bool, Error> {
        Ok(std::fs::metadata(self.download_destination(models_base))
            .is_ok_and(|meta| meta.is_file() && meta.len() == self.file().size_bytes))
    }

    fn finalize_download(&self, _: &Path, _: &Path) -> Result<(), Error> {
        Ok(())
    }

    fn delete_downloaded(&self, models_base: &Path) -> Result<(), Error> {
        std::fs::remove_file(self.download_destination(models_base))
            .map_err(|error| Error::DeleteFailed(error.to_string()))
    }
}
