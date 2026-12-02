//! Operational projection only. A status summary carries neither credentials
//! nor archive authority; exact full reports and original receipts stay intact.
use super::*;

fn outcome(row: &Value) -> &str {
    match s(&row["status"]) {
        status @ ("planned"
        | "verified"
        | "configuration_required"
        | "retry_required"
        | "uncertain"
        | "needs_attention"
        | "retained_external_doi"
        | "source_not_current") => status,
        _ => "unclassified",
    }
}

pub fn summary(report: &Value) -> Result<Value> {
    ensure(
        report["schema"] == "mathesis.accepted-archive-report.v1"
            && report["configured"].is_boolean()
            && report["apply"].is_boolean(),
        "archive report lacks an explicit execution/configuration result",
    )?;
    chrono::DateTime::parse_from_rfc3339(s(&report["generated_at"])).map_err(|_| {
        Error::Invalid("archive report summary requires its original timestamp".into())
    })?;
    let entries = report["entries"]
        .as_array()
        .filter(|entries| entries.len() <= 10_000)
        .ok_or_else(|| Error::Invalid("invalid bounded archive outcome inventory".into()))?;
    let mut records = Vec::new();
    let mut outcomes = BTreeMap::<&str, usize>::new();
    for row in entries {
        let status = outcome(row);
        *outcomes.entry(status).or_default() += 1;
        let mut result = json!({"status":status});
        if let Some(id) = row["work"].as_str().filter(|id| record_id(id).is_ok()) {
            result["work"] = json!(id);
        }
        if let Some(version) = row["version"].as_u64().filter(|version| *version > 0) {
            result["version"] = json!(version);
        }
        if let Some(publication) = row["publication"].as_str().filter(|publication| {
            matches!(*publication, "performed" | "retained" | "not_performed")
        }) {
            result["publication"] = json!(publication);
        }
        if let Some(class) = row["error_class"].as_str().filter(|class| {
            matches!(
                *class,
                "concurrent_checkpoint"
                    | "upstream_read_or_registry_failure"
                    | "source_or_archive_binding_failed"
            )
        }) {
            result["error_class"] = json!(class);
        }
        records.push(result);
    }
    Ok(
        json!({"schema":"mathesis.accepted-archive-summary.v1","generated_at":report["generated_at"],
        "apply":report["apply"],"configured":report["configured"],"records":records,"total":entries.len(),"outcomes":outcomes,
        "original_recovery_observations":arr(&report["recovered_originals"]).len()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retains_configuration_and_each_outcome_without_arbitrary_report_text() {
        let private = "private-value-never-in-the-summary";
        for configured in [false, true] {
            let report = json!({"schema":"mathesis.accepted-archive-report.v1","generated_at":"2026-12-03T00:00:00Z","apply":true,"configured":configured,
                "token":private,"entries":[{"work":"WP-2026-0007","version":2,"status":"configuration_required","publication":"not_performed","reason":private,"steps":{"secret":private}},
                    {"work":"WP-2026-0008","status":"needs_attention","error_class":"source_or_archive_binding_failed","reason":private},
                    {"work":private,"status":private,"publication":private,"error_class":private}],
                "recovered_originals":[{"key":private,"status":"verified"}]});
            let original = report.clone();
            let projected = summary(&report).unwrap();
            assert_eq!(projected["configured"], configured);
            assert_eq!(projected["apply"], true);
            assert_eq!(projected["total"], 3);
            assert_eq!(projected["records"][0]["work"], "WP-2026-0007");
            assert_eq!(projected["records"][1]["status"], "needs_attention");
            assert_eq!(projected["records"][2], json!({"status":"unclassified"}));
            assert_eq!(projected["outcomes"]["configuration_required"], 1);
            assert_eq!(projected["original_recovery_observations"], 1);
            assert!(!projected.to_string().contains(private));
            assert_eq!(report, original);
        }
    }
    #[test]
    fn does_not_infer_credential_configuration_or_success_from_missing_fields() {
        let mut report = json!({"schema":"mathesis.accepted-archive-report.v1","generated_at":"2026-12-03T00:00:00Z","apply":false,"configured":false,"entries":[]});
        assert_eq!(summary(&report).unwrap()["configured"], false);
        report.as_object_mut().unwrap().remove("configured");
        assert!(summary(&report).is_err());
        report["configured"] = json!("private-value");
        assert!(!summary(&report)
            .unwrap_err()
            .to_string()
            .contains("private-value"));
    }
}
