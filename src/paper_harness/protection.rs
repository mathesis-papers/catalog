//! One authenticated, single-use repository settings operation for the initial
//! paper harness. Existing paper policies are never repaired or replaced here.
use super::*;

pub const MARKER: &str = ".mathesis/paper-harness-protection.json";
const SCHEMA: &str = "mathesis.paper-harness-protection.v1";
const NAME: &str = "Mathesis paper proof";
const ACTIONS: u64 = 15368;

pub struct Protection {
    pub remote: State,
    pub intent: Vec<u8>,
    pub preserve_harness: bool,
}

pub(crate) fn desired(actor: u64) -> Value {
    json!({"name":NAME,"target":"branch","enforcement":"active",
        "bypass_actors":[
            {"actor_id":actor,"actor_type":"Integration","bypass_mode":"always"},
            {"actor_id":5,"actor_type":"RepositoryRole","bypass_mode":"always"}],
        "conditions":{"ref_name":{"include":["~DEFAULT_BRANCH"],"exclude":[]}},
        "rules":[{"type":"required_status_checks","parameters":{
            "required_status_checks":[{"context":NAME,"integration_id":ACTIONS}],
            "strict_required_status_checks_policy":true,"do_not_enforce_on_create":false}}]})
}

fn check_rule(rule: &Value, payload: &Value) -> Result<()> {
    let mut actual = rule.clone();
    let keys = [
        "name",
        "target",
        "enforcement",
        "bypass_actors",
        "conditions",
        "rules",
    ];
    actual
        .as_object_mut()
        .ok_or_else(|| Error::Invalid("invalid paper protection rule".into()))?
        .retain(|key, _| keys.contains(&key.as_str()));
    // Provider data is untrusted. Reject custom/empty policies before indexing.
    let rules = actual
        .get_mut("rules")
        .and_then(Value::as_array_mut)
        .filter(|rules| rules.len() == 1)
        .ok_or_else(|| {
            Error::Invalid("existing paper protection has a different rule set".into())
        })?;
    let parameters = rules[0]
        .get_mut("parameters")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| Error::Invalid("invalid existing paper protection parameters".into()))?;
    // GitHub may omit this false default. An explicit null is not an omission.
    parameters
        .entry("do_not_enforce_on_create")
        .or_insert(json!(false));
    if let Some(actors) = actual["bypass_actors"].as_array_mut() {
        actors.sort_by_key(|actor| s(&actor["actor_type"]).to_owned());
    }
    let mut expected = payload.clone();
    expected["bypass_actors"]
        .as_array_mut()
        .unwrap()
        .sort_by_key(|actor| s(&actor["actor_type"]).to_owned());
    ensure(
        actual == expected,
        "existing paper protection differs; retain the owner's policy",
    )
}

pub(crate) fn existing(api: &mut dyn Api, repo: &str, payload: &Value) -> Result<Option<u64>> {
    let prefix = format!("/repos/{ORG}/{repo}");
    ensure(
        api.call(
            "GET",
            &format!("{prefix}/branches/main/protection"),
            None,
            true,
        )?
        .is_none(),
        "existing classic protection requires owner maintenance; it is not changed by bootstrap",
    )?;
    let listed = api
        .call(
            "GET",
            &format!("{prefix}/rulesets?includes_parents=true&per_page=100"),
            None,
            false,
        )?
        .ok_or_else(|| Error::Invalid("missing paper ruleset inventory".into()))?;
    let rules = listed
        .as_array()
        .ok_or_else(|| Error::Invalid("invalid paper ruleset inventory".into()))?;
    ensure(
        rules.len() < 100,
        "paper protection inventory exceeds its bound",
    )?;
    if rules.is_empty() {
        return Ok(None);
    }
    ensure(
        rules.len() == 1,
        "multiple or inherited paper rulesets require owner maintenance",
    )?;
    let row = &rules[0];
    ensure(
        row["name"] == NAME && row["source_type"] == "Repository",
        "existing or inherited paper policy is not the initial Mathesis rule",
    )?;
    let id = row["id"]
        .as_u64()
        .filter(|id| *id > 0)
        .ok_or_else(|| Error::Invalid("paper rule has no provider identity".into()))?;
    let rule = api
        .call("GET", &format!("{prefix}/rulesets/{id}"), None, false)?
        .ok_or_else(|| Error::Invalid("paper rule disappeared".into()))?;
    ensure(
        rule["id"] == id,
        "paper protection provider identity changed",
    )?;
    check_rule(&rule, payload)?;
    Ok(Some(id))
}

