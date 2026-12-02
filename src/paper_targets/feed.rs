//! Bounded transport for paper targets. Version 2 shares complete repository
//! location packets across rows; consumers hydrate only the selected target.
use super::*;

pub(crate) const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_TARGETS: usize = 10_000;
const V1: &str = "mathesis.paper-targets-index.v1";
const V2: &str = "mathesis.paper-targets-index.v2";

pub(crate) fn read(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&read_cap(path, MAX_BYTES)?)?)
}

pub(crate) struct Feed<'a> {
    rows: &'a [Value],
    locations: Option<&'a serde_json::Map<String, Value>>,
}

impl<'a> Feed<'a> {
    pub(crate) fn new(document: &'a Value) -> Result<Self> {
        let rows = document["targets"]
            .as_array()
            .ok_or_else(|| Error::Invalid("paper target feed has no targets array".into()))?;
        ensure(
            rows.len() <= MAX_TARGETS,
            "paper target feed exceeds target count",
        )?;
        let locations = match s(&document["schema"]) {
            V1 => {
                ensure(
                    document.get("repository_locations").is_none(),
                    "v1 feed cannot carry a location table",
                )?;
                None
            }
            V2 => Some(object(&document["repository_locations"])?),
            _ => return Err(Error::Invalid("unsupported publication feed".into())),
        };
        if let Some(locations) = locations {
            for (key, packet) in locations {
                ensure(
                    matches(r"^[0-9a-f]{64}$", key)
                        && packet.is_object()
                        && compact_digest(packet) == *key,
                    "repository location table digest differs",
                )?;
            }
        }
        let mut used = BTreeSet::new();
        for row in rows {
            ensure(row.is_object(), "paper target feed row must be an object")?;
            let reference = row.get("repository_location_ref");
            if let Some(locations) = locations {
                ensure(
                    row.get("repository_location").is_none(),
                    "mixed inline and referenced repository locations",
                )?;
                if let Some(reference) = reference {
                    let key = reference.as_str().ok_or_else(|| {
                        Error::Invalid("invalid repository location reference".into())
                    })?;
                    let packet = locations.get(key).ok_or_else(|| {
                        Error::Invalid("missing referenced repository location".into())
                    })?;
                    ensure(
                        row["registry_revision"] == packet["checked_revision"]
                            && row["repository_url"]
                                == format!(
                                    "https://github.com/{}",
                                    s(&packet["repository"]["full_name"])
                                )
                            && row["identity"]
                                == format!(
                                    "{}/{}",
                                    s(&packet["continuity"]["origin_repository"]),
                                    s(&row["id"])
                                ),
                        "referenced repository location differs from its target",
                    )?;
                    used.insert(key);
                } else {
                    let name = s(&row["repository_url"])
                        .strip_prefix("https://github.com/")
                        .filter(|name| repository(name))
                        .ok_or_else(|| Error::Invalid("invalid v2 target repository".into()))?;
                    ensure(
                        !s(&row["id"]).is_empty()
                            && row["identity"] == format!("{name}/{}", s(&row["id"])),
                        "repository location reference required for migrated target",
                    )?;
                }
            } else {
                ensure(
                    reference.is_none(),
                    "v1 feed cannot carry a location reference",
                )?;
            }
        }
        ensure(
            locations.is_none_or(|locations| locations.len() == used.len()),
            "unreferenced repository location packet",
        )?;
        Ok(Self { rows, locations })
    }

    pub(crate) fn rows(&self) -> &'a [Value] {
        self.rows
    }

    pub(crate) fn target(&self, identity: &str) -> Result<Option<Value>> {
        let mut matching = self.rows.iter().filter(|row| row["identity"] == identity);
        let Some(row) = matching.next() else {
            return Ok(None);
        };
        ensure(
            matching.next().is_none(),
            "duplicate published paper target",
        )?;
        let mut row = row.clone();
        if let Some(reference) = row
            .as_object_mut()
            .unwrap()
            .remove("repository_location_ref")
        {
            // The constructor already checked every digest and row binding.
            row["repository_location"] = self.locations.unwrap()[s(&reference)].clone();
        }
        Ok(Some(row))
    }
}

