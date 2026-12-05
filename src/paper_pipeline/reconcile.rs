//! Ordinary consumer of existing source facts, Ledger and paper pipeline APIs.
//! No queue, provider identity, admission policy, feed writer or graph import.
use super::*;
use crate::{doi::Fetch, github::Ledger};
use std::collections::BTreeSet;

const TARGET_CORRECTION: &str = "Correct only the deterministically rejected fields or the correspondence gaps identified by the independent audit. Preserve the selected manuscript conclusion, its exact source references, hypotheses, quantifiers, scopes and dependency identities. Prepare a closed Lean proposition and its source correspondence for a fresh independent audit. Leave any unsupported claim unresolved.";

/// Fact acquisition is replaceable for controlled caller tests. Production
/// uses the frozen publisher projection and scoped App source reader.
pub trait Sources {
    fn source_first(&self) -> bool {
        false
    }
    fn candidates(&mut self) -> Result<Vec<Value>>;
    fn same_source(&mut self, candidate: &Value, original: &Value) -> Result<bool>;
    fn plan(&mut self, candidate: &Value) -> Result<Value>;
    fn repository(&mut self, original: &Value) -> Result<PathBuf>;
    fn owner_base(&mut self, _repository: &str) -> Result<OwnerBase> {
        Err(Error::Dependency(
            "current protected paper owner checkout unavailable".into(),
        ))
    }
    fn owner_preparation_history(
        &self,
        _prepared: &Value,
        _admitted: &Value,
        _metadata: &Value,
        _required_head: Option<&str>,
    ) -> Result<Option<String>> {
        Err(Error::Dependency(
            "protected owner preparation history unavailable".into(),
        ))
    }
}

pub struct Controls<'a> {
    pub apply: bool,
    pub work: &'a Path,
    pub workspace: &'a str,
    pub feed: &'a Value,
}

pub fn source_identity(work: &Value) -> Result<Value> {
    ensure(
        work["publication"] == "public"
            && work["license"] == "CC-BY-4.0"
            && !s(&work["work"]).is_empty()
            && work["current_version"].as_u64().is_some_and(|v| v > 0)
            && matches(r"^[a-f0-9]{64}$", s(&work["source"]["sha256"])),
        "eligible exact published work/version/source facts missing",
    )?;
    Ok(
        json!({"work":work["work"],"version":work["current_version"],
        "source_archive_sha256":work["source"]["sha256"]}),
    )
}

pub fn skip(config: &Value, apply: bool) -> Option<Value> {
    let status = if !apply {
        "skipped_dry_run"
    } else if config["enabled"] != true || config["whole_paper"]["enabled"] != true {
        "skipped_disabled"
    } else {
        return None;
    };
    Some(
        json!({"schema":"mathesis.whole-paper-reconciliation.v1","status":status,
        "provider_calls":0,"new_admissions":false,"proof_credit":false}),
    )
}

// Recovery may read the original intent/output even with fresh admission off.
// All new paid stages, including delayed children of an old parent, still go
// through the existing atomic Ledger::admit. There is no capacity precheck race.
pub(crate) struct Admissions<'a> {
    pub(crate) store: &'a mut dyn Checkpoints,
    pub(crate) public: &'a dyn Fetch,
    pub(crate) enabled: bool,
}
impl Checkpoints for Admissions<'_> {
    fn get(&mut self, key: &str) -> Result<Option<Value>> {
        self.store.get(key)
    }
    fn jobs(&mut self) -> Result<Vec<Value>> {
        self.store.jobs()
    }
    fn create(&mut self, state: &Value) -> Result<()> {
        self.store.create(state)
    }
    fn admit(&mut self, state: &Value, capacity: u64) -> Result<bool> {
        if self.enabled {
            require_current_source(state, self.store, self.public)?;
            self.store.admit(state, capacity)
        } else {
            Ok(false)
        }
    }
    fn save(&mut self, state: &Value) -> Result<()> {
        self.store.save(state)
    }
    fn bytes(&mut self, path: &str) -> Result<Option<Vec<u8>>> {
        self.store.bytes(path)
    }
    fn preserve(&mut self, state: &Value, path: &str, bytes: &[u8]) -> Result<()> {
        self.store.preserve(state, path, bytes)
    }
}

