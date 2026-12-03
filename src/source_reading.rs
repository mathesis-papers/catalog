//! Consume Core's cached public PDF reading, keeping its derived basis explicit.
use crate::{
    common::*,
    github::{Api, Http, State},
    whole_paper::{Member, SourcePreparation},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, fs, path::Path};

pub const PROTOCOL: &str = "mathesis.published-pdf-text.v1";
pub const LIMIT: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub receipt: Value,
    pub receipt_sha256: String,
    pub receipt_member: Member,
    pub text_member: Member,
    pub pdf_member: Member,
}

fn canonical(value: &Value) -> Vec<u8> {
    fn sorted(value: Value) -> Value {
        match value {
            Value::Object(object) => {
                let map: BTreeMap<_, _> = object.into_iter().collect();
                Value::Object(
                    map.into_iter()
                        .map(|(key, value)| (key, sorted(value)))
                        .collect(),
                )
            }
            Value::Array(array) => Value::Array(array.into_iter().map(sorted).collect()),
            value => value,
        }
    }
    serde_json::to_vec(&sorted(value.clone())).expect("JSON values are serializable")
}

pub fn path(version: u64, receipt: &str, extension: &str) -> String {
    format!("derived/v{version}/{receipt}/source-reading.{extension}")
}
pub fn managed_path(path: &str) -> bool {
    matches(
        r"^derived/v[1-9][0-9]*/[a-f0-9]{64}/source-reading\.(txt|json)$",
        path,
    )
}

fn document(document: &Value, work: &Value) -> Result<(Vec<u8>, Vec<u8>)> {
    let receipt = &document["receipt"];
    let text = document["text"]
        .as_str()
        .ok_or_else(|| Error::Dependency("Core's public PDF reading has no text".into()))?;
    ensure(receipt["schema"] == "mathesis.paper-source-reading.v1"
        && receipt["protocol"] == PROTOCOL && receipt["basis"] == "published_pdf_text"
        && receipt["work"] == work["work"] && receipt["version"] == work["current_version"]
        && receipt["archive_sha256"] == work["source"]["sha256"]
        && receipt["pdf"]["sha256"] == work["pdf"]["sha256"]
        && receipt["pdf"]["bytes"] == work["pdf"]["bytes"]
        && receipt["text"]["sha256"] == sha(text.as_bytes()) && receipt["text"]["bytes"] == text.len()
        && !text.is_empty() && text.len() <= 4 * 1024 * 1024
        && receipt["pages"].as_array().is_some_and(|pages| !pages.is_empty() && pages.len() <= 500)
        && receipt["extractor"]["implementation"] == "pdftotext"
        && receipt["limitations"].as_array().is_some_and(|limits| !limits.is_empty()),
        "Core's public PDF reading does not bind this complete published edition within source limits")?;
    let mut pages = Vec::new();
    let mut start = 0;
    for (end, byte) in text.bytes().enumerate() {
        if byte == 12 {
            pages.push(json!({"number":pages.len()+1,"start":start,"end":end,"sha256":sha(&text.as_bytes()[start..end])}));
            start = end + 1;
        }
    }
    if start < text.len() {
        pages.push(json!({"number":pages.len()+1,"start":start,"end":text.len(),"sha256":sha(&text.as_bytes()[start..])}));
    }
    ensure(
        receipt["pages"] == json!(pages),
        "Core PDF reading page anchors differ from text",
    )?;
    Ok((canonical(receipt), text.as_bytes().to_vec()))
}

