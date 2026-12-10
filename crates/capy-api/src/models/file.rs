//! File upload, thread attachment, and presigned download models.

use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::models::common::lenient_f64;

/// Maximum single-file upload size enforced by the API (250 MiB).
pub const MAX_FILE_BYTES: u64 = 250 * 1024 * 1024;

/// Maximum combined attachment size per message (2 GiB).
pub const MAX_MESSAGE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Declaration for one file passed to `POST /files`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadFileSpec {
    pub name: String,
    pub media_type: String,
    pub size_bytes: u64,
}

/// Validates upload file specifications against per-file (250 MiB) and
/// total message (2 GiB) size limits before making any network request.
pub fn validate_upload_specs(files: &[UploadFileSpec]) -> Result<(), ApiError> {
    if files.is_empty() {
        return Err(ApiError::InvalidConfig(
            "at least one file must be declared for upload".to_owned(),
        ));
    }

    let mut total: u64 = 0;
    for spec in files {
        if spec.size_bytes == 0 {
            return Err(ApiError::InvalidConfig(format!(
                "file `{}` must be at least 1 byte",
                spec.name
            )));
        }
        if spec.size_bytes > MAX_FILE_BYTES {
            return Err(ApiError::FileTooLarge {
                message: format!(
                    "file `{}` ({} bytes) exceeds 250 MiB limit ({MAX_FILE_BYTES} bytes)",
                    spec.name, spec.size_bytes
                ),
            });
        }
        total = total.saturating_add(spec.size_bytes);
        if total > MAX_MESSAGE_BYTES {
            return Err(ApiError::FileTooLarge {
                message: format!(
                    "total upload size ({total} bytes) exceeds 2 GiB message limit ({MAX_MESSAGE_BYTES} bytes)"
                ),
            });
        }
    }

    Ok(())
}

/// Request wrapper for `POST /files`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UploadFilesRequest<'a> {
    pub files: &'a [UploadFileSpec],
}

/// Presigned upload target returned by `POST /files`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileUploadTarget {
    pub file_id: String,
    pub url: String,
    pub expires_at: String,
}

/// Response wrapper for `POST /files`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileUploadTargets {
    pub targets: Vec<FileUploadTarget>,
}

/// Reference to an uploaded file attached to a `SendMessageRequest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageFile {
    pub file_id: String,
    pub name: String,
}

/// Whether a thread attachment was uploaded by a user or delivered by the assistant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentSource {
    User,
    Assistant,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// File entry returned by `GET /threads/{threadId}/attachments`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadAttachment {
    pub id: String,
    pub name: String,
    pub media_type: String,
    #[serde(with = "lenient_f64")]
    pub size_bytes: f64,
    #[serde(default)]
    pub title: Option<String>,
    pub message_id: String,
    pub source: AttachmentSource,
    pub created_at: String,
}

/// Bidirectional page of thread attachments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadAttachmentPage {
    pub items: Vec<ThreadAttachment>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub before_cursor: Option<String>,
}

/// Presigned download link returned by `GET /threads/{threadId}/attachments/{fileId}/download`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentDownload {
    pub url: String,
    pub expires_at: String,
}
