//! Credit usage, organization balance, usage report, and usage series models.

use serde::{Deserialize, Serialize};

use crate::models::common::{default_on_null, lenient_f64, lenient_opt_f64};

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

/// Dollar breakdown across billing categories in `GET /usage`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageDollars {
    #[serde(with = "lenient_f64")]
    pub llm_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub image_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub vm_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub total_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub standalone_token_fee_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub billed_dollars: f64,
}

/// Token count totals returned by `GET /usage` and `GET /usage/series`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageTokenTotals {
    #[serde(with = "lenient_f64")]
    pub input_tokens: f64,
    #[serde(with = "lenient_f64")]
    pub output_tokens: f64,
    #[serde(with = "lenient_f64")]
    pub cache_read_tokens: f64,
    #[serde(with = "lenient_f64")]
    pub cache_write_tokens: f64,
}

/// Per-member dollar breakdown in `GET /usage`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageMemberDollars {
    #[serde(default)]
    pub principal_user_id: Option<String>,
    #[serde(with = "lenient_f64")]
    pub llm_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub image_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub vm_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub total_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub standalone_token_fee_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub billed_dollars: f64,
}

/// Per-model dollar and token breakdown in `GET /usage`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageModelDollars {
    pub model: String,
    pub label: String,
    #[serde(with = "lenient_f64")]
    pub dollars: f64,
    #[serde(default, deserialize_with = "default_on_null")]
    pub unbilled: bool,
    pub tokens: UsageTokenTotals,
}

/// Per-image-endpoint dollar breakdown in `GET /usage`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageImageDollars {
    pub endpoint: String,
    pub label: String,
    #[serde(with = "lenient_f64")]
    pub dollars: f64,
}

/// Organization usage report returned by `GET /usage`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageReport {
    pub from: String,
    pub to: String,
    pub totals: UsageDollars,
    pub tokens: UsageTokenTotals,
    #[serde(default, deserialize_with = "default_on_null")]
    pub members: Vec<UsageMemberDollars>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub models: Vec<UsageModelDollars>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub images: Vec<UsageImageDollars>,
}

/// Query parameters for `GET /usage`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageReportQuery {
    pub from: Option<String>,
    pub to: Option<String>,
}

/// Time bucket granularity for `GET /usage/series`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageGranularity {
    Day,
    Hour,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Grouping dimension for `GET /usage/series`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageGroupBy {
    User,
    Thread,
    Item,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Billing item category returned when `groupBy=item` in `GET /usage/series`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageItemType {
    Llm,
    Review,
    Machine,
    Image,
    /// Forward-compatible fallback for unrecognized server values.
    #[serde(untagged)]
    Unknown(String),
}

/// Dimension keys attached to one `UsageSeriesItem`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageDimensions {
    #[serde(default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub item_type: Option<UsageItemType>,
    #[serde(default)]
    pub item_id: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
}

/// Reference non-billed dollar equivalents on a usage series item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageReferenceDollars {
    #[serde(with = "lenient_f64")]
    pub connected_subscription: f64,
    #[serde(with = "lenient_f64")]
    pub byok: f64,
}

/// Single time-series usage bucket returned by `GET /usage/series`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageSeriesItem {
    pub start: String,
    pub end: String,
    pub dimensions: UsageDimensions,
    #[serde(with = "lenient_f64")]
    pub llm_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub image_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub vm_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub standalone_token_fee_dollars: f64,
    #[serde(with = "lenient_f64")]
    pub billed_dollars: f64,
    pub reference_dollars: UsageReferenceDollars,
    pub tokens: UsageTokenTotals,
}

/// Cursor-paginated response envelope returned by `GET /usage/series`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageSeriesPage {
    pub currency: String,
    pub from: String,
    pub to: String,
    pub granularity: UsageGranularity,
    #[serde(default, deserialize_with = "default_on_null")]
    pub group_by: Vec<UsageGroupBy>,
    #[serde(default, deserialize_with = "default_on_null")]
    pub items: Vec<UsageSeriesItem>,
    #[serde(default)]
    pub cursor: Option<String>,
}

/// Query parameters for `GET /usage/series`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageSeriesQuery {
    pub from: Option<String>,
    pub to: Option<String>,
    pub granularity: Option<UsageGranularity>,
    pub group_by: Vec<UsageGroupBy>,
    pub user_ids: Vec<String>,
    pub project_ids: Vec<String>,
    pub thread_ids: Vec<String>,
    pub models: Vec<String>,
    pub limit: Option<u32>,
    pub cursor: Option<String>,
}