/// No extraction happens here. Cache absence remains a pre-admission source gap.
pub fn official(
    http: &Http,
    base: &str,
    work: &Value,
    repo: &Path,
    head: &str,
) -> Result<(Binding, Vec<u8>)> {
    let version = work["current_version"]
        .as_u64()
        .filter(|v| *v > 0)
        .ok_or_else(|| Error::Invalid("source reading edition missing".into()))?;
    let url = format!(
        "{}/api/v1/prepared-targets/sources/{}/reading?version={version}",
        base.trim_end_matches('/'),
        s(&work["work"])
    );
    let reading = http.json(&url, LIMIT).map_err(|_| Error::Dependency("The frozen PDF's official source reading is not yet available; retain the original archive and defer preparation".into()))?;
    let (receipt_bytes, text) = document(&reading, work)?;
    if text.len() > crate::whole_paper::SOURCE_LIMIT {
        return Err(Error::Dependency("The official PDF text exceeds the current whole-paper preparation bound; preserve the complete original and defer preparation".into()));
    }
    let receipt_sha256 = sha(&receipt_bytes);
    let text_path = path(version, &receipt_sha256, "txt");
    let receipt_path = path(version, &receipt_sha256, "json");
    ensure(
        crate::whole_paper::blob(repo, head, &text_path, crate::whole_paper::SOURCE_LIMIT)? == text
            && crate::whole_paper::blob(repo, head, &receipt_path, LIMIT)? == receipt_bytes,
        "Official PDF reading has not been published unchanged in the authenticated paper Git tree",
    )?;
    let pdf_path = [
        format!("versions/v{version}/publication/paper.pdf"),
        "paper.pdf".into(),
    ]
    .into_iter()
    .find(|path| {
        crate::whole_paper::blob(repo, head, path, crate::source_members::ARCHIVE_LIMIT).is_ok_and(
            |bytes| work["pdf"]["sha256"] == sha(&bytes) && work["pdf"]["bytes"] == bytes.len(),
        )
    })
    .ok_or_else(|| {
        Error::Dependency("Frozen public PDF lacks an exact immutable Git binding".into())
    })?;
    let binding = Binding {
        receipt: reading["receipt"].clone(),
        receipt_sha256: receipt_sha256.clone(),
        receipt_member: Member {
            revision: head.into(),
            path: receipt_path,
            sha256: receipt_sha256,
        },
        text_member: Member {
            revision: head.into(),
            path: text_path,
            sha256: sha(&text),
        },
        pdf_member: Member {
            revision: head.into(),
            path: pdf_path,
            sha256: s(&work["pdf"]["sha256"]).into(),
        },
    };
    // Repeat Core's current visibility/version/consent gate before admission.
    let current = http.json(
        &format!(
            "{}/api/v1/prepared-targets/sources/{}?version={version}",
            base.trim_end_matches('/'),
            s(&work["work"])
        ),
        LIMIT,
    )?;
    ensure(
        current["work"] == work["work"]
            && current["version"] == version
            && current["archive_sha256"] == work["source"]["sha256"]
            && current["reading"] == binding.receipt,
        "Core's current public PDF reading changed before preparation",
    )?;
    Ok((binding, text))
}

pub fn validate(
    context: &SourcePreparation,
    sources: &[crate::whole_paper::SourceText],
    revision: &str,
) -> Result<()> {
    let reading = context
        .pdf_reading
        .as_ref()
        .ok_or_else(|| Error::Invalid("derived reading provenance missing".into()))?;
    let text = sources
        .first()
        .ok_or_else(|| Error::Invalid("derived reading text missing".into()))?;
    let doc = json!({"receipt":reading.receipt,"text":text.text});
    let (receipt, _) = document(&doc, &context.work)?;
    let version = context.work["current_version"].as_u64().unwrap();
    ensure(
        sources.len() == 1
            && context.archive_members.is_empty()
            && reading.receipt_sha256 == sha(&receipt)
            && reading.receipt_member.path == path(version, &reading.receipt_sha256, "json")
            && reading.receipt_member.sha256 == reading.receipt_sha256
            && reading.text_member.path == path(version, &reading.receipt_sha256, "txt")
            && text.member == reading.text_member
            && reading.text_member.sha256 == sha(text.text.as_bytes())
            && [
                &reading.receipt_member,
                &reading.text_member,
                &reading.pdf_member,
            ]
            .iter()
            .all(|member| member.revision == revision)
            && reading.pdf_member.sha256 == reading.receipt["pdf"]["sha256"]
            && [
                "paper.pdf".to_owned(),
                format!("versions/v{version}/publication/paper.pdf"),
            ]
            .contains(&reading.pdf_member.path)
            && context
                .member_kinds
                .get(&reading.text_member.path)
                .is_some_and(|kind| kind == "published_pdf_text"),
        "derived PDF reading provenance differs from exact source and Git pins",
    )
}

