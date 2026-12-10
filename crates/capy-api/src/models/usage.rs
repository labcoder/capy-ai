//! Credit usage and organization balance models.

use serde::{Deserialize, Serialize};

use crate::models::common::{lenient_f64, lenient_opt_f64};

/// Credit usage totals attached to a thread, Captain, or subagent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadUsage {
    #[serde(with = "lenient_f64")]
    pub llm_credits: f64,
    #[serde(with = "lenient_f64")]
    pub image_credits: f64,
    #[serde(with = "lenient_f64")]
    pub vm_credits: f64,
    #[serde(with = "lenient_f64")]
    pub total_credits: f64,
}

/// Alias matching `OpenAPI`'s `UsageTotalsEncoded` schema name.
pub type UsageTotals = ThreadUsage;

/// Organization spendable credit balance returned by `GET /usage/balance`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageBalance {
    /// Currency code (currently `"USD"`).
    pub currency: String,
    /// Remaining spendable credit in dollars, or `None` if unlimited or absent.
    #[serde(default, with = "lenient_opt_f64")]
    pub remaining_dollars: Option<f64>,
    /// True when the organization has an unlimited credit grant.
    pub unlimited: bool,
    /// Start of the current subscription period, when on a plan.
    #[serde(default)]
    pub period_start: Option<String>,
    /// End of the current subscription period, when on a plan.
    #[serde(default)]
    pub period_end: Option<String>,
}
