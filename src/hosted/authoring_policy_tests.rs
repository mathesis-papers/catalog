use super::*;
use std::cell::RefCell;

struct OriginalSkill {
    bytes: Vec<u8>,
    urls: RefCell<Vec<String>>,
}

impl crate::doi::Fetch for OriginalSkill {
    fn fetch(&self, url: &str, cap: usize) -> Result<Vec<u8>> {
        assert_eq!(cap, 256 * 1024);
        self.urls.borrow_mut().push(url.into());
        Ok(self.bytes.clone())
    }
}

#[test]
fn fresh_material_uses_current_skill_without_request_registration() {
    let root = tempfile::tempdir().unwrap();
    let path = root
        .path()
        .join("skills/mathesis-paper-production/SKILL.md");
    atomic(&path, b"current independent Mathesis instructions\n").unwrap();
    let config: Value = serde_json::from_str(include_str!("../../production.json")).unwrap();
    let fetch = OriginalSkill {
        bytes: vec![],
        urls: RefCell::new(vec![]),
    };
    let (skill, allow) = authoring_policy(root.path(), root.path(), &config, None, &fetch).unwrap();
    assert!(
        !allow,
        "new production jobs must not register upstream issues"
    );
    assert_eq!(skill, path);
    assert_eq!(
        fs::read(skill).unwrap(),
        b"current independent Mathesis instructions\n"
    );
    assert!(fetch.urls.borrow().is_empty());
}

#[test]
fn saved_material_keeps_original_authority_skill_and_wire_bytes() {
    let root = tempfile::tempdir().unwrap();
    let path = root
        .path()
        .join("skills/mathesis-paper-production/SKILL.md");
    let current = b"current independent Mathesis instructions\n";
    atomic(&path, current).unwrap();
    let original = b"original authorized canonical-request instructions\n";
    let fetch = OriginalSkill {
        bytes: original.to_vec(),
        urls: RefCell::new(vec![]),
    };
    let wire = "{ \"name\" : \"original material request\", \"workspace_id\":\"wks_original\" }\n";
    for allowed in [true, false] {
        let state = json!({"catalog_commit":"a".repeat(40),
            "identity":{"allow_request_registration":allowed,"skill_sha256":sha(original)},
            "request":serde_json::from_str::<Value>(wire).unwrap(),"request_serialized":wire});
        let before = state.clone();
        let (skill, allow) = authoring_policy(
            root.path(),
            root.path(),
            &json!({"allow_request_registration":!allowed}),
            Some(&state),
            &fetch,
        )
        .unwrap();
        assert_eq!(
            allow, allowed,
            "current policy cannot rewrite a saved authority"
        );
        assert_eq!(fs::read(skill).unwrap(), original);
        assert_eq!(fs::read(&path).unwrap(), current);
        assert_eq!(provider::request_bytes(&state).unwrap(), wire.as_bytes());
        assert_eq!(state, before);
    }
    assert_eq!(*fetch.urls.borrow(), vec![format!("https://raw.githubusercontent.com/mathesis-papers/catalog/{}/skills/mathesis-paper-production/SKILL.md", "a".repeat(40)); 2]);
}

#[test]
fn changed_original_skill_cannot_fall_back_to_current_instructions() {
    let root = tempfile::tempdir().unwrap();
    let path = root
        .path()
        .join("skills/mathesis-paper-production/SKILL.md");
    atomic(&path, b"current independent Mathesis instructions\n").unwrap();
    let state = json!({"catalog_commit":"a".repeat(40),
        "identity":{"allow_request_registration":true,"skill_sha256":sha(b"original\n")}});
    let fetch = OriginalSkill {
        bytes: b"changed original\n".to_vec(),
        urls: RefCell::new(vec![]),
    };
    let error = authoring_policy(
        root.path(),
        root.path(),
        &json!({"allow_request_registration":false}),
        Some(&state),
        &fetch,
    )
    .unwrap_err();
    assert!(error.to_string().contains("original skill bytes differ"));
    assert!(!root.path().join("original-production-skill.md").exists());
}