pub fn live_matches(http: &Http, work: &Value, reading: &Binding) -> Result<bool> {
    let version = work["current_version"].as_u64().unwrap_or(0);
    let url = format!(
        "{}/api/v1/prepared-targets/sources/{}/reading?version={version}",
        crate::github::APP,
        s(&work["work"])
    );
    let current = match http.json(&url, LIMIT) {
        Ok(current) => current,
        Err(Error::Http { status: 404, .. }) => return Ok(false),
        Err(error) => return Err(error),
    };
    let (receipt, _) = document(&current, work)?;
    Ok(current["receipt"] == reading.receipt && sha(&receipt) == reading.receipt_sha256)
}

pub fn verify_git(repo: &Path, reading: &Binding, text: &str) -> Result<()> {
    for (member, cap) in [
        (&reading.receipt_member, LIMIT),
        (&reading.text_member, crate::whole_paper::SOURCE_LIMIT),
        (&reading.pdf_member, crate::source_members::ARCHIVE_LIMIT),
    ] {
        let bytes = crate::whole_paper::blob(repo, &member.revision, &member.path, cap)?;
        ensure(
            member.sha256 == sha(&bytes),
            "derived reading Git bytes differ",
        )?;
        if member == &reading.receipt_member {
            ensure(
                bytes == canonical(&reading.receipt),
                "derived receipt Git bytes differ",
            )?;
        }
        if member == &reading.text_member {
            ensure(bytes == text.as_bytes(), "derived text Git bytes differ")?;
        }
        if member == &reading.pdf_member {
            ensure(
                reading.receipt["pdf"]["bytes"] == bytes.len(),
                "original PDF Git length differs",
            )?;
        }
    }
    Ok(())
}

/// Append two immutable data objects outside manuscript/citation history.
pub fn publication(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    projection: &Path,
) -> Result<BTreeMap<String, Vec<u8>>> {
    publication_using(api, repo, remote, projection, &Http::new()?)
}

