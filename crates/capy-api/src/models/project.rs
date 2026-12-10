//! Project domain models (`GET /projects`, `GET /projects/{projectId}`).

use serde::{Deserialize, Serialize};

use crate::models::common::{Visibility, default_on_null};

/// Repository sync mode within a Capy project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectRepoMode {
    Primary,
    Lazy,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Repository configured on a Capy project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRepo {
    /// GitHub `owner/name` repository slug.
    pub repo_full_name: String,
    /// Default base branch for checkouts and pull requests.
    pub base_branch: String,
    /// Whether the repo is cloned eagerly (`primary`) or lazily (`lazy`).
    pub mode: ProjectRepoMode,
}

/// A Capy project returned by `GET /projects` and `GET /projects/{projectId}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub code: String,
    pub visibility: Visibility,
    #[serde(default, deserialize_with = "default_on_null")]
    pub repos: Vec<ProjectRepo>,
    pub created_at: String,
    pub updated_at: String,
}

/// Unpaged response envelope for `GET /projects`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectList {
    pub items: Vec<Project>,
}
