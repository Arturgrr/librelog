//! Where file bytes live: a folder on disk or an S3-compatible bucket.

use std::ops::Range;
use std::sync::Arc;

use bytes::Bytes;
use futures_util::{StreamExt, TryStreamExt, stream::BoxStream};
use object_store::{ObjectStore, PutPayload, path::Path};

#[derive(Clone)]
pub struct Blobs {
    store: Arc<dyn ObjectStore>,
}

pub struct S3Config {
    pub bucket: String,
    pub region: Option<String>,
    pub endpoint: Option<String>,
    pub access_key_id: Option<String>,
    pub secret_access_key: Option<String>,
}

impl Blobs {
    pub fn local(dir: &std::path::Path) -> Result<Self, object_store::Error> {
        std::fs::create_dir_all(dir).map_err(|source| object_store::Error::Generic {
            store: "local",
            source: Box::new(source),
        })?;
        Ok(Self {
            store: Arc::new(object_store::local::LocalFileSystem::new_with_prefix(dir)?),
        })
    }

    pub fn s3(config: S3Config) -> Result<Self, object_store::Error> {
        let mut builder =
            object_store::aws::AmazonS3Builder::from_env().with_bucket_name(config.bucket);
        if let Some(region) = config.region {
            builder = builder.with_region(region);
        }
        if let Some(endpoint) = config.endpoint {
            builder = builder
                .with_endpoint(&endpoint)
                .with_allow_http(endpoint.starts_with("http://"))
                .with_virtual_hosted_style_request(false);
        }
        if let (Some(key), Some(secret)) = (config.access_key_id, config.secret_access_key) {
            builder = builder
                .with_access_key_id(key)
                .with_secret_access_key(secret);
        }
        Ok(Self {
            store: Arc::new(builder.build()?),
        })
    }

    pub fn memory() -> Self {
        Self {
            store: Arc::new(object_store::memory::InMemory::new()),
        }
    }

    pub async fn put(&self, key: &str, bytes: Bytes) -> Result<(), object_store::Error> {
        self.store
            .put(&Path::from(key), PutPayload::from_bytes(bytes))
            .await?;
        Ok(())
    }

    pub async fn put_file(
        &self,
        key: &str,
        file: &std::path::Path,
    ) -> Result<i64, object_store::Error> {
        let bytes = tokio::fs::read(file)
            .await
            .map_err(|source| object_store::Error::Generic {
                store: "local",
                source: Box::new(source),
            })?;
        let len = bytes.len() as i64;
        self.put(key, Bytes::from(bytes)).await?;
        Ok(len)
    }

    pub async fn get(&self, key: &str) -> Result<Bytes, object_store::Error> {
        self.store.get(&Path::from(key)).await?.bytes().await
    }

    pub async fn get_range(
        &self,
        key: &str,
        range: Range<u64>,
    ) -> Result<Bytes, object_store::Error> {
        self.store.get_range(&Path::from(key), range).await
    }

    pub async fn stream(
        &self,
        key: &str,
    ) -> Result<BoxStream<'static, Result<Bytes, object_store::Error>>, object_store::Error> {
        Ok(self.store.get(&Path::from(key)).await?.into_stream())
    }

    pub async fn size(&self, key: &str) -> Result<u64, object_store::Error> {
        Ok(self.store.head(&Path::from(key)).await?.size)
    }

    pub async fn delete(&self, key: &str) -> Result<(), object_store::Error> {
        match self.store.delete(&Path::from(key)).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub async fn delete_prefix(&self, prefix: &str) -> Result<(), object_store::Error> {
        let prefix = Path::from(prefix);
        let keys: Vec<Path> = self
            .store
            .list(Some(&prefix))
            .map_ok(|meta| meta.location)
            .try_collect()
            .await?;
        for key in keys {
            self.delete(key.as_ref()).await?;
        }
        Ok(())
    }

    pub async fn list(&self, prefix: &str) -> Result<Vec<(String, u64)>, object_store::Error> {
        let prefix = Path::from(prefix);
        self.store
            .list(Some(&prefix))
            .map_ok(|meta| (meta.location.to_string(), meta.size))
            .try_collect()
            .await
    }

    /// Copies an object, reading it whole: objects here are parts or media.
    pub async fn copy(&self, from: &str, to: &str) -> Result<(), object_store::Error> {
        let mut stream = self.stream(from).await?;
        let mut buffer = Vec::new();
        while let Some(chunk) = stream.next().await {
            buffer.extend_from_slice(&chunk?);
        }
        self.put(to, Bytes::from(buffer)).await
    }
}