pub(crate) fn readback(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    payload: &Value,
) -> Result<()> {
    ensure(
        existing(api, repo, payload)?.is_some(),
        "initial paper protection is not yet visible; retain its original intent",
    )?;
    let prefix = format!("/repos/{ORG}/{repo}");
    let branch = api
        .call("GET", &format!("{prefix}/branches/main"), None, false)?
        .ok_or_else(|| Error::Invalid("new paper default branch disappeared".into()))?;
    ensure(
        branch["protected"] == true && branch["commit"]["sha"] == remote.parent,
        "new paper protection or branch advanced; reconcile the original intent",
    )?;
    let rules = api
        .call("GET", &format!("{prefix}/rules/branches/main"), None, false)?
        .ok_or_else(|| Error::Invalid("missing effective paper protection".into()))?;
    ensure(
        rules.as_array().is_some_and(|rules| {
            rules.len() == 1
                && rules[0]["type"] == "required_status_checks"
                && rules[0]["parameters"]["strict_required_status_checks_policy"] == true
                && rules[0]["parameters"]["required_status_checks"]
                    == payload["rules"][0]["parameters"]["required_status_checks"]
        }),
        "effective paper protection lacks the strict GitHub Actions proof check",
    )
}

/// Policy cutover only: authenticate the original protected bootstrap without
/// changing its intent, rules, targets or contributions.
pub(super) fn authenticate_installed(
    bootstrap: &Bootstrap,
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    actor: u64,
) -> Result<()> {
    let payload = desired(actor);
    let expected = packed(&json!({"schema":SCHEMA,"state":"create_attempted",
        "repository":format!("{ORG}/{repo}"),"branch":"main",
        "bootstrap_sha256":digest(&bootstrap.record),"app_actor":actor,"ruleset":payload}));
    let entry = remote.entries.get(MARKER).ok_or_else(|| {
        Error::Invalid("Actions policy requires the original paper protection receipt".into())
    })?;
    ensure(
        entry["type"] == "blob" && entry["mode"] == "100644" && api.blob(repo, entry)? == expected,
        "Actions policy protection receipt differs; retain owner settings",
    )?;
    readback(api, repo, remote, &payload)
}

impl Bootstrap {
    fn original_protected_bootstrap(
        &self,
        api: &mut dyn Api,
        repo: &str,
        remote: &State,
        created: bool,
    ) -> Result<Option<Self>> {
        let Some(entry) = remote.entries.get(super::MARKER) else {
            return Ok(None);
        };
        if entry["sha"] == blob_sha(&packed(&self.record)) {
            return Ok(None);
        }
        ensure(
            !created
                && entry["type"] == "blob"
                && entry["mode"] == "100644"
                && remote.entries.contains_key(MARKER)
                && remote.entries.contains_key("paper.json"),
            "existing paper has a different initial harness receipt; retain owner files",
        )?;
        let bytes = api.blob(repo, entry)?;
        let record: Value = serde_json::from_slice(&bytes)?;
        let revision = s(&record["harness_revision"]);
        ensure(
            record["manuscript"] == self.record["manuscript"]
                && revision != s(&self.record["harness_revision"]),
            "existing paper bootstrap differs from the staged manuscript or harness; retain owner files",
        )?;
        let expected = Self::for_manuscript(
            self.record["manuscript"].clone(),
            &format!("{ORG}/{repo}"),
            revision,
        )?;
        ensure(
            bytes == packed(&expected.record),
            "existing paper bootstrap differs from its original native harness; retain owner files",
        )?;
        Ok(Some(expected))
    }