fn require_current_source(
    operation: &Value,
    store: &mut dyn Checkpoints,
    public: &dyn Fetch,
) -> Result<()> {
    let run = store
        .get(s(&operation["identity"]["run"]))?
        .ok_or_else(|| Error::Dependency("preparation operation parent missing".into()))?;
    let whole = match s(&run["kind"]) {
        whole::KIND if !run["plan"]["source_preparation"].is_null() => run,
        KIND if independent(&run) => {
            let key = s(&run["identity"]["source_preparation"]["plan_key"]);
            let whole = store.get(key)?.ok_or_else(|| {
                Error::Dependency("source-first target's whole-paper checkpoint missing".into())
            })?;
            ensure(
                whole["key"] == key
                    && run["whole_paper"]["plan_key"] == key
                    && whole["handoff_sha256"] == run["whole_paper"]["handoff_sha256"],
                "source-first target does not bind its original whole-paper handoff",
            )?;
            whole
        }
        _ => return Ok(()),
    };
    let plan = whole::saved_plan(&whole)?;
    let source = plan.source_preparation.ok_or_else(|| {
        Error::Invalid("source-first operation lacks its original publication binding".into())
    })?;
    ensure(
        source_identity(&source.work)? == whole["published_source"]
            && whole::publication::current_source(&source.work, public)?.is_some(),
        "original exact edition is no longer current and public with archive consent",
    )
}

fn backend(run: &Value, jobs: &[Value], workspace: &str) -> Result<(String, String)> {
    let mut pins = BTreeSet::new();
    if let (Some(backend), Some(workspace)) = (
        run["execution_backend"].as_str(),
        run["execution_workspace"].as_str(),
    ) {
        pins.insert((backend.to_owned(), workspace.to_owned()));
    }
    // Older per-target runs bind execution in their original operations.
    for op in jobs {
        let owned = op["kind"] == OPERATION && op["identity"]["run"] == run["key"];
        if owned {
            pins.insert((
                s(&op["execution_backend"]).into(),
                s(&op["request"]["workspace_id"]).into(),
            ));
        }
    }
    ensure(
        pins.len() <= 1,
        "original backend/workspace pins conflict; recover original jobs",
    )?;
    let (backend, saved_workspace) = pins.into_iter().next().ok_or_else(|| {
        Error::Dependency(
            "original execution pins absent; do not choose a replacement backend".into(),
        )
    })?;
    ensure(backend == "cma" && saved_workspace == workspace,
        "original backend/workspace unavailable on this host; retain original handles and use its compatible worker (never switch to CMA)")?;
    Ok((backend, saved_workspace))
}

fn finish_child(
    child: &mut Value,
    ledger: &mut Ledger<'_>,
    controls: &Controls<'_>,
    fetch: &dyn Fetch,
) -> Result<()> {
    if matches!(
        s(&child["phase"]),
        "awaiting_owner_admission" | "awaiting_elaboration" | "awaiting_discovery"
    ) {
        let intake = &child["identity"]["intake"];
        let identity = format!("{}/{}", s(&intake["repository"]), s(&intake["target_id"]));
        if crate::paper_targets::feed::Feed::new(controls.feed)?
            .rows()
            .iter()
            .any(|r| r["identity"] == identity)
        {
            // Only consume the ordinary sealed publisher's output and actual
            // feed/API readback. No local packet can certify owner/CI readiness.
            observe_feed(child, controls.feed)?;
            if child["phase"] != "stale_source" {
                readback(child, fetch)?;
            }
            ledger.save(child)?;
        }
    }
    if child["phase"] == "awaiting_owner_admission" {
        let destination = controls
            .work
            .join("owner-maintenance")
            .join(s(&child["key"]));
        stage_bundle(child, ledger, &destination)?;
        let audit = original_audit(child, ledger)?;
        // propose owns protected owner navigation, exact original packet
        // staging and draft-PR recovery. It never approves/merges maintenance.
        propose(child, ledger.api, &audit)?;
        ledger.save(child)?;
    }
    Ok(())
}

