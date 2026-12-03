//! Optional bounded public readback after the existing source publication.
//! This never retries publication or creates an authoring operation.
use super::*;
use std::time::Duration;

#[derive(Clone, Copy)]
pub(crate) struct Budget {
    attempts: u64,
    interval_seconds: u64,
}
impl Budget {
    pub(crate) fn new(attempts: u64, interval_seconds: u64) -> Result<Self> {
        ensure(
            (1..=40).contains(&attempts) && (1..=15).contains(&interval_seconds),
            "publication readback requires 1–40 attempts and a 1–15 second interval",
        )?;
        Ok(Self {
            attempts,
            interval_seconds,
        })
    }
}

pub(crate) fn run(
    workspace: &Path,
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    budget: Budget,
) -> Result<Value> {
    run_using(
        workspace,
        ledger,
        state,
        budget,
        &Http::new()?,
        &mut std::thread::sleep,
    )
}

pub(super) fn run_using(
    workspace: &Path,
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    budget: Budget,
    http: &dyn crate::doi::Fetch,
    pause: &mut dyn FnMut(Duration),
) -> Result<Value> {
    // Revalidate before any readback can update the original ledger receipt.
    Budget::new(budget.attempts, budget.interval_seconds)?;
    selection::validate_key(s(&state["key"]))?;
    full_sha(s(&state["published_commit"]))?;
    ensure(
        matches!(s(&state["phase"]), "publication_pending" | "published"),
        "source publication is not acknowledged for public readback",
    )?;
    let mut report = Value::Null;
    for attempt in 1..=budget.attempts {
        let result = readback(ledger, state, http);
        let observation = selection::publication_observation(state, &result);
        let (outcome, reason) = match &result {
            Ok(true)
                if state["phase"] == "published"
                    && observation["checked_template_commit"].is_string()
                    && observation["checked_template_commit"] == state["last_published_template"]
                    && state["pages_receipt"]["head_sha"] == state["published_commit"]
                    && state["pages_receipt"]["conclusion"] == "success"
                    && state["pages_receipt"]["run_id"].as_u64().is_some_and(|id| id > 0) =>
            {
                ("published", String::new())
            }
            Ok(true) => (
                "failed",
                "Public readback lacks the original checked template or matching Pages receipt."
                    .into(),
            ),
            Ok(false) => (
                "pending",
                if attempt == budget.attempts {
                    "Public readback remains pending after the bounded wait; the original publication will resume through normal reconciliation."
                } else {
                    "Waiting for the original publication's Pages deployment and exact products."
                }.into(),
            ),
            Err(_) => ("failed", s(&observation["reason"]).to_owned()),
        };
        report = json!({
            "schema":"mathesis.material-publication-readback.v1",
            "key":state["key"],"outcome":outcome,"phase":state["phase"],
            "published_commit":state["published_commit"],
            "checked_template_commit":observation["checked_template_commit"],
            "manifest_sha256":observation["manifest_sha256"],
            "pages_receipt":{
                "run_id":state["pages_receipt"]["run_id"].as_u64(),
                "head_sha":state["pages_receipt"]["head_sha"].as_str().filter(|value| full_sha(value).is_ok()),
                "conclusion":state["pages_receipt"]["conclusion"].as_str().filter(|value| value.len() <= 32),
            },
            "attempts":attempt,"maximum_attempts":budget.attempts,
            "interval_seconds":budget.interval_seconds,"reason":reason,
        });
        // Retain one bounded current report, including before each sleep or
        // error; the existing artifact glob also covers runs without QA output.
        write(
            &workspace.join("reconciliation/qa-receipt/publication-readback.json"),
            &report,
        )?;
        if !matches!(result, Ok(false)) || attempt == budget.attempts {
            break;
        }
        pause(Duration::from_secs(budget.interval_seconds));
    }
    Ok(report)
}

pub(crate) fn require_complete(report: &Value) -> Result<()> {
    ensure(
        report["outcome"] == "published",
        format!(
            "material publication {} is {}: {}",
            s(&report["key"]),
            s(&report["outcome"]),
            s(&report["reason"])
        ),
    )
}