fn publication_using(
    api: &mut dyn Api,
    repo: &str,
    remote: &State,
    projection: &Path,
    fetch: &dyn crate::doi::Fetch,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let paper = read(&projection.join("paper.json"))?;
    let work = s(&paper["work"]["work"]);
    safe_path(work)?;
    ensure(!work.contains('/'), "invalid source reading work directory")?;
    let Some(output) = projection.parent().and_then(Path::parent) else {
        return Ok(BTreeMap::new());
    };
    let root = output.join("source-readings").join(work);
    let version = paper["work"]["current_version"].as_u64().unwrap_or(0);
    let edition = root.join("derived").join(format!("v{version}"));
    if !edition.is_dir() {
        return Ok(BTreeMap::new());
    }
    let directories = fs::read_dir(&edition)?.collect::<std::io::Result<Vec<_>>>()?;
    ensure(
        directories.len() == 1 && directories[0].file_type()?.is_dir(),
        "staged reading is not one exact current receipt",
    )?;
    let hash = directories[0]
        .file_name()
        .into_string()
        .map_err(|_| Error::Invalid("invalid receipt directory".into()))?;
    ensure(
        matches(r"^[a-f0-9]{64}$", &hash),
        "invalid receipt digest directory",
    )?;
    let receipt_path = path(version, &hash, "json");
    let text_path = path(version, &hash, "txt");
    let receipt_bytes = read_cap(&confined(&root, &receipt_path)?, LIMIT)?;
    let receipt: Value = serde_json::from_slice(&receipt_bytes)?;
    ensure(
        sha(&receipt_bytes) == hash && canonical(&receipt) == receipt_bytes,
        "staged receipt differs from its canonical content address",
    )?;
    let text = read_cap(&confined(&root, &text_path)?, 4 * 1024 * 1024)?;
    let (_, checked_text) = document(
        &json!({"receipt":receipt,"text":String::from_utf8(text).map_err(|_| Error::Invalid("staged PDF reading text is not UTF-8".into()))?}),
        &paper["work"],
    )?;
    ensure(
        read_cap(&confined(&root, &receipt_path)?, LIMIT)? == receipt_bytes,
        "staged PDF receipt bytes differ",
    )?;
    let mut updates = BTreeMap::new();
    let mut introduces_bytes = false;
    for (path, bytes) in [(receipt_path, receipt_bytes), (text_path, checked_text)] {
        if let Some(entry) = remote.entries.get(&path) {
            ensure(
                entry["mode"] == "100644" && api.blob(repo, entry)? == bytes,
                "immutable derived PDF reading differs",
            )?;
        } else {
            introduces_bytes = true;
        }
        updates.insert(path, bytes);
    }
    if introduces_bytes {
        let url = format!(
            "{}/api/v1/prepared-targets/sources/{work}?version={version}",
            crate::github::APP,
        );
        let current = fetch
            .fetch(&url, 1024 * 1024)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        if current.as_ref().is_none_or(|current| {
            current["work"] != work
                || current["version"] != version
                || current["archive_sha256"] != paper["work"]["source"]["sha256"]
                || current["pdf"] != receipt["pdf"]
                || current["pdf_url"] != receipt["pdf_url"]
                || current["reading"] != receipt
        }) {
            // A sidecar never blocks established manuscript publication. Keep
            // immutable objects already public, but add no new derived bytes.
            eprintln!("Deferred derived PDF reading for {work} v{version}: current public source binding is unavailable or changed");
            updates.retain(|path, _| remote.entries.contains_key(path));
        }
    }
    Ok(updates)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PDF: &[u8] = b"%PDF-exact frozen public manuscript";

    fn fixture() -> (SourcePreparation, Vec<crate::whole_paper::SourceText>) {
        let text = "Theorem 1. Every even integer is divisible by two.\n\u{c}";
        let work = json!({"work":"WP-2026-0007","current_version":1,"source":{"sha256":"a".repeat(64),"bytes":200},"pdf":{"sha256":sha(PDF),"bytes":PDF.len()}});
        let receipt = json!({"schema":"mathesis.paper-source-reading.v1","protocol":PROTOCOL,"basis":"published_pdf_text","work":work["work"],"version":1,"archive_sha256":work["source"]["sha256"],"pdf":work["pdf"],"pdf_url":"/api/v1/prepared-targets/sources/WP-2026-0007/pdf?version=1","text":{"sha256":sha(text.as_bytes()),"bytes":text.len()},"extractor":{"implementation":"pdftotext","version":"pdftotext version test","arguments":["-q","-layout","-enc","UTF-8","-l","501"]},"pages":[{"number":1,"start":0,"end":text.len()-1,"sha256":sha(&text.as_bytes()[..text.len()-1])}],"limitations":["PDF text may omit figures; inspect the pinned original PDF."]});
        let hash = sha(&canonical(&receipt));
        let member = |path, hash| Member {
            revision: "c".repeat(40),
            path,
            sha256: hash,
        };
        let reading = Binding {
            receipt,
            receipt_sha256: hash.clone(),
            receipt_member: member(path(1, &hash, "json"), hash.clone()),
            text_member: member(path(1, &hash, "txt"), sha(text.as_bytes())),
            pdf_member: member("versions/v1/publication/paper.pdf".into(), sha(PDF)),
        };
        let context = SourcePreparation {
            work,
            repository_id: 12,
            current_repository: "fixture/paper".into(),
            tree: "d".repeat(40),
            archive_format: "pdf".into(),
            archive_members: BTreeMap::new(),
            member_kinds: BTreeMap::from([(
                reading.text_member.path.clone(),
                "published_pdf_text".into(),
            )]),
            registry_original_utf8: None,
            prior_formalization: json!({"coverage":"unknown"}),
            profile: Value::Null,
            pdf_reading: Some(reading.clone()),
        };
        (
            context,
            vec![crate::whole_paper::SourceText {
                member: reading.text_member,
                text: text.into(),
            }],
        )
    }

    #[test]
    fn derivative_has_its_own_git_pin_and_never_claims_original_member_bytes() {
        let (mut context, mut sources) = fixture();
        validate(&context, &sources, &"c".repeat(40)).unwrap();
        context
            .archive_members
            .insert("main.pdf".into(), sources[0].member.clone());
        assert!(validate(&context, &sources, &"c".repeat(40)).is_err());
        context.archive_members.clear();
        context.pdf_reading.as_mut().unwrap().pdf_member.revision = "e".repeat(40);
        assert!(validate(&context, &sources, &"c".repeat(40)).is_err());
        context.pdf_reading.as_mut().unwrap().pdf_member.revision = "c".repeat(40);
        sources[0]
            .text
            .push_str("Extra model-provided mathematics.");
        assert!(validate(&context, &sources, &"c".repeat(40)).is_err());
    }

    #[test]
    fn absent_reading_provenance_is_not_added_to_historical_plan_bytes() {
        let (mut context, _) = fixture();
        context.pdf_reading = None;
        assert!(serde_json::to_value(context)
            .unwrap()
            .get("pdf_reading")
            .is_none());
    }

    #[test]
    fn staged_reading_publishes_separately_and_rejoins_official_receipt_and_real_git_bytes() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
            time::{Duration, Instant},
        };

        struct NoWrites;
        impl Api for NoWrites {
            fn call(
                &mut self,
                _: &str,
                _: &str,
                _: Option<&Value>,
                _: bool,
            ) -> Result<Option<Value>> {
                panic!("source reading preparation cannot write GitHub")
            }
        }
        struct Current(Option<Value>, u16);
        impl crate::doi::Fetch for Current {
            fn fetch(&self, url: &str, cap: usize) -> Result<Vec<u8>> {
                assert_eq!(
                    url,
                    format!(
                        "{}/api/v1/prepared-targets/sources/WP-2026-0007?version=1",
                        crate::github::APP
                    )
                );
                assert_eq!(cap, 1024 * 1024);
                self.0.as_ref().map(packed).ok_or_else(|| Error::Http {
                    service: "Core".into(),
                    method: "GET".into(),
                    path: url.into(),
                    status: self.1,
                    code: None,
                    field: None,
                    diagnostic: String::new(),
                })
            }
        }
        struct Existing(BTreeMap<String, Vec<u8>>);
        impl Api for Existing {
            fn call(
                &mut self,
                _: &str,
                _: &str,
                _: Option<&Value>,
                _: bool,
            ) -> Result<Option<Value>> {
                panic!("immutable source readback cannot write GitHub")
            }
            fn blob(&mut self, _: &str, entry: &Value) -> Result<Vec<u8>> {
                Ok(self.0[s(&entry["path"])].clone())
            }
        }
        let (mut context, mut sources) = fixture();
        let reading = context.pdf_reading.as_ref().unwrap();
        let root = tempfile::tempdir().unwrap();
        let projection = root.path().join("output/papers/paper");
        let original = packed(&json!({"work":context.work}));
        atomic(&projection.join("paper.json"), &original).unwrap();
        let staged = root.path().join("output/source-readings/WP-2026-0007");
        atomic(
            &staged.join(&reading.receipt_member.path),
            &canonical(&reading.receipt),
        )
        .unwrap();
        atomic(
            &staged.join(&reading.text_member.path),
            sources[0].text.as_bytes(),
        )
        .unwrap();
        let remote = State {
            branch: "main".into(),
            parent: "a".repeat(40),
            tree: "b".repeat(40),
            entries: BTreeMap::new(),
        };
        let current = json!({"work":context.work["work"],"version":1,"archive_sha256":context.work["source"]["sha256"],"pdf":reading.receipt["pdf"],"pdf_url":reading.receipt["pdf_url"],"reading":reading.receipt});
        let updates = publication_using(
            &mut NoWrites,
            "paper",
            &remote,
            &projection,
            &Current(Some(current.clone()), 200),
        )
        .unwrap();
        assert_eq!(updates.len(), 2);
        assert!(updates
            .keys()
            .all(|path| managed_path(path) && !path.starts_with("versions/")));
        assert_eq!(fs::read(projection.join("paper.json")).unwrap(), original);
        for status in [404, 500] {
            assert!(publication_using(
                &mut NoWrites,
                "paper",
                &remote,
                &projection,
                &Current(None, status)
            )
            .unwrap()
            .is_empty());
        }
        for field in [
            "work",
            "version",
            "archive_sha256",
            "pdf",
            "pdf_url",
            "reading",
        ] {
            let mut changed = current.clone();
            changed[field] = Value::Null;
            assert!(
                publication_using(
                    &mut NoWrites,
                    "paper",
                    &remote,
                    &projection,
                    &Current(Some(changed), 200)
                )
                .unwrap()
                .is_empty(),
                "{field}"
            );
        }
        let mut published = remote.clone();
        published.entries = updates
            .keys()
            .map(|path| (path.clone(), json!({"path":path,"mode":"100644"})))
            .collect();
        let retained = publication_using(
            &mut Existing(updates.clone()),
            "paper",
            &published,
            &projection,
            &Current(None, 404),
        )
        .unwrap();
        assert_eq!(retained, updates);
        published.entries.remove(&reading.text_member.path);
        let partial = publication_using(
            &mut Existing(updates.clone()),
            "paper",
            &published,
            &projection,
            &Current(None, 500),
        )
        .unwrap();
        assert_eq!(partial.len(), 1);
        assert!(!partial.contains_key(&reading.text_member.path));

        let repo = root.path().join("paper");
        fs::create_dir(&repo).unwrap();
        for (path, bytes) in updates {
            atomic(&repo.join(path), &bytes).unwrap();
        }
        atomic(&repo.join(&reading.pdf_member.path), PDF).unwrap();
        cmd(&["git", "init", "-q"], Some(&repo)).unwrap();
        cmd(&["git", "add", "."], Some(&repo)).unwrap();
        cmd(
            &[
                "git",
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "Frozen source reading",
            ],
            Some(&repo),
        )
        .unwrap();
        let head = cmd(&["git", "rev-parse", "HEAD"], Some(&repo)).unwrap();
        let head = head.trim();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let document = json!({"receipt":reading.receipt,"text":sources[0].text});
        let public = json!({"work":context.work["work"],"version":1,"archive_sha256":context.work["source"]["sha256"],"reading":reading.receipt});
        let server = std::thread::spawn(move || {
            for (path, body) in [
                (
                    "/api/v1/prepared-targets/sources/WP-2026-0007/reading?version=1",
                    document,
                ),
                (
                    "/api/v1/prepared-targets/sources/WP-2026-0007?version=1",
                    public,
                ),
            ] {
                let deadline = Instant::now() + Duration::from_secs(8);
                let mut stream = loop {
                    assert!(
                        Instant::now() < deadline,
                        "bounded reading fixture timed out"
                    );
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(2))
                        }
                        Err(error) => panic!("{error}"),
                    }
                };
                crate::test_loopback::blocking_reader(&stream, Duration::from_secs(2)).unwrap();
                let mut header = Vec::new();
                while !header.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    header.push(byte[0]);
                    assert!(header.len() < 16384);
                }
                let header = String::from_utf8(header).unwrap();
                assert!(header.starts_with(&format!("GET {path} HTTP/1.1")));
                assert!(!header.to_ascii_lowercase().contains("authorization:"));
                let bytes = packed(&body);
                write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",bytes.len()).unwrap();
                stream.write_all(&bytes).unwrap();
            }
        });
        let result = official(&Http::new().unwrap(), &base, &context.work, &repo, head);
        server.join().unwrap();
        let (binding, text) = result.unwrap();
        assert_eq!(text, sources[0].text.as_bytes());
        assert_eq!(binding.pdf_member.revision, head);
        verify_git(&repo, &binding, &sources[0].text).unwrap();
        sources[0].member = binding.text_member.clone();
        context.pdf_reading = Some(binding);
        validate(&context, &sources, head).unwrap();
    }
}
