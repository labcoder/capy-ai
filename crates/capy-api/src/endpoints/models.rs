//! Model catalog endpoint (`GET /models`).

use crate::client::CapyClient;
use crate::error::ApiError;
use crate::models::model::ModelListResponse;

impl CapyClient {
    /// Lists all models available to the API key with billing routes and reasoning modes (`GET /models`).
    pub async fn list_models(&self) -> Result<ModelListResponse, ApiError> {
        self.get_json(&["models"], &[]).await
    }
}
