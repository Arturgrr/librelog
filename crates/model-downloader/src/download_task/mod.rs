use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::download_task::failure::{cleanup_for_failure, forget_task};
use crate::download_task::steps::{ChecksumError, Expected, FinalizeError};
use crate::download_task_progress::make_progress_callback;
use crate::model::DownloadableModel;
use crate::network_error;

mod failure;
mod params;
mod steps;

pub(crate) use params::DownloadTaskParams;
pub use steps::sha256_hex;

pub(crate) fn spawn_download_task<M: DownloadableModel>(
    params: DownloadTaskParams<M>,
    start_rx: oneshot::Receiver<()>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        if start_rx.await.is_err() {
            forget_task(&params).await;
            return;
        }

        let progress_callback =
            make_progress_callback(params.runtime.clone(), params.model.clone());

        // A download that arrived whole but failed afterwards (verifying,
        // unpacking) is used again instead of fetched again, once it checks out.
        let reused = steps::complete_part_file(&params).await;
        if !reused && let Err(error) = steps::download(&params, progress_callback).await {
            match log_download_error(&error) {
                // Cancelled, by the user or by a download replacing this one.
                None => fail_task(&params, None).await,
                // A network or disk error: keep the part file so the next
                // attempt resumes instead of starting over.
                Some(reason) => {
                    params.runtime.emit_progress(
                        &params.model,
                        crate::runtime::DownloadStatus::Failed(reason),
                    );
                    forget_task(&params).await;
                }
            }
            return;
        }

        if let Some(expected) = Expected::of(&params.model)
            && let Err(error) = steps::verify_checksum(&params, expected).await
        {
            let reason = log_checksum_error(&error);
            fail_task(&params, Some(reason)).await;
            return;
        }

        if let Err(error) = steps::finalize(&params).await {
            let reason = log_finalize_error(&error);
            fail_task(&params, Some(reason)).await;
            return;
        }

        if params.model.remove_destination_after_finalize() {
            let _ = tokio::fs::remove_file(&params.destination).await;
        } else if let Err(error) = steps::promote(&params).await {
            tracing::error!(error = %error, "model_download_promote_error");
            let reason = format!("Failed to move model file: {}", error);
            fail_task(&params, Some(reason)).await;
            return;
        }

        params
            .runtime
            .emit_progress(&params.model, crate::runtime::DownloadStatus::Completed);
        params
            .registry
            .remove_if_generation_matches(&params.key, params.generation)
            .await;
    })
}

async fn fail_task<M: DownloadableModel>(params: &DownloadTaskParams<M>, reason: Option<String>) {
    if let Some(reason) = reason {
        params.runtime.emit_progress(
            &params.model,
            crate::runtime::DownloadStatus::Failed(reason),
        );
    }
    cleanup_for_failure(params).await;
}

fn log_download_error(error: &anlg_file::Error) -> Option<String> {
    if matches!(error, anlg_file::Error::Cancelled) {
        return None;
    }

    tracing::error!(error = %error, "model_download_error");

    if let Some(problem) = network_error::classify(error) {
        tracing::warn!(?problem, "model_download_network_problem");
        return Some(network_error::describe(problem, &anlg_file::proxy_mode()));
    }
    let reason = match error {
        anlg_file::Error::ReqwestError(e) => format!("Network error: {}", e),
        anlg_file::Error::HttpStatus { status, .. } => {
            format!("The download server answered HTTP {status}. Try again later.")
        }
        anlg_file::Error::FileIOError(e) => {
            format!("File system error: {}", e)
        }
        anlg_file::Error::Cancelled => unreachable!(),
        anlg_file::Error::OtherError(msg) => msg.clone(),
    };
    Some(reason)
}

fn log_checksum_error(error: &ChecksumError) -> String {
    match error {
        ChecksumError::Mismatch {
            kind,
            actual,
            expected,
        } => {
            tracing::error!(
                kind,
                actual_checksum = actual,
                expected_checksum = expected,
                "model_download_checksum_mismatch"
            );
            "Downloaded file is corrupted (checksum mismatch). Please try again.".to_string()
        }
        ChecksumError::Calculate(error) => {
            tracing::error!(error = %error, "model_download_checksum_error");
            format!("Failed to verify download: {}", error)
        }
        ChecksumError::Join(error) => {
            tracing::error!(error = %error, "model_download_checksum_join_error");
            format!("Verification interrupted: {}", error)
        }
    }
}

fn log_finalize_error(error: &FinalizeError) -> String {
    match error {
        FinalizeError::Finalize(error) => {
            tracing::error!(error = %error, "model_finalize_error");
            format!("Failed to finalize model: {}", error)
        }
        FinalizeError::Join(error) => {
            tracing::error!(error = %error, "model_finalize_join_error");
            format!("Finalization interrupted: {}", error)
        }
    }
}
