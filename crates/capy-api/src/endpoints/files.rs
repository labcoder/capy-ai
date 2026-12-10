//! File upload, thread attachment listing, and presigned download endpoints.

use crate::client::{CapyClient, RetryPolicy};
use crate::error::ApiError;
use crate::models::file::{
    AttachmentDownload, FileUploadTarget, FileUploadTargets, ThreadAttachmentPage, UploadFileSpec,
    UploadFilesRequest, validate_upload_specs,
};
use crate::pagination::TranscriptPageParams;

impl CapyClient {
    /// Declares files to upload and requests presigned `PUT` targets (`POST /files`).
    ///
    /// Enforces the 250 MiB/file and 2 GiB/message limits locally before sending any request.
    pub async fn request_file_uploads(
        &self,
        files: &[UploadFileSpec],
    ) -> Result<Vec<FileUploadTarget>, ApiError> {
        validate_upload_specs(files)?;
        let req = UploadFilesRequest { files };
        let resp: FileUploadTargets = self.post_json(&["files"], &req, RetryPolicy::Never).await?;
        Ok(resp.targets)
    }

    /// Uploads raw bytes to a presigned URL (`PUT`) with exact `Content-Type` and
    /// `Content-Length`, and **without** an `Authorization` header.
    pub async fn upload_bytes_to_presigned_url(
        &self,
        url: &str,
        media_type: &str,
        bytes: &[u8],
    ) -> Result<(), ApiError> {
        self.put_presigned_bytes(url, media_type, bytes).await
    }

    /// Lists attachments in a thread (`GET /threads/{threadId}/attachments`).
    pub async fn list_attachments(
        &self,
        thread_id: &str,
        params: &TranscriptPageParams,
    ) -> Result<ThreadAttachmentPage, ApiError> {
        let mut query = Vec::new();
        if let Some(ref after) = params.after {
            query.push(("after", after.as_str()));
        }
        if let Some(ref before) = params.before {
            query.push(("before", before.as_str()));
        }
        let limit_str = params.limit.map(|l| l.to_string());
        if let Some(ref limit) = limit_str {
            query.push(("limit", limit.as_str()));
        }
        self.get_json(&["threads", thread_id, "attachments"], &query)
            .await
    }

    /// Requests a short-lived presigned download URL for a thread attachment
    /// (`GET /threads/{threadId}/attachments/{fileId}/download`).
    pub async fn get_attachment_download(
        &self,
        thread_id: &str,
        file_id: &str,
    ) -> Result<AttachmentDownload, ApiError> {
        self.get_json(
            &["threads", thread_id, "attachments", file_id, "download"],
            &[],
        )
        .await
    }

    /// Downloads raw attachment bytes from a presigned URL **without** an `Authorization` header.
    pub async fn download_presigned_bytes(&self, url: &str) -> Result<Vec<u8>, ApiError> {
        self.get_presigned_bytes(url).await
    }

    /// Downloads raw bytes from a public or presigned URL **without** sending an
    /// `Authorization` header, enforcing a strict `max_bytes` cap.
    pub async fn download_public_bytes(
        &self,
        url: &str,
        max_bytes: usize,
    ) -> Result<Vec<u8>, ApiError> {
        self.get_presigned_bytes_bounded(url, max_bytes).await
    }

    /// Resolves a presigned download URL for `file_id` on `thread_id` and downloads
    /// its bytes **without** sending an `Authorization` header to the presigned target,
    /// enforcing a strict `max_bytes` cap.
    pub async fn download_file(
        &self,
        thread_id: &str,
        file_id: &str,
        max_bytes: usize,
    ) -> Result<Vec<u8>, ApiError> {
        let dl = self.get_attachment_download(thread_id, file_id).await?;
        self.get_presigned_bytes_bounded(&dl.url, max_bytes).await
    }
}
