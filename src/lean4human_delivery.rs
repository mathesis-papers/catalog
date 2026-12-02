//! Immutable external delivery, owned by Mathesis Catalog. Separate from publication.
use crate::{common::*, github::Http, paper_targets};
use fs2::FileExt;
use serde_json::{json, Value};
use std::{fs, path::Path};

const SCHEMA: &str = "mathesis.source-delivery.v1";
const MAX_PACKET: usize = 256 * 1024;
const MAX_RECEIPT: usize = 1024 * 1024;

fn key(packet: &Value) -> Result<String> {
    let identity = &packet["identity"];
    ensure(
        packet["schema"] == SCHEMA && identity["producer"] == "mathesis",
        "unexpected delivery schema or producer",
    )?;
    for field in ["workId", "sourceVersion", "claimId"] {
        ensure(
            !s(&identity[field]).is_empty(),
            "incomplete delivery identity",
        )?;
    }
    ensure(
        identity["deliveryRevision"]
            .as_u64()
            .is_some_and(|n| n > 0 && n <= u32::MAX as u64),
        "invalid delivery revision",
    )?;
    let tuple = json!([
        SCHEMA,
        identity["producer"],
        identity["workId"],
        identity["sourceVersion"],
        identity["claimsRevision"],
        identity["claimId"],
        identity["deliveryRevision"]
    ]);
    Ok(sha(&serde_json::to_vec(&tuple)?))
}

fn uuid(id: &str) -> Result<()> {
    ensure(
        matches(
            r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$",
            id,
        ),
        "expected configured NyxID UUID",
    )
}

fn lock(directory: &Path) -> Result<fs::File> {
    fs::create_dir_all(directory)?;
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join("delivery.lock"))?;
    file.try_lock_exclusive()
        .map_err(|_| Error::Conflict("another delivery worker owns this state".into()))?;
    Ok(file)
}

pub fn prepare(
    root: &Path,
    directory: &Path,
    identity: &str,
    service_id: &str,
    connection_id: &str,
) -> Result<Value> {
    uuid(service_id)?;
    uuid(connection_id)?;
    let packet = paper_targets::delivery_packet(root, identity)?;
    let external_key = key(&packet)?;
    let bytes = serde_json::to_vec(&packet)?;
    ensure(
        bytes.len() <= MAX_PACKET,
        "source delivery exceeds receiver body bound",
    )?;
    let directory = directory.join(&external_key);
    let _lock = lock(&directory)?;
    let request = directory.join("request.json");
    let saved = directory.join("state.json");
    if request.exists() {
        ensure(
            read_cap(&request, MAX_PACKET)? == bytes,
            "existing immutable delivery packet differs",
        )?;
    }
    if saved.exists() {
        let state = read(&saved)?;
        validate_state(&state, &external_key, &bytes)?;
        ensure(
            state["serviceId"] == service_id && state["connectionId"] == connection_id,
            "delivery destination differs",
        )?;
        return Ok(state);
    }
    atomic(&request, &bytes)?;
    let state = json!({"schema":SCHEMA,"externalKey":external_key,"requestDigest":sha(&bytes),"identity":packet["identity"],"serviceId":service_id,"connectionId":connection_id,"status":"awaiting_downstream","preparedAt":now()});
    write(&saved, &state)?;
    Ok(state)
}

fn validate_state(state: &Value, external_key: &str, bytes: &[u8]) -> Result<()> {
    let packet: Value = serde_json::from_slice(bytes)?;
    ensure(
        key(&packet)? == external_key
            && state["schema"] == SCHEMA
            && state["externalKey"] == external_key
            && state["requestDigest"] == sha(bytes)
            && state["identity"] == packet["identity"],
        "saved immutable delivery state differs",
    )?;
    uuid(s(&state["serviceId"]))?;
    uuid(s(&state["connectionId"]))
}

fn current_source(root: &Path, state: &Value) -> Result<()> {
    let packet = paper_targets::delivery_packet(root, s(&state["identity"]["claimId"]))?;
    ensure(
        key(&packet)? == state["externalKey"]
            && sha(&serde_json::to_vec(&packet)?) == state["requestDigest"],
        "current source evidence changed; retain original delivery and reconcile separately",
    )
}

trait Receiver {
    fn call(
        &self,
        method: &str,
        state: &Value,
        recovery: bool,
        body: Option<&[u8]>,
    ) -> Result<Option<Vec<u8>>>;
}

struct NyxId {
    http: Http,
    token: String,
}
impl Receiver for NyxId {
    fn call(
        &self,
        method: &str,
        state: &Value,
        recovery: bool,
        body: Option<&[u8]>,
    ) -> Result<Option<Vec<u8>>> {
        let suffix = if recovery { "/recover" } else { "" };
        let url = format!("https://api.nyxid.ai/api/v1/proxy/{}/api/v1/source-deliveries/{}{suffix}?_nyxid_via={}", s(&state["serviceId"]), s(&state["externalKey"]), s(&state["connectionId"]));
        self.http.request(
            "Lean4Human",
            method,
            &url,
            Some(&self.token),
            body,
            None,
            MAX_RECEIPT,
            method == "GET",
        )
    }
}