    fn protection_source(&self, api: &mut dyn Api, repo: &str, remote: &State) -> Result<()> {
        if let Some(entry) = remote.entries.get("paper.json") {
            let paper: Value = serde_json::from_slice(&api.blob(repo, entry)?)?;
            let original = &self.record["manuscript"];
            ensure(
                entry["type"] == "blob"
                    && entry["mode"] == "100644"
                    && paper["work"]["work"] == original["work"]
                    && paper["work"]["current_version"] == original["version"]
                    && format!("{ORG}/{}", s(&paper["work"]["repository_name"]))
                        == s(&original["repository"])
                    && ["pdf", "source"]
                        .iter()
                        .all(|kind| paper["files"][kind]["sha256"] == original["sha256"][kind]),
                "initial paper manuscript changed before protection; retain its original bootstrap",
            )?;
            for kind in ["pdf", "source"] {
                let descriptor = &paper["files"][kind];
                if descriptor.is_null() && kind == "source" {
                    continue;
                }
                let path = descriptor["original_path"]
                    .as_str()
                    .or_else(|| descriptor["path"].as_str())
                    .ok_or_else(|| Error::Invalid("initial paper asset path missing".into()))?;
                safe_path(path)?;
                let file = remote
                    .entries
                    .get(path)
                    .ok_or_else(|| Error::Invalid("initial paper asset missing".into()))?;
                ensure(
                    file["type"] == "blob"
                        && file["mode"] == "100644"
                        && sha(&api.blob(repo, file)?) == original["sha256"][kind],
                    "initial paper asset bytes or mode changed before protection",
                )?;
            }
        }
        Ok(())
    }
    fn empty_for_protection(&self, api: &mut dyn Api, repo: &str, remote: &State) -> Result<()> {
        if let Some(entry) = remote.entries.get("lean/targets.json") {
            let registry: Value = serde_json::from_slice(&api.blob(repo, entry)?)?;
            ensure(
                registry["targets"]
                    .as_object()
                    .is_some_and(|targets| targets.is_empty()),
                "paper targets already exist; initial protection cannot be installed or repaired",
            )?;
        }
        Ok(())
    }
    pub fn protect_remote(
        &self,
        api: &mut dyn Api,
        repo: &str,
        mut remote: State,
        info: &Value,
        actor: u64,
        created: bool,
    ) -> Result<Protection> {
        ensure(
            actor > 0 && remote.branch == "main" && info["default_branch"] == "main",
            "new paper protection requires its authenticated App and exact default branch",
        )?;
        let original = self.original_protected_bootstrap(api, repo, &remote, created)?;
        let bootstrap = original.as_ref().unwrap_or(self);
        let preserve_harness = bootstrap.preserve_remote(api, repo, &remote, info, created)?;
        bootstrap.protection_source(api, repo, &remote)?;
        let payload = desired(actor);
        let intent = packed(&json!({"schema":SCHEMA,"state":"create_attempted",
            "repository":format!("{ORG}/{repo}"),"branch":"main",
            "bootstrap_sha256":digest(&bootstrap.record),"app_actor":actor,"ruleset":payload}));
        let rule = existing(api, repo, &payload)?;
        let prior = remote.entries.get(MARKER);
        if let Some(entry) = prior {
            ensure(
                entry["type"] == "blob"
                    && entry["mode"] == "100644"
                    && api.blob(repo, entry)? == intent,
                "original paper protection intent differs; owner maintenance required",
            )?;
            ensure(rule.is_some(),
                "original paper ruleset creation remains uncertain; inspect its saved intent without another POST")?;
            readback(api, repo, &remote, &payload)?;
            return Ok(Protection {
                remote,
                intent,
                preserve_harness,
            });
        }
        ensure(
            original.is_none(),
            "historical paper bootstrap requires its original protection intent",
        )?;
        ensure(
            rule.is_none(),
            "existing paper rule has no original bootstrap intent; retain owner policy",
        )?;
        self.empty_for_protection(api, repo, &remote)?;
        let branch = api
            .call(
                "GET",
                &format!("/repos/{ORG}/{repo}/branches/main"),
                None,
                false,
            )?
            .ok_or_else(|| Error::Invalid("missing new paper default branch".into()))?;
        ensure(
            branch["protected"] == false && branch["commit"]["sha"] == remote.parent,
            "new paper has existing protection or a changed default branch",
        )?;
        // The durable marker is single-use, even if the following response is
        // lost. Only the caller winning this exact CAS may attempt the POST.
        let mut nonce = [0u8; 32];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut nonce).map_err(
            |_| Error::Dependency("paper protection transition entropy unavailable".into()),
        )?;
        let receipt = api.sync(
            repo,
            &BTreeMap::from([(MARKER.into(), intent.clone())]),
            &|path| path == MARKER,
            &format!(
                "Record initial paper protection intent\n\nTransition: {}",
                sha(&nonce)
            ),
            Some(remote),
            &BTreeMap::new(),
        )?;
        remote = api.state(repo)?;
        full_sha(s(&receipt["after"]))?;
        ensure(
            remote.branch == "main" && remote.parent == receipt["after"],
            "paper default branch or commit changed after the protection intent; preserve owner work",
        )?;
        let saved = remote
            .entries
            .get(MARKER)
            .ok_or_else(|| Error::Uncertain("paper protection intent ref not observed".into()))?;
        ensure(
            saved["sha"] == blob_sha(&intent)
                && saved["mode"] == "100644"
                && saved["type"] == "blob",
            "paper protection intent ref changed before its one settings request",
        )?;
        self.preserve_remote(api, repo, &remote, info, created)?;
        self.protection_source(api, repo, &remote)?;
        self.empty_for_protection(api, repo, &remote)?;
        if existing(api, repo, &payload)?.is_none() {
            api.call(
                "POST",
                &format!("/repos/{ORG}/{repo}/rulesets"),
                Some(&payload),
                false,
            )?;
        }
        readback(api, repo, &remote, &payload)?;
        Ok(Protection {
            remote,
            intent,
            preserve_harness,
        })
    }
}

#[cfg(test)]
mod tests;
