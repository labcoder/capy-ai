//! Cursor pagination types and collection helpers.

use std::future::Future;

use serde::{Deserialize, Serialize};

use crate::error::ApiError;

/// A single forward-paginated page returned by list endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    /// Items on this page.
    pub items: Vec<T>,
    /// Opaque cursor for fetching the next page, or `None` on the last page.
    #[serde(default)]
    pub cursor: Option<String>,
}

impl<T> Page<T> {
    /// Returns `true` when another page may exist after this one.
    pub fn has_more(&self) -> bool {
        self.cursor.is_some()
    }

    /// Returns the next-page cursor if present.
    pub fn next_cursor(&self) -> Option<&str> {
        self.cursor.as_deref()
    }
}

/// Query parameters for cursor-based list endpoints (`limit`, `cursor`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageParams {
    /// Maximum items per page.
    pub limit: Option<u32>,
    /// Opaque cursor from a previous `Page::cursor`.
    pub cursor: Option<String>,
}

/// Query parameters for `after`-based forward endpoints (`limit`, `after`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ForwardPageParams {
    /// Maximum items per page.
    pub limit: Option<u32>,
    /// Opaque `after` cursor from a previous page.
    pub after: Option<String>,
}

/// Query parameters for bidirectional transcript and attachment pages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranscriptPageParams {
    /// Fetch events strictly after this event cursor.
    pub after: Option<String>,
    /// Fetch events strictly before this event cursor.
    pub before: Option<String>,
    /// Maximum items per page (server caps at 200).
    pub limit: Option<u32>,
}

/// Collects every item across all cursor-paginated pages into a single vector.
///
/// Stops when `cursor` is `None` or if the server repeats the same cursor.
pub async fn collect_all<T, F, Fut>(mut fetch_page: F) -> Result<Vec<T>, ApiError>
where
    F: FnMut(Option<String>) -> Fut,
    Fut: Future<Output = Result<Page<T>, ApiError>>,
{
    let mut all = Vec::new();
    let mut cursor: Option<String> = None;

    loop {
        let page = fetch_page(cursor.clone()).await?;
        all.extend(page.items);
        match page.cursor {
            Some(next) if cursor.as_deref() != Some(next.as_str()) => {
                cursor = Some(next);
            }
            _ => break,
        }
    }

    Ok(all)
}