fn observe(directory: &Path, state: &mut Value, bytes: &[u8], packet: &Value) -> Result<()> {
    let receipt: Value = serde_json::from_slice(bytes)?;
    ensure(
        receipt["externalKey"] == state["externalKey"]
            && receipt["requestDigest"] == state["requestDigest"]
            && receipt["identity"] == state["identity"],
        "receiver receipt does not match frozen delivery",
    )?;
    let problem = &receipt["problem"];
    ensure(
        matches(r"^L4H-[0-9]{6,19}$", s(&problem["number"]))
            && matches(r"^[a-f0-9]{24}$", s(&problem["id"]))
            && problem["content"]["leanStatement"] == packet["content"]["leanStatement"],
        "receiver numbered target differs",
    )?;
    if let Some(previous) = state.get("receipt") {
        ensure(
            previous["problem"]["number"] == problem["number"]
                && previous["problem"]["id"] == problem["id"],
            "receiver changed permanent problem identity",
        )?;
        ensure(
            previous["problem"]["stage"] != "ready"
                || previous["problem"]["target"] == problem["target"]
                    && problem["stage"] == "ready",
            "receiver regressed admitted target identity",
        )?;
        ensure(
            arr(&previous["results"])
                .iter()
                .all(|result| arr(&receipt["results"]).contains(result)),
            "receiver regressed original verified outcome evidence",
        )?;
        if previous["problem"]["repository"]["id"].is_string() {
            ensure(
                previous["problem"]["repository"]["id"] == problem["repository"]["id"],
                "receiver changed provider repository identity",
            )?;
        }
    }
    let stage = s(&problem["stage"]);
    ensure(
        ["queued", "provisioning", "failed", "ready"].contains(&stage),
        "unknown receiver stage",
    )?;
    if stage == "ready" {
        let target = &problem["target"];
        ensure(
            target["digest"] == packet["sourceEvidence"]["targetDigest"]
                && target["kind"] == packet["sourceEvidence"]["targetKind"]
                && target["environment"] == packet["sourceEvidence"]["environment"]
                && matches(r"^[0-9]+$", s(&problem["repository"]["id"]))
                && full_sha(s(&target["baselineSha"])).is_ok()
                && target["admissionPullRequest"]
                    .as_u64()
                    .is_some_and(|n| n > 0)
                && target["elaborationRunId"].as_u64().is_some_and(|n| n > 0),
            "receiver ready claim lacks exact target and admission binding",
        )?;
    }
    // Keep delivery status distinct from verification or library integration. The
    // consumer must independently validate receipts before assigning Mathesis credit.
    let response_digest = sha(bytes);
    let history = directory
        .join("receipts")
        .join(format!("{response_digest}.json"));
    if !history.exists() {
        atomic(&history, bytes)?;
    }
    state["status"] = json!("accepted");
    state["receiptDigest"] = json!(response_digest);
    state["receipt"] = receipt;
    state["observedAt"] = json!(now());
    Ok(())
}

fn sync(
    receiver: &dyn Receiver,
    directory: &Path,
    mut state: Value,
    bytes: &[u8],
    allow_submit: bool,
    allow_recover: bool,
) -> Result<Value> {
    let packet: Value = serde_json::from_slice(bytes)?;
    let saved = directory.join("state.json");
    let read = receiver.call("GET", &state, false, None)?;
    let receipt = match read {
        Some(receipt) => receipt,
        None if allow_submit && state.get("receipt").is_none() => {
            state["status"] = json!("delivery_unknown");
            write(&saved, &state)?;
            receiver
                .call("PUT", &state, false, Some(bytes))?
                .ok_or_else(|| Error::Uncertain("delivery acceptance response absent".into()))?
        }
        None if state.get("receipt").is_some() => {
            return Err(Error::Uncertain(
                "accepted delivery absent from receiver readback".into(),
            ))
        }
        None => return Ok(state),
    };
    observe(directory, &mut state, &receipt, &packet)?;
    write(&saved, &state)?;
    if allow_recover && state["receipt"]["problem"]["stage"] != "ready" {
        state["recoveryPending"] = json!(true);
        write(&saved, &state)?;
        let receipt = receiver
            .call("POST", &state, true, None)?
            .ok_or_else(|| Error::Uncertain("recovery response absent".into()))?;
        observe(directory, &mut state, &receipt, &packet)?;
        state["recoveryPending"] = json!(false);
        write(&saved, &state)?;
    }
    Ok(state)
}