fn recover_run_cleanup(
    run: &Value,
    store: &mut dyn Checkpoints,
    provider: &mut Option<&mut dyn Provider>,
) -> Result<bool> {
    let mut pending = false;
    for mut op in store
        .jobs()?
        .into_iter()
        .filter(|op| op["kind"] == OPERATION && op["identity"]["run"] == run["key"])
    {
        pending |= recover_saved_cleanup(&mut op, store, provider)?;
    }
    Ok(pending)
}

pub(super) fn correct_target(
    run: &mut Value,
    store: &mut dyn Checkpoints,
    provider: &mut Option<&mut dyn Provider>,
    workspace: &str,
) -> Result<bool> {
    if !independent(run) || !revision::can_correct(run) {
        return Ok(false);
    }
    let Some(whole) = store.get(s(&run["whole_paper"]["plan_key"]))? else {
        return Ok(false);
    };
    if whole["kind"] != whole::KIND
        || whole["active_child"] != run["key"]
        || whole["key"] != run["identity"]["source_preparation"]["plan_key"]
        || whole["handoff_sha256"] != run["whole_paper"]["handoff_sha256"]
        || !whole["plan"]["source_preparation"].is_object()
        || whole["execution_backend"] != "cma"
        || whole["execution_workspace"] != workspace
    {
        return Ok(false);
    }
    if run["preparation_revision"].is_object() {
        let selected = store
            .get(s(&run["preparation_revision"]["key"]))?
            .ok_or_else(|| {
                Error::Dependency("selected target correction checkpoint missing".into())
            })?;
        if selected["revision_activated"] == true
            || selected["revision"]["correction"] != TARGET_CORRECTION
        {
            return Ok(false);
        }
    }
    let (backend, workspace) = backend(run, &store.jobs()?, workspace)?;
    ensure(
        !recover_run_cleanup(run, store, provider)?,
        "original target cleanup pending before bounded correction",
    )?;
    let mut selected = revision::revise(run, TARGET_CORRECTION, store)?;
    revision::activate(&mut selected, store, &backend, &workspace)?;
    *run = store
        .get(s(&run["key"]))?
        .ok_or_else(|| Error::Dependency("original corrected target checkpoint missing".into()))?;
    Ok(true)
}

