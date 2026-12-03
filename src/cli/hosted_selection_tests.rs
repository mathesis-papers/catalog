use super::*;

#[test]
fn selected_recovery_rejects_invalid_or_unbounded_keys_before_credentials_and_workspace_creation() {
    for (key, resume) in [
        ("../unsafe", true),
        (&"A".repeat(64), true),
        (&"a".repeat(64), false),
    ] {
        let root = tempfile::tempdir().unwrap();
        let workspace = root.path().join("must-not-be-created");
        let mut args = vec![
            "reconcile".into(),
            "--key".into(),
            key.into(),
            "--root".into(),
            root.path().to_string_lossy().into_owned(),
            "--workspace".into(),
            workspace.to_string_lossy().into_owned(),
        ];
        if resume {
            args.push("--resume-only".into());
        }
        let error = hosted_cli(&Args::parse(args).unwrap())
            .unwrap_err()
            .to_string();
        assert!(error.contains("lowercase SHA-256") || error.contains("requires --resume-only"));
        assert!(!workspace.exists());
    }
}

#[test]
fn selected_recovery_refuses_another_ready_marker_before_loading_credentials() {
    let root = tempfile::tempdir().unwrap();
    let marker = root.path().join("ready.json");
    let original = b"{\"key\":\"another-original-job\",\"run\":\"preserve\"}";
    fs::write(&marker, original).unwrap();
    let args = Args::parse(vec![
        "reconcile".into(),
        "--key".into(),
        "a".repeat(64),
        "--resume-only".into(),
        "--root".into(),
        root.path().to_string_lossy().into_owned(),
        "--workspace".into(),
        root.path().to_string_lossy().into_owned(),
    ])
    .unwrap();
    assert!(hosted_cli(&args)
        .unwrap_err()
        .to_string()
        .contains("another material job"));
    assert_eq!(fs::read(&marker).unwrap(), original);
}
