//! Project endpoints (`GET /projects`, `GET /projects/{projectId}`).

use crate::client::CapyClient;
use crate::error::ApiError;
use crate::models::project::{Project, ProjectList};

impl CapyClient {
    /// Lists all projects accessible to the API key (`GET /projects`).
    pub async fn list_projects(&self) -> Result<Vec<Project>, ApiError> {
        let list: ProjectList = self.get_json(&["projects"], &[]).await?;
        Ok(list.items)
    }

    /// Returns a single project by ID (`GET /projects/{projectId}`).
    pub async fn get_project(&self, project_id: &str) -> Result<Project, ApiError> {
        self.get_json(&["projects", project_id], &[]).await
    }
}