fn advance_original(
    run: &mut Value,
    ledger: &mut Ledger<'_>,
    sources: &mut dyn Sources,
    provider: &mut Option<&mut dyn Provider>,
    config: &Value,
    controls: &Controls<'_>,
    fetch: &dyn Fetch,
) -> Result<()> {
    let automatic = config["whole_paper"]["new_admissions"] == true
        && sources.source_first()
        && provider.is_some();
    if automatic
        && run["kind"] == KIND
        && correct_target(run, ledger, provider, controls.workspace)?
    {
        return Ok(());
    }
    if automatic
        && run["kind"] == whole::KIND
        && run["plan"]["source_preparation"].is_object()
        && run["execution_backend"] == "cma"
        && matches!(
            s(&run["phase"]),
            "needs_repair" | "requires_source_revision"
        )
        && run["active_child"].is_null()
    {
        let plan: crate::whole_paper::Plan = serde_json::from_value(run["plan"].clone())?;
        let eligible = plan.revision.is_none()
            || run["phase"] == "requires_source_revision"
                && plan.can_revise_audit_after_mechanical();
        if eligible {
            ensure(
                !recover_run_cleanup(run, ledger, provider)?,
                "original cleanup pending before bounded source-first correction",
            )?;
            match whole::revise(run, ledger) {
                Ok(mut correction) => {
                    whole::activate_revision(&mut correction, ledger)?;
                    *run = ledger.get(s(&run["key"]))?.ok_or_else(|| {
                        Error::Dependency("original corrected parent missing".into())
                    })?;
                    return Ok(());
                }
                Err(Error::Invalid(_)) if run["phase"] == "needs_repair" => {}
                Err(error) => return Err(error),
            }
        }
    }
    if run["kind"] == KIND {
        revision::gate(run, ledger)?;
        if run["preparation_revision"].is_object() {
            return Ok(());
        }
    }
    if run["kind"] == whole::KIND
        && run["plan"]["revision"].is_object()
        && run["revision_activated"] != true
    {
        return Err(Error::Dependency("selected preparation revision awaits explicit paper-pipeline resume; no automatic replacement authoring".into()));
    }
    let prepared_child = run["kind"] == KIND
        && matches!(
            s(&run["phase"]),
            "prepared"
                | "awaiting_owner_admission"
                | "awaiting_elaboration"
                | "awaiting_discovery"
                | "published"
                | "requires_source_revision"
        );
    let terminal_whole = run["kind"] == whole::KIND
        && (run["phase"] == "prepared"
            || run["phase"] == "candidate_intake_complete"
            || (run["phase"] == "requires_source_revision" && run["active_child"].is_null()));
    if prepared_child || terminal_whole {
        // These shortcuts still own saved paid operations. Retry their exact
        // original cleanup even with fresh admissions off, without constructing
        // another intent or requiring source/planner/execution capabilities.
        let cleanup = (|| -> Result<()> {
            ensure(
                !recover_run_cleanup(run, ledger, provider)?,
                if provider.is_none() {
                    "original CMA adapter/configuration unavailable for saved cleanup; retain the original intent, output, receipts and handles"
                } else {
                    "original saved CMA cleanup pending; retain its stop/delete handles and shared capacity until completion is observed"
                },
            )
        })();
        // Owner/publication observation is independent of the producer adapter
        // and must continue even if its saved cleanup is pending/unavailable.
        if prepared_child {
            if independent(run) && run["phase"] == "prepared" && sources.source_first() {
                source_owner::advance(run, ledger, sources, controls.feed, fetch)?;
            } else {
                finish_child(run, ledger, controls, fetch)?;
            }
        }
        return cleanup;
    }
    let jobs = ledger.jobs()?;
    let (backend, workspace) = backend(run, &jobs, controls.workspace)?;
    ensure(
        provider.is_some(),
        "original CMA adapter/configuration unavailable; retain the original intent and handles",
    )?;
    let lanes = if config["execution_mode"] == "isolated" {
        Some(crate::hosted::workspaces()?)
    } else {
        None
    };
    let execution = Execution {
        backend: &backend,
        workspace: &workspace,
        work: controls.work,
        capacity: Some(
            config["authoring_concurrency"]
                .as_u64()
                .filter(|n| *n > 0)
                .ok_or_else(|| Error::Invalid("shared authoring capacity missing".into()))?,
        ),
        lanes: lanes.as_ref().map(|lanes| (config, lanes)),
    };
    let repo = if run["kind"] == whole::KIND && run["plan"]["source_preparation"].is_null() {
        Some(sources.repository(run)?)
    } else {
        None
    };
    {
        let mut gated = Admissions {
            store: ledger,
            public: fetch,
            enabled: config["whole_paper"]["new_admissions"] == true,
        };
        let p = provider.as_mut().map(|p| &mut **p as &mut dyn Provider);
        if run["kind"] == whole::KIND {
            whole::advance(run, repo.as_deref(), &mut gated, p, &execution)?;
        } else {
            advance(run, &mut gated, p, &execution)?;
        }
    }
    if run["kind"] == whole::KIND {
        if let Some(key) = run["active_child"].as_str() {
            let mut child = ledger.get(key)?.ok_or_else(|| {
                Error::Dependency("original child absent; recover it without replacement".into())
            })?;
            finish_child(&mut child, ledger, controls, fetch)?;
            whole::observe_child(run, &child, ledger)?;
            ledger.save(run)?;
        }
    } else {
        finish_child(run, ledger, controls, fetch)?;
    }
    Ok(())
}

