//! Usage balance endpoint (`GET /usage/balance`).

use crate::client::CapyClient;
use crate::error::ApiError;
use crate::models::usage::UsageBalance;

impl CapyClient {
    /// Returns the organization's remaining spendable credit balance (`GET /usage/balance`).
    pub async fn get_usage_balance(&self) -> Result<UsageBalance, ApiError> {
        self.get_json(&["usage", "balance"], &[]).await
    }
}
