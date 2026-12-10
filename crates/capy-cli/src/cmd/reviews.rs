//! Pull request review commands: start, show, triage.

use capy_api::models::{
    FindingStatusUpdate, PullFinding, PullReviewState, StartReviewRequest,
    UpdateFindingStatusesRequest,
};

use crate::cli::ReviewsCommand;
use crate::exit::{CliError, ExitCode};
use crate::output::{OutputConfig, enum_label};

const MAX_TRIAGE_UPDATES: usize = 100;

pub async fn run(command: ReviewsCommand, out: OutputConfig) -> Result<ExitCode, CliError> {
    let (client, _) = super::load_authenticated_client()?;
    match command {
        ReviewsCommand::Start { pr } => {
            let (repo, pr_number) = parse_pr_ref(&pr)?;
            let started = client
                .start_review(&StartReviewRequest::new(repo, pr_number))
                .await?;
            if out.is_json() {
                out.print_json(&started)?;
            } else if out.is_quiet() {
                out.print_ids([started.review_id.as_str()])?;
            } else {
                out.print_kv(&[
                    ("review_id", started.review_id),
                    ("request_id", started.request_id),
                    ("thread_id", started.thread_id),
                    ("head_sha", started.head_sha),
                    ("adopted", started.adopted.to_string()),
                    ("source_recorded", started.source_recorded.to_string()),
                ])?;
            }
        }
        ReviewsCommand::Show { pr } => {
            let (repo, pr_number) = parse_pr_ref(&pr)?;
            let maybe_review = client.get_pull_request_review(&repo, pr_number).await?;
            match maybe_review {
                None => {
                    if out.is_json() {
                        out.print_json(&Option::<PullReviewState>::None)?;
                    } else if !out.is_quiet() {
                        out.println_clean(&format!("No review found for {repo}#{pr_number}"))?;
                    }
                }
                Some(state) => {
                    print_review_state(&repo, pr_number, &state, out)?;
                }
            }
        }
        ReviewsCommand::Triage {
            pr,
            finding_ids,
            status,
            reason,
        } => {
            let (repo, pr_number) = parse_pr_ref(&pr)?;
            validate_triage_inputs(&finding_ids)?;
            let api_status = status.to_api();
            let updates = finding_ids
                .into_iter()
                .map(|finding_id| FindingStatusUpdate {
                    finding_id,
                    status: api_status,
                    reason: reason.clone(),
                })
                .collect();
            let result = client
                .update_finding_statuses(&UpdateFindingStatusesRequest {
                    repo: repo.clone(),
                    pr_number,
                    updates,
                })
                .await?;
            print_review_state(&repo, pr_number, &result, out)?;
        }
    }
    Ok(ExitCode::Ok)
}

/// Strictly parses `<owner/repo#N>` with non-empty owner/repo and positive PR number.
pub fn parse_pr_ref(raw: &str) -> Result<(String, u64), CliError> {
    let trimmed = raw.trim();
    let Some((repo_part, num_part)) = trimmed.split_once('#') else {
        return Err(CliError::Usage(format!(
            "invalid PR reference '{raw}'; expected <owner/repo#N>"
        )));
    };
    let Some((owner, repo)) = repo_part.split_once('/') else {
        return Err(CliError::Usage(format!(
            "invalid PR reference '{raw}'; expected <owner/repo#N>"
        )));
    };
    if owner.is_empty()
        || repo.is_empty()
        || repo.contains('/')
        || owner.chars().any(char::is_whitespace)
        || repo.chars().any(char::is_whitespace)
    {
        return Err(CliError::Usage(format!(
            "invalid PR reference '{raw}'; expected non-empty owner/repo before '#'"
        )));
    }
    if num_part.is_empty() || !num_part.chars().all(|c| c.is_ascii_digit()) {
        return Err(CliError::Usage(format!(
            "invalid PR reference '{raw}'; PR number must be a positive integer"
        )));
    }
    let pr_number = num_part.parse::<u64>().map_err(|_| {
        CliError::Usage(format!(
            "invalid PR reference '{raw}'; PR number is out of range"
        ))
    })?;
    if pr_number == 0 {
        return Err(CliError::Usage(format!(
            "invalid PR reference '{raw}'; PR number must be >= 1"
        )));
    }
    Ok((format!("{owner}/{repo}"), pr_number))
}

pub(crate) fn validate_triage_inputs(finding_ids: &[String]) -> Result<(), CliError> {
    if finding_ids.is_empty() {
        return Err(CliError::Usage(
            "provide at least one finding ID to triage".to_owned(),
        ));
    }
    if finding_ids.len() > MAX_TRIAGE_UPDATES {
        return Err(CliError::Usage(format!(
            "cannot triage more than {MAX_TRIAGE_UPDATES} findings in one call"
        )));
    }
    if finding_ids.iter().any(|id| id.trim().is_empty()) {
        return Err(CliError::Usage("finding ID cannot be empty".to_owned()));
    }
    Ok(())
}

fn print_review_state(
    repo: &str,
    pr_number: u64,
    state: &PullReviewState,
    out: OutputConfig,
) -> Result<(), CliError> {
    if out.is_json() {
        return out.print_json(state);
    }
    if out.is_quiet() {
        return out.print_ids(state.findings.iter().map(|f| f.id.as_str()));
    }

    let latest_round = state
        .rounds
        .last()
        .map_or_else(|| "none".to_owned(), |r| enum_label(&r.status));
    out.print_kv(&[
        ("pull_request", format!("{repo}#{pr_number}")),
        ("thread_id", state.thread_id.clone()),
        (
            "reviewed_head_sha",
            state
                .reviewed_head_sha
                .clone()
                .unwrap_or_else(|| "(none)".to_owned()),
        ),
        ("rounds", state.rounds.len().to_string()),
        ("latest_round_status", latest_round),
        ("findings", state.findings.len().to_string()),
    ])?;

    if !state.findings.is_empty() {
        if out.is_tty() {
            println!();
        }
        let rows: Vec<Vec<String>> = state
            .findings
            .iter()
            .map(|f| {
                vec![
                    f.id.clone(),
                    enum_label(&f.status),
                    f.severity
                        .as_ref()
                        .map_or_else(|| "-".to_owned(), enum_label),
                    enum_label(&f.kind),
                    format_finding_location(f),
                    f.summary.clone(),
                ]
            })
            .collect();
        out.print_table(
            &["ID", "STATUS", "SEVERITY", "KIND", "LOCATION", "SUMMARY"],
            &rows,
        )?;
    }

    Ok(())
}

fn format_finding_location(f: &PullFinding) -> String {
    match (&f.file, f.line) {
        (Some(file), Some(line)) => format!("{file}:{line}"),
        (Some(file), None) => file.clone(),
        (None, _) => "-".to_owned(),
    }
}
