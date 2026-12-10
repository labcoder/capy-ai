//! Usage reporting and balance commands.

use capy_api::CapyClient;
use capy_api::models::{
    UsageBalance, UsageGranularity, UsageGroupBy, UsageReport, UsageReportQuery, UsageSeriesItem,
    UsageSeriesPage, UsageSeriesQuery,
};
use serde::Serialize;

use crate::cli::{UsageByArg, UsageCommand};
use crate::config::resolve_project_for_read;
use crate::exit::{CliError, ExitCode};
use crate::output::{OutputConfig, enum_label};

const MAX_USAGE_SERIES_PAGES: usize = 25;

pub struct UsageCmdParams {
    pub command: Option<UsageCommand>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub by: Option<UsageByArg>,
    pub project: Option<String>,
}

pub async fn run(params: UsageCmdParams, out: OutputConfig) -> Result<ExitCode, CliError> {
    let (client, _) = super::load_authenticated_client()?;
    match params.command {
        Some(UsageCommand::Balance) => {
            let balance = client.get_usage_balance().await?;
            print_balance(&balance, out)?;
        }
        None => {
            let resolved_project =
                resolve_project_for_read(&client, params.project.as_deref()).await?;

            if params
                .by
                .is_some_and(|b| matches!(b, UsageByArg::Thread | UsageByArg::Item))
                || resolved_project.is_some()
            {
                run_series(
                    &client,
                    params.from,
                    params.to,
                    params.by,
                    resolved_project.map(|p| p.id),
                    out,
                )
                .await?;
            } else {
                let report = client
                    .get_usage_report(&UsageReportQuery {
                        from: params.from,
                        to: params.to,
                    })
                    .await?;
                print_report(&report, params.by, out)?;
            }
        }
    }
    Ok(ExitCode::Ok)
}

async fn run_series(
    client: &CapyClient,
    from: Option<String>,
    to: Option<String>,
    by: Option<UsageByArg>,
    project_id: Option<String>,
    out: OutputConfig,
) -> Result<(), CliError> {
    let group_by = match by {
        Some(UsageByArg::Member) => vec![UsageGroupBy::User],
        Some(UsageByArg::Thread) => vec![UsageGroupBy::Thread],
        Some(UsageByArg::Model | UsageByArg::Item) | None => vec![UsageGroupBy::Item],
    };
    let project_ids: Vec<String> = project_id.into_iter().collect();

    let mut all_items: Vec<UsageSeriesItem> = Vec::new();
    let mut first_page: Option<UsageSeriesPage> = None;
    let mut cursor: Option<String> = None;

    for _ in 0..MAX_USAGE_SERIES_PAGES {
        let page = client
            .get_usage_series(&UsageSeriesQuery {
                from: from.clone(),
                to: to.clone(),
                granularity: Some(UsageGranularity::Day),
                group_by: group_by.clone(),
                project_ids: project_ids.clone(),
                cursor: cursor.clone(),
                ..UsageSeriesQuery::default()
            })
            .await?;

        let next = page.cursor.clone();
        all_items.extend(page.items.clone());
        if first_page.is_none() {
            first_page = Some(page);
        }
        match next {
            Some(c) if cursor.as_deref() != Some(c.as_str()) => cursor = Some(c),
            _ => break,
        }
    }

    let meta = first_page.unwrap_or(UsageSeriesPage {
        currency: "USD".to_owned(),
        from: from.unwrap_or_default(),
        to: to.unwrap_or_default(),
        granularity: UsageGranularity::Day,
        group_by,
        items: Vec::new(),
        cursor: None,
    });

    if out.is_json() {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct SeriesOut<'a> {
            currency: &'a str,
            from: &'a str,
            to: &'a str,
            granularity: &'a UsageGranularity,
            group_by: &'a [UsageGroupBy],
            items: &'a [UsageSeriesItem],
        }
        out.print_json(&SeriesOut {
            currency: &meta.currency,
            from: &meta.from,
            to: &meta.to,
            granularity: &meta.granularity,
            group_by: &meta.group_by,
            items: &all_items,
        })?;
    } else if out.is_quiet() {
        let ids: Vec<String> = all_items
            .iter()
            .map(|item| format!("{}:{}", item.start, series_dimension_key(item)))
            .collect();
        out.print_ids(ids)?;
    } else {
        let rows: Vec<Vec<String>> = all_items
            .iter()
            .map(|item| {
                vec![
                    item.start.clone(),
                    series_dimension_key(item),
                    format_usd(item.billed_dollars),
                    format_usd(item.llm_dollars),
                    format_usd(item.vm_dollars),
                    format_usd(item.image_dollars),
                    format_tokens(item.tokens.input_tokens),
                    format_tokens(item.tokens.output_tokens),
                ]
            })
            .collect();
        out.print_table(
            &[
                "START",
                "DIMENSION",
                "BILLED_USD",
                "LLM_USD",
                "VM_USD",
                "IMG_USD",
                "IN_TOK",
                "OUT_TOK",
            ],
            &rows,
        )?;
    }
    Ok(())
}

