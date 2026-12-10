//! Model catalog entries and default resolution returned by `GET /models`.

use serde::{Deserialize, Serialize};

use crate::models::common::{DefaultedModel, ReasoningMode, default_on_null};

/// Connection billing route that serves a model for the caller's API key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRoute {
    MemberSeat,
    MemberCredential,
    OrgCredential,
    Capy,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

impl Default for ModelRoute {
    fn default() -> Self {
        Self::Unknown(String::new())
    }
}

/// Single catalog entry returned by `GET /models`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelEntry {
    pub id: String,
    #[serde(default, deserialize_with = "default_on_null")]
    pub name: String,
    #[serde(default, deserialize_with = "default_on_null")]
    pub billing: String,
    #[serde(default, deserialize_with = "default_on_null")]
    pub route: ModelRoute,
    #[serde(default, deserialize_with = "default_on_null")]
    pub reasoning_modes: Vec<ReasoningMode>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub fast: bool,
    #[serde(default, deserialize_with = "default_on_null")]
    pub pro: bool,
    #[serde(default, deserialize_with = "default_on_null")]
    pub ultrafast: bool,
}

/// Response envelope returned by `GET /models`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelListResponse {
    #[serde(default, deserialize_with = "default_on_null")]
    pub items: Vec<ModelEntry>,
    #[serde(default)]
    pub default: Option<DefaultedModel>,
    #[serde(default)]
    pub default_model: Option<String>,
}

impl ModelListResponse {
    /// Returns the default model ID from either `OpenAPI` `default.modelId` or `defaultModel`.
    pub fn default_model_id(&self) -> Option<&str> {
        self.default
            .as_ref()
            .map(|d| d.model_id.as_str())
            .or(self.default_model.as_deref())
    }
}
