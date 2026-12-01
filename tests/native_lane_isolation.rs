use mathesis_catalog_control::{
    common::{Error, Result},
    hosted,
    provider::Provider,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Default)]
struct Cma {
    aliased: bool,
    creates: usize,
    facts: Vec<String>,
}
impl Provider for Cma {
    fn facts(&mut self, _: &str, workspace: &str) -> Result<String> {
        self.facts.push(workspace.into());
        Ok(if self.aliased { "same" } else { workspace }.into())
    }
    fn call(
        &mut self,
        _: &str,
        method: &str,
        path: &str,
        _: Option<&[u8]>,
        _: Option<&str>,
        _: bool,
    ) -> Result<Option<Value>> {
        assert_eq!((method, path), ("POST", "/api/v1/agents"));
        self.creates += 1;
        Err(Error::Uncertain(
            "original create response unavailable".into(),
        ))
    }
}
fn workspaces() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("collection".into(), "wks_collection".into()),
        ("external".into(), "wks_external".into()),
    ])
}
fn intent(lane: &str) -> Value {
    json!({"schema":"mathesis.cma-content.v1","phase":"intent","lane":lane,
        "idempotency_key":"original-key","request":{"workspace_id":format!("wks_{lane}")}})
}
#[test]
fn first_admission_checks_actual_sandboxes_in_both_lanes_before_creation() {
    for lane in ["collection", "external"] {
        let mut cma = Cma {
            aliased: true,
            ..Default::default()
        };
        let mut state = intent(lane);
        let mut saves = 0;
        let error = hosted::reconcile_provider(
            &mut cma,
            &mut state,
            &mut |_| {
                saves += 1;
                Ok(())
            },
            &json!({"execution_mode":"isolated"}),
            &workspaces(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("distinct sandboxes"));
        assert_eq!(cma.creates, 0);
        assert_eq!(cma.facts.len(), 2);
        assert_eq!(saves, 0);
        assert_eq!(state, intent(lane));
    }
}
#[test]
fn separate_lanes_keep_the_original_intent_and_uncertain_operation() {
    let mut cma = Cma::default();
    let mut state = intent("external");
    let mut saved = Vec::new();
    let error = hosted::reconcile_provider(
        &mut cma,
        &mut state,
        &mut |s| {
            saved.push(s.clone());
            Ok(())
        },
        &json!({"execution_mode":"isolated"}),
        &workspaces(),
    )
    .unwrap_err();
    assert!(matches!(error, Error::Uncertain(_)));
    assert_eq!(cma.creates, 1);
    assert_eq!(cma.facts, ["wks_external", "wks_collection"]);
    assert_eq!(saved[0]["sandbox"], "wks_external");
    assert_eq!(state["phase"], "intent");
    assert_eq!(state["idempotency_key"], "original-key");
}
#[test]
fn missing_peer_registration_never_disables_isolation() {
    let mut cma = Cma::default();
    let mut state = intent("collection");
    let error = hosted::reconcile_provider(
        &mut cma,
        &mut state,
        &mut |_| Ok(()),
        &json!({"execution_mode":"isolated"}),
        &BTreeMap::new(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("missing external workspace"));
    assert_eq!(cma.creates, 0);
    assert!(cma.facts.is_empty());
}
#[test]
fn explicit_shared_mode_preserves_existing_recovery_contract() {
    let mut cma = Cma {
        aliased: true,
        ..Default::default()
    };
    let mut state = intent("collection");
    let error = hosted::reconcile_provider(
        &mut cma,
        &mut state,
        &mut |_| Ok(()),
        &json!({"execution_mode":"shared"}),
        &workspaces(),
    )
    .unwrap_err();
    assert!(matches!(error, Error::Uncertain(_)));
    assert_eq!(cma.creates, 1);
    assert_eq!(cma.facts, ["wks_collection"]);
}

#[test]
fn source_operations_use_the_same_physical_fence_without_rewriting_their_request() {
    let mut cma = Cma {
        aliased: true,
        ..Default::default()
    };
    let mut state = intent("collection");
    state.as_object_mut().unwrap().remove("lane");
    state["kind"] = json!("mathesis.paper-preparation.v1");
    let original = state.clone();
    let error = hosted::reconcile_provider(
        &mut cma,
        &mut state,
        &mut |_| panic!("aliased source lane must not save or create"),
        &json!({"execution_mode":"isolated"}),
        &workspaces(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("distinct sandboxes"));
    assert_eq!(cma.creates, 0);
    assert_eq!(cma.facts, ["wks_collection", "wks_external"]);
    assert_eq!(state, original);
}