pub fn run(root: &Path, directory: &Path, external_key: &str, apply: bool) -> Result<Value> {
    ensure(
        matches(r"^[0-9a-f]{64}$", external_key),
        "invalid delivery key",
    )?;
    let directory = directory.join(external_key);
    let _lock = lock(&directory)?;
    let bytes = read_cap(&directory.join("request.json"), MAX_PACKET)?;
    let state = read(&directory.join("state.json"))?;
    validate_state(&state, external_key, &bytes)?;
    if apply {
        current_source(root, &state)?;
    }
    let token = std::env::var("MATHESIS_LEAN4HUMAN_NYXID_TOKEN")
        .map_err(|_| Error::Dependency("configured Lean4Human NyxID credential required".into()))?;
    ensure(!token.is_empty(), "missing Lean4Human NyxID credential")?;
    sync(
        &NyxId {
            http: Http::new()?,
            token,
        },
        &directory,
        state,
        &bytes,
        apply,
        apply,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::VecDeque};

    struct MockReceiver {
        calls: RefCell<Vec<String>>,
        answers: RefCell<VecDeque<Result<Option<Vec<u8>>>>>,
        request: Vec<u8>,
    }
    impl Receiver for MockReceiver {
        fn call(
            &self,
            method: &str,
            _: &Value,
            recovery: bool,
            body: Option<&[u8]>,
        ) -> Result<Option<Vec<u8>>> {
            self.calls.borrow_mut().push(method.into());
            assert_eq!(recovery, method == "POST");
            if method == "PUT" {
                assert_eq!(body.unwrap(), self.request);
            }
            self.answers.borrow_mut().pop_front().unwrap()
        }
    }
    fn packet() -> Value {
        json!({"schema":SCHEMA,"identity":{"producer":"mathesis","workId":"paper","sourceVersion":"2","claimsRevision":null,"claimId":"repo/paper/claim","deliveryRevision":1},"content":{"leanStatement":"import Mathlib\n"},"sourceEvidence":{"targetDigest":"a".repeat(64),"targetKind":"written-result","environment":{"lean_toolchain":"example"}}})
    }
    fn accepted(packet: &Value, state: &Value) -> Value {
        json!({"externalKey":state["externalKey"],"identity":state["identity"],"requestDigest":state["requestDigest"],"problem":{"id":"b".repeat(24),"number":"L4H-000001","stage":"queued","content":packet["content"],"repository":null,"target":null},"results":[]})
    }
    #[test]
    fn response_loss_reconciles_same_key_without_second_creation() {
        let packet = packet();
        let request = serde_json::to_vec(&packet).unwrap();
        let mut state = json!({"schema":SCHEMA,"externalKey":key(&packet).unwrap(),"identity":packet["identity"],"requestDigest":sha(&request),"status":"awaiting_downstream"});
        let directory = tempfile::tempdir().unwrap();
        let receipt = accepted(&packet, &state);
        let first = MockReceiver {
            calls: RefCell::new(Vec::new()),
            answers: RefCell::new(VecDeque::from([
                Ok(None),
                Err(Error::Uncertain("lost acceptance response".into())),
            ])),
            request: request.clone(),
        };
        assert!(sync(
            &first,
            directory.path(),
            state.clone(),
            &request,
            true,
            true
        )
        .is_err());
        state = read(&directory.path().join("state.json")).unwrap();
        assert_eq!(state["status"], "delivery_unknown");
        let retry = MockReceiver {
            calls: RefCell::new(Vec::new()),
            answers: RefCell::new(VecDeque::from([
                Ok(Some(serde_json::to_vec(&receipt).unwrap())),
                Ok(Some(serde_json::to_vec(&receipt).unwrap())),
            ])),
            request: request.clone(),
        };
        let state = sync(&retry, directory.path(), state, &request, true, true).unwrap();
        assert_eq!(retry.calls.into_inner(), ["GET", "POST"]);
        assert_eq!(state["status"], "accepted");
        assert_eq!(state["receipt"], receipt);
        assert!(directory
            .path()
            .join("receipts")
            .join(format!("{}.json", state["receiptDigest"].as_str().unwrap()))
            .exists());
    }
    #[test]
    fn receipt_identity_or_ready_mismatch_withholds_readback() {
        let packet = packet();
        let request = serde_json::to_vec(&packet).unwrap();
        let mut state = json!({"schema":SCHEMA,"externalKey":key(&packet).unwrap(),"identity":packet["identity"],"requestDigest":sha(&request),"status":"awaiting_downstream"});
        let directory = tempfile::tempdir().unwrap();
        let mut receipt = accepted(&packet, &state);
        receipt["requestDigest"] = json!("changed");
        assert!(observe(
            directory.path(),
            &mut state,
            &serde_json::to_vec(&receipt).unwrap(),
            &packet
        )
        .is_err());
        receipt["requestDigest"] = state["requestDigest"].clone();
        receipt["problem"]["stage"] = json!("ready");
        assert!(observe(
            directory.path(),
            &mut state,
            &serde_json::to_vec(&receipt).unwrap(),
            &packet
        )
        .is_err());
        assert_eq!(state["status"], "awaiting_downstream");
    }
}
