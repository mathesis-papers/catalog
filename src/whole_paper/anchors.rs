//! Bounded private operator diagnostics; exact source binding still uses `bind`.
use super::*;

const DETAILS_LIMIT: usize = 16;
const MEMBER_CHAR_LIMIT: usize = 128;

pub(super) fn bind_entries(plan: &Plan, entries: &[Entry]) -> Result<Vec<Vec<BoundClause>>> {
    // Apply the existing inventory limits to the complete packet before any
    // source scan. Even a diagnostic must not inspect an unbounded inventory.
    ensure(
        entries.len() <= ENTRIES_LIMIT,
        "whole-paper proposal identity/inventory differs",
    )?;
    let mut clauses = 0usize;
    for entry in entries {
        clauses = clauses.saturating_add(entry.clauses.len());
        ensure(
            !entry.clauses.is_empty() && clauses <= 1024,
            "missing source clauses or clause bound exceeded",
        )?;
    }

    let mut bindings = Vec::with_capacity(entries.len());
    let mut invalid = 0usize;
    let mut details = Vec::new();
    for (entry_index, entry) in entries.iter().enumerate() {
        let mut bounds = Vec::with_capacity(entry.clauses.len());
        for (clause_index, clause) in entry.clauses.iter().enumerate() {
            match bind(plan, &clause.source) {
                Ok(bound) => bounds.push(bound),
                Err(error) => {
                    invalid += 1;
                    if details.len() < DETAILS_LIMIT {
                        let member: String = clause
                            .source
                            .member
                            .chars()
                            .take(MEMBER_CHAR_LIMIT)
                            .collect();
                        // Only known fixed reasons enter diagnostics. No raw
                        // quote, unbounded identifier or arbitrary error text.
                        let reason = match &error {
                            Error::Invalid(reason)
                                if matches!(
                                    reason.as_str(),
                                    "empty/oversized exact source clause"
                                        | "clause names an undeclared source member"
                                        | "stale or invented exact source clause/occurrence"
                                ) =>
                            {
                                reason.as_str()
                            }
                            _ => "exact source clause binding failed",
                        };
                        details.push(json!({
                            "entry_index":entry_index,
                            "entry_id":id(&entry.id).then_some(&entry.id),
                            "clause_index":clause_index,
                            "clause_id":id(&clause.id).then_some(&clause.id),
                            "member":member,
                            "member_truncated":member.len()<clause.source.member.len(),
                            "occurrence":clause.source.occurrence,
                            "quote_sha256":sha(clause.source.quote.as_bytes()),
                            "reason":reason,
                        }));
                    }
                }
            }
        }
        bindings.push(bounds);
    }
    if invalid > 0 {
        return Err(Error::Invalid(format!(
            "exact source anchor validation failed: {}",
            json!({"schema":"mathesis.source-anchor-diagnostics.v1",
                "invalid":invalid,"shown":details.len(),"omitted":invalid-details.len(),
                "details":details})
        )));
    }
    Ok(bindings)
}
