#![cfg(feature = "pipeline")]
use mathesis_catalog_control::{common::*, registration};
use serde_json::{json, Value};

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/registrations/current-class.json")).unwrap()
}

#[test]
fn complete_current_class_preserves_all_186_marker_source_pairs_and_unbadged_links() {
    let fixture = fixture();
    let mut books = 0;
    let mut written = 0;
    let mut bilingual = 0;
    let mut unbadged = 0;
    for book in arr(&fixture["books"]) {
        let selected = registration::resolve(
            &book["groups"],
            s(&book["configured_repository"]),
            &[
                s(&book["source_repository"]).into(),
                s(&book["repository"]).into(),
            ],
            &mut |path| {
                fixture["pages"]
                    .get(path)
                    .cloned()
                    .ok_or_else(|| Error::Invalid(format!("uncaptured canonical page: {path}")))
            },
        )
        .unwrap();
        assert_eq!(
            selected,
            s(&book["expected_registration"]),
            "{}",
            book["work"]
        );
        if arr(&book["groups"]).is_empty() {
            unbadged += 1;
        } else {
            books += 1;
        }
        written += arr(&book["groups"])
            .iter()
            .map(|g| arr(&g["uses"]).len())
            .sum::<usize>();
        bilingual += book["bilingual_uses"].as_u64().unwrap();
        if book["work"] != "chen-chen-step-m-eulerian-parity-positivity" {
            assert_eq!(selected, s(&book["configured_repository"]));
        }
    }
    assert_eq!((books, written, bilingual, unbadged), (38, 186, 372, 7));
}

#[test]
fn missing_wrong_source_split_document_partial_and_conflicting_identities_refuse() {
    let fixture = fixture();
    let chen = arr(&fixture["books"])
        .iter()
        .find(|b| b["work"] == "chen-chen-step-m-eulerian-parity-positivity")
        .unwrap();
    let group = &chen["groups"][0];
    let usage = &group["uses"][0];
    let source = s(&chen["source_repository"]);
    let route = s(&chen["repository"]);
    let marker = format!(
        "<!-- tbook:{source}:{}:{} -->",
        s(&usage["book"]),
        s(&usage["id"])
    );
    let other = marker.replace(source, route);
    let clause = format!("DOI:{} | {}", s(&usage["doi"]), s(&usage["source"]));
    for failure in ["missing", "source", "split", "conflict", "unsupported"] {
        let body = match failure {
            "missing" => clause.clone(),
            "source" => format!("{marker}\nDOI:10.0000/wrong | Another theorem"),
            "split" => marker.clone(),
            "conflict" => format!("{marker}\n{other}\n{clause}"),
            _ => format!("{marker}\n{clause}"),
        };
        let result = registration::resolve(
            &json!([group]),
            if failure == "unsupported" {
                "mathesis-papers/foreign"
            } else {
                source
            },
            &[source.into(), route.into()],
            &mut |path| {
                if path.contains("/comments?") {
                    Ok(if failure == "split" {
                        json!([{"body":clause}])
                    } else {
                        json!([])
                    })
                } else {
                    Ok(json!({"number":2,"body":body,"comments":1}))
                }
            },
        );
        assert!(result.is_err(), "{failure}: {result:?}");
    }
    // Each result can be registered while no global site.repo represents them.
    let second = &chen["groups"][1];
    assert!(registration::resolve(
        &json!([group, second]),
        source,
        &[source.into(), route.into()],
        &mut |path| {
            let mut issue = fixture["pages"][path].clone();
            if path.ends_with("/3") {
                issue["body"] = json!(s(&issue["body"]).replace(source, route));
            }
            Ok(issue)
        }
    )
    .is_err());
}
