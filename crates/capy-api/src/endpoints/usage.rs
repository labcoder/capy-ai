//! Usage balance, usage report, and usage series endpoints.

use crate::client::CapyClient;
use crate::error::ApiError;
use crate::models::usage::{
    UsageBalance, UsageGranularity, UsageGroupBy, UsageReport, UsageReportQuery, UsageSeriesPage,
    UsageSeriesQuery,
};

impl CapyClient {
    /// Returns the organization's remaining spendable credit balance (`GET /usage/balance`).
    pub async fn get_usage_balance(&self) -> Result<UsageBalance, ApiError> {
        self.get_json(&["usage", "balance"], &[]).await
    }

    /// Returns billed LLM, image, machine, and token totals for a UTC date window (`GET /usage`).
    pub async fn get_usage_report(
        &self,
        query: &UsageReportQuery,
    ) -> Result<UsageReport, ApiError> {
        let mut params = Vec::new();
        if let Some(ref from) = query.from {
            params.push(("from", from.as_str()));
        }
        if let Some(ref to) = query.to {
            params.push(("to", to.as_str()));
        }
        self.get_json(&["usage"], &params).await
    }

    /// Returns cursor-paginated hourly or daily UTC usage buckets (`GET /usage/series`).
    pub async fn get_usage_series(
        &self,
        query: &UsageSeriesQuery,
    ) -> Result<UsageSeriesPage, ApiError> {
        let mut params: Vec<(&str, String)> = Vec::new();
        if let Some(ref from) = query.from {
            params.push(("from", from.clone()));
        }
        if let Some(ref to) = query.to {
            params.push(("to", to.clone()));
        }
        if let Some(ref granularity) = query.granularity {
            let g = match granularity {
                UsageGranularity::Day => "day",
                UsageGranularity::Hour => "hour",
                UsageGranularity::Unknown(raw) => raw.as_str(),
            };
            params.push(("granularity", g.to_owned()));
        }
        for gb in &query.group_by {
            let val = match gb {
                UsageGroupBy::User => "user",
                UsageGroupBy::Thread => "thread",
                UsageGroupBy::Item => "item",
                UsageGroupBy::Unknown(raw) => raw.as_str(),
            };
            params.push(("groupBy", val.to_owned()));
        }
        for uid in &query.user_ids {
            params.push(("userIds", uid.clone()));
        }
        for pid in &query.project_ids {
            params.push(("projectIds", pid.clone()));
        }
        for tid in &query.thread_ids {
            params.push(("threadIds", tid.clone()));
        }
        for model in &query.models {
            params.push(("models", model.clone()));
        }
        if let Some(limit) = query.limit {
            params.push(("limit", limit.to_string()));
        }
        if let Some(ref cursor) = query.cursor {
            params.push(("cursor", cursor.clone()));
        }

        let refs: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
        self.get_json(&["usage", "series"], &refs).await
    }
}