/// CMA lane whose workspace receives NEW whole-paper sources
/// (`whole_paper.lane`, default `collection`). Saved runs keep their pins.
pub fn preparation_lane(config: &Value) -> Result<&'static str> {
    match &config["whole_paper"]["lane"] {
        Value::Null => Ok("collection"),
        Value::String(lane) if lane == "collection" => Ok("collection"),
        Value::String(lane) if lane == "external" => Ok("external"),
        _ => Err(Error::Invalid(
            "whole_paper.lane must be collection or external".into(),
        )),
    }
}

/// Configured number of source-first whole papers prepared at once.
fn source_concurrency(config: &Value) -> usize {
    config["whole_paper"]["source_concurrency"]
        .as_u64()
        .filter(|n| (1..=32).contains(n))
        .unwrap_or(1) as usize
}

fn active_source(run: &Value) -> bool {
    run["kind"] == whole::KIND
        && run["plan"]["source_preparation"].is_object()
        && matches!(
            s(&run["phase"]),
            "awaiting_preparation" | "awaiting_audit" | "awaiting_candidate_intake"
        )
}

pub fn reconcile(
    api: &mut dyn Api,
    mut provider: Option<&mut dyn Provider>,
    sources: &mut dyn Sources,
    config: &Value,
    controls: &Controls<'_>,
    fetch: &dyn Fetch,
) -> Result<Value> {
    if let Some(skipped) = skip(config, controls.apply) {
        return Ok(skipped);
    }
    crate::paper_targets::feed::Feed::new(controls.feed)?;
    let mut ledger = Ledger::new(api, s(&config["state_repository"]))?;
    // Enumeration MUST precede candidate acquisition/planning, including old
    // records created before this adapter. Unknown/opaque records stay intact.
    let originals = ledger.jobs()?;
    let mut reports = Vec::new();
    for op in originals.iter().filter(|r| r["kind"] == OPERATION) {
        if !originals.iter().any(|r| {
            r["key"] == op["identity"]["run"] && (r["kind"] == KIND || r["kind"] == whole::KIND)
        }) {
            reports.push(json!({"key":op["key"],"status":"actionable_wait",
                "gap":"Recover the original missing parent checkpoint; retain this operation/source/request/handles without reauthoring or graph adoption."}));
        }
    }
    for kind in [KIND, whole::KIND] {
        for saved in originals.iter().filter(|r| r["kind"] == kind) {
            let mut run = ledger.get(s(&saved["key"]))?.ok_or_else(|| {
                Error::Dependency("enumerated original checkpoint missing".into())
            })?;
            let result = advance_original(
                &mut run,
                &mut ledger,
                sources,
                &mut provider,
                config,
                controls,
                fetch,
            );
            reports.push(json!({"key":saved["key"],"status":if result.is_ok(){"resumed_original"}else{"actionable_wait"},
                "phase":run["phase"],"gap":result.err().map(|e| e.to_string())}));
        }
    }
    // A failed original enumeration/recovery is never a fresh-source trigger.
    // New whole sources fill the free configured source slots, in order.
    let candidates = match sources.candidates() {
        Ok(rows) => rows,
        Err(error) => {
            return Ok(json!({"schema":"mathesis.whole-paper-reconciliation.v1",
            "status":"source_facts_gap","originals":reports,"gap":error.to_string(),"proof_credit":false}))
        }
    };
    // Source-first preparation keeps a bounded number of whole papers in
    // flight. The default of one preserves the original serial slot; every
    // paid operation still passes the shared atomic capacity check.
    let source_limit = source_concurrency(config);
    let active = ledger.jobs()?.iter().filter(|r| active_source(r)).count();
    if sources.source_first() && active >= source_limit {
        return Ok(
            json!({"schema":"mathesis.whole-paper-reconciliation.v1","status":"source_slot_occupied","originals":reports,"sources":[],"source_concurrency":source_limit,"active_sources":active,"proof_credit":false}),
        );
    }
    let available = if sources.source_first() {
        source_limit - active
    } else {
        1
    };
    let mut created_sources = 0usize;
    let mut fresh = Vec::new();
    for candidate in candidates {
        let mut created = false;
        let attempt = (|| -> Result<Value> {
            let identity = source_identity(&candidate)?;
            // Exact published bindings precede legacy member comparison, so
            // recovery does not need current navigation/policy just to dedup an
            // already bound source after an unrelated deployment.
            for original in crate::github::source_reservation_order(&originals)
                .into_iter()
                .filter(|r| matches!(s(&r["kind"]), KIND | whole::KIND | OPERATION))
            {
                if sources.same_source(&candidate, original)? {
                    return Ok(
                        json!({"source":identity,"status":if original["kind"]==OPERATION{"recover_original_parent"}else{"retained_original"},"key":if original["kind"]==OPERATION{&original["identity"]["run"]}else{&original["key"]}}),
                    );
                }
            }
            if config["whole_paper"]["new_admissions"] != true {
                return Ok(json!({"source":identity,"status":"skipped_new_admissions_disabled"}));
            }
            ensure(
                config["whole_paper"]["backend"] == "cma",
                "new whole source requires the existing configured CMA adapter",
            )?;
            ensure(
                provider.is_some() && !controls.workspace.is_empty(),
                "configured provider/workspace capability missing; no new whole job admitted",
            )?;
            let mut run = sources.plan(&candidate)?;
            ensure(
                run["kind"] == whole::KIND,
                "source loader did not return an existing whole plan",
            )?;
            // Base/registry/policy are deliberately absent from this binding.
            // Ledger::jobs, rather than another dedup store, preserves it.
            run["published_source"] = identity.clone();
            run["execution_backend"] = json!("cma");
            run["execution_workspace"] = json!(controls.workspace);
            // Count other in-flight sources inside the atomic reservation so a
            // concurrent run cannot exceed the configured source slots.
            let mut other_active = 0usize;
            if let Some(existing) = ledger.reserve_source(&run, &mut |original| {
                if !matches!(s(&original["kind"]), KIND | whole::KIND | OPERATION) {
                    return Ok(false);
                }
                if sources.source_first()
                    && active_source(original)
                    && original["published_source"] != identity
                {
                    other_active += 1;
                    if other_active >= source_limit {
                        return Err(Error::Dependency(
                            "other source-first preparations occupy every configured source slot"
                                .into(),
                        ));
                    }
                }
                sources.same_source(&candidate, original)
            })? {
                if existing["key"] == run["key"] {
                    ensure(
                        existing["plan"] == run["plan"],
                        "same-key original plan differs",
                    )?;
                }
                return Ok(
                    json!({"source":identity,"status":if existing["kind"]==OPERATION{"recover_original_parent"}else{"retained_original"},"key":if existing["kind"]==OPERATION{&existing["identity"]["run"]}else{&existing["key"]}}),
                );
            }
            created = true;
            advance_original(
                &mut run,
                &mut ledger,
                sources,
                &mut provider,
                config,
                controls,
                fetch,
            )?;
            Ok(
                json!({"source":identity,"status":"selected_new_source","key":run["key"],"phase":run["phase"]}),
            )
        })();
        fresh.push(attempt.unwrap_or_else(|error| {
            json!({"work":candidate["work"],
            "status":"source_or_capability_gap","gap":error.to_string()})
        }));
        if created {
            created_sources += 1;
            if created_sources >= available {
                break;
            }
        }
    }
    Ok(
        json!({"schema":"mathesis.whole-paper-reconciliation.v1","status":"reconciled",
        "originals":reports,"sources":fresh,"new_admissions":config["whole_paper"]["new_admissions"] == true,
        "publication":"ordinary_sealed_publisher","proof_credit":false}),
    )
}

#[cfg(test)]
mod tests;