fn print_report(
    report: &UsageReport,
    by: Option<UsageByArg>,
    out: OutputConfig,
) -> Result<(), CliError> {
    if out.is_json() {
        return out.print_json(report);
    }
    if out.is_quiet() {
        return out.print_ids([format!(
            "{}..{}:{}",
            report.from,
            report.to,
            format_usd_raw(report.totals.billed_dollars)
        )]);
    }

    match by {
        Some(UsageByArg::Model) => {
            let rows: Vec<Vec<String>> = report
                .models
                .iter()
                .map(|m| {
                    vec![
                        m.model.clone(),
                        m.label.clone(),
                        format_usd(m.dollars),
                        m.unbilled.to_string(),
                        format_tokens(m.tokens.input_tokens),
                        format_tokens(m.tokens.output_tokens),
                    ]
                })
                .collect();
            out.print_table(
                &["MODEL", "LABEL", "USD", "UNBILLED", "IN_TOK", "OUT_TOK"],
                &rows,
            )?;
        }
        Some(UsageByArg::Member) => {
            let rows: Vec<Vec<String>> = report
                .members
                .iter()
                .map(|m| {
                    vec![
                        m.principal_user_id
                            .clone()
                            .unwrap_or_else(|| "(org/none)".to_owned()),
                        format_usd(m.billed_dollars),
                        format_usd(m.total_dollars),
                        format_usd(m.llm_dollars),
                        format_usd(m.vm_dollars),
                        format_usd(m.image_dollars),
                    ]
                })
                .collect();
            out.print_table(
                &[
                    "USER_ID",
                    "BILLED_USD",
                    "TOTAL_USD",
                    "LLM_USD",
                    "VM_USD",
                    "IMG_USD",
                ],
                &rows,
            )?;
        }
        _ => {
            out.print_kv(&[
                ("window", format!("{} .. {}", report.from, report.to)),
                ("currency", "USD".to_owned()),
                ("billed_usd", format_usd(report.totals.billed_dollars)),
                ("total_usd", format_usd(report.totals.total_dollars)),
                ("llm_usd", format_usd(report.totals.llm_dollars)),
                ("vm_usd", format_usd(report.totals.vm_dollars)),
                ("image_usd", format_usd(report.totals.image_dollars)),
                (
                    "token_fee_usd",
                    format_usd(report.totals.standalone_token_fee_dollars),
                ),
                ("input_tokens", format_tokens(report.tokens.input_tokens)),
                ("output_tokens", format_tokens(report.tokens.output_tokens)),
                (
                    "cache_read_tokens",
                    format_tokens(report.tokens.cache_read_tokens),
                ),
                (
                    "cache_write_tokens",
                    format_tokens(report.tokens.cache_write_tokens),
                ),
                ("models", report.models.len().to_string()),
                ("members", report.members.len().to_string()),
            ])?;
        }
    }

    Ok(())
}

fn print_balance(balance: &UsageBalance, out: OutputConfig) -> Result<(), CliError> {
    if out.is_json() {
        return out.print_json(balance);
    }
    if out.is_quiet() {
        let token = if balance.unlimited {
            "unlimited".to_owned()
        } else {
            balance
                .remaining_dollars
                .map_or_else(|| "none".to_owned(), format_usd_raw)
        };
        return out.print_ids([token]);
    }

    out.print_kv(&[
        ("currency", balance.currency.clone()),
        ("remaining_credit_usd", format_balance_usd_label(balance)),
        ("unlimited", balance.unlimited.to_string()),
        (
            "period_start",
            balance
                .period_start
                .clone()
                .unwrap_or_else(|| "(none)".to_owned()),
        ),
        (
            "period_end",
            balance
                .period_end
                .clone()
                .unwrap_or_else(|| "(none)".to_owned()),
        ),
    ])
}

/// Formats an organization USD credit balance clearly (never mislabeled as thread credits).
pub fn format_balance_usd_label(balance: &UsageBalance) -> String {
    if balance.unlimited {
        return "unlimited".to_owned();
    }
    match balance.remaining_dollars {
        Some(dollars) => format!(
            "{} {} (spendable USD credit)",
            format_usd(dollars),
            balance.currency
        ),
        None => "none (no credit balance)".to_owned(),
    }
}

/// Formats a USD amount, tolerating `Infinity` / `-Infinity` / `NaN`.
pub fn format_usd(dollars: f64) -> String {
    if dollars.is_nan() {
        "-".to_owned()
    } else if dollars.is_infinite() {
        if dollars.is_sign_positive() {
            "$inf".to_owned()
        } else {
            "-$inf".to_owned()
        }
    } else if dollars < 0.0 {
        format!("-${:.2}", dollars.abs())
    } else {
        format!("${dollars:.2}")
    }
}

fn format_usd_raw(dollars: f64) -> String {
    if dollars.is_nan() {
        "NaN".to_owned()
    } else if dollars.is_infinite() {
        if dollars.is_sign_positive() {
            "Infinity".to_owned()
        } else {
            "-Infinity".to_owned()
        }
    } else {
        format!("{dollars:.2}")
    }
}

fn format_tokens(tokens: f64) -> String {
    if !tokens.is_finite() || tokens < 0.0 {
        return "-".to_owned();
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = tokens as u64;
    count.to_string()
}

fn series_dimension_key(item: &UsageSeriesItem) -> String {
    let d = &item.dimensions;
    if let Some(model) = &d.model {
        return model.clone();
    }
    if let Some(label) = &d.label {
        return label.clone();
    }
    if let Some(tid) = &d.thread_id {
        return tid.clone();
    }
    if let Some(uid) = &d.user_id {
        return uid.clone();
    }
    if let Some(item_id) = &d.item_id {
        return match &d.item_type {
            Some(kind) => format!("{}:{}", enum_label(kind), item_id),
            None => item_id.clone(),
        };
    }
    "-".to_owned()
}