pub(super) fn encode(mut document: Value) -> Result<Vec<u8>> {
    ensure(
        document["schema"] == V1,
        "expected original paper target projection",
    )?;
    Feed::new(&document)?;
    let bytes = packed(&document);
    if bytes.len() <= MAX_BYTES {
        return Ok(bytes);
    }
    drop(bytes);
    let mut locations = serde_json::Map::new();
    for row in document["targets"].as_array_mut().unwrap() {
        if let Some(packet) = row.as_object_mut().unwrap().remove("repository_location") {
            ensure(packet.is_object(), "invalid repository location packet")?;
            let key = compact_digest(&packet);
            if let Some(previous) = locations.get(&key) {
                ensure(previous == &packet, "repository location digest collision")?;
            } else {
                locations.insert(key.clone(), packet);
            }
            row["repository_location_ref"] = json!(key);
        }
    }
    document["schema"] = json!(V2);
    document["repository_locations"] = Value::Object(locations);
    Feed::new(&document)?;
    let bytes = packed(&document);
    ensure(
        bytes.len() <= MAX_BYTES,
        "paper target projection exceeds application's feed bounds",
    )?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic transport fixture only. This exercises repeated raw provider
    // payloads, without representing a new authenticated admission.
    fn document(evidence_bytes: usize) -> Value {
        let location = json!({
            "checked_revision":"a".repeat(40),
            "continuity":{"origin_repository":"mathesis-papers/original"},
            "repository":{"full_name":"mathesis-papers/current"},
            "anchor_registry":"original UTF-8 registry bytes\n",
            "head_registry":"original UTF-8 registry bytes\n",
            "comparison":{"files":[{"patch":"x".repeat(evidence_bytes)}]},
        });
        let rows: Vec<_> = (0..6)
            .map(|id| {
                json!({
                    "identity":format!("mathesis-papers/original/target-{id}"),
                    "id":format!("target-{id}"),
                    "registry_revision":"a".repeat(40),
                    "repository_url":"https://github.com/mathesis-papers/current",
                    "repository_location":location,
                    "state":"ready",
                    "proofs":[]
                })
            })
            .collect();
        json!({"schema":V1,"generated_at":"2026-12-02T00:00:00Z","targets":rows,"pending":[]})
    }

    #[test]
    fn fitting_v1_keeps_exact_bytes() {
        let original = document(20);
        assert_eq!(encode(original.clone()).unwrap(), packed(&original));
        let feed = Feed::new(&original).unwrap();
        assert_eq!(
            feed.target("mathesis-papers/original/target-1").unwrap(),
            Some(original["targets"][1].clone())
        );
    }

    #[test]
    fn overflowing_v1_shares_complete_packets_and_hydrates_selected_row() {
        let original = document(1_500_000);
        assert!(packed(&original).len() > MAX_BYTES);
        let bytes = encode(original.clone()).unwrap();
        assert!(bytes.len() < MAX_BYTES);
        let framed: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(framed["schema"], V2);
        assert_eq!(object(&framed["repository_locations"]).unwrap().len(), 1);
        let feed = Feed::new(&framed).unwrap();
        for row in feed.rows() {
            assert!(row.get("repository_location").is_none());
            assert_eq!(
                feed.target(s(&row["identity"])).unwrap(),
                original["targets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["identity"] == row["identity"])
                    .cloned()
            );
        }
    }

    #[test]
    fn refuses_missing_mixed_mismatched_or_unreferenced_packets() {
        let v1 = document(20);
        let packet = v1["targets"][0]["repository_location"].clone();
        let key = compact_digest(&packet);
        let mut framed = v1.clone();
        framed["schema"] = json!(V2);
        framed["repository_locations"] = json!({});
        framed["repository_locations"][&key] = packet.clone();
        for row in framed["targets"].as_array_mut().unwrap() {
            row.as_object_mut().unwrap().remove("repository_location");
            row["repository_location_ref"] = json!(key);
        }
        Feed::new(&framed).unwrap();
        for mutation in [
            "digest",
            "missing",
            "mixed",
            "mismatch",
            "unreferenced",
            "omitted",
        ] {
            let mut invalid = framed.clone();
            match mutation {
                "digest" => {
                    invalid["repository_locations"][&key]["anchor_registry"] = json!("changed")
                }
                "missing" => {
                    invalid["targets"][0]["repository_location_ref"] = json!("b".repeat(64))
                }
                "mixed" => invalid["targets"][0]["repository_location"] = packet.clone(),
                "mismatch" => invalid["targets"][0]["registry_revision"] = json!("b".repeat(40)),
                "unreferenced" => {
                    let another = json!({"another":"unused"});
                    let unused_key = compact_digest(&another);
                    invalid["repository_locations"][unused_key] = another;
                }
                "omitted" => {
                    for row in invalid["targets"].as_array_mut().unwrap() {
                        row.as_object_mut()
                            .unwrap()
                            .remove("repository_location_ref");
                    }
                    invalid["repository_locations"] = json!({});
                }
                _ => unreachable!(),
            }
            assert!(Feed::new(&invalid).is_err(), "accepted {mutation}");
        }
        let mut mixed = v1;
        mixed["targets"][0]["repository_location_ref"] = json!(key);
        assert!(Feed::new(&mixed).is_err());
    }
}
