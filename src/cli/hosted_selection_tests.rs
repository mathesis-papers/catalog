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

#[test]
fn publication_wait_bounds_and_flags_fail_before_credentials_or_workspace_creation() {
    for options in [
        vec!["publish", "--wait-for-readback", "--readback-attempts", "0"],
        vec![
            "publish",
            "--wait-for-readback",
            "--readback-attempts",
            "41",
        ],
        vec![
            "publish",
            "--wait-for-readback",
            "--readback-attempts",
            "not-a-number",
        ],
        vec![
            "publish",
            "--wait-for-readback",
            "--readback-interval-seconds",
            "0",
        ],
        vec![
            "publish",
            "--wait-for-readback",
            "--readback-interval-seconds",
            "16",
        ],
        vec!["publish", "--readback-attempts", "2"],
        vec!["reconcile", "--wait-for-readback"],
    ] {
        let root = tempfile::tempdir().unwrap();
        let workspace = root.path().join("must-not-be-created");
        let mut args = options
            .iter()
            .map(|value| value.to_string())
            .collect::<Vec<_>>();
        args.extend([
            "--workspace".into(),
            workspace.to_string_lossy().into_owned(),
        ]);
        let error = hosted_cli(&Args::parse(args).unwrap())
            .unwrap_err()
            .to_string();
        assert!(error.contains("readback"), "{error}");
        assert!(!workspace.exists());
    }
}

#[test]
fn ordinary_publication_has_no_wait_and_selected_wait_has_a_bounded_default() {
    let ordinary = Args::parse(vec!["publish".into()]).unwrap();
    assert!(publication_wait_budget(&ordinary).unwrap().is_none());
    for options in [
        vec!["publish", "--wait-for-readback"],
        vec![
            "publish",
            "--wait-for-readback",
            "--readback-attempts",
            "1",
            "--readback-interval-seconds",
            "1",
        ],
    ] {
        let args = Args::parse(options.iter().map(|value| value.to_string()).collect()).unwrap();
        assert!(publication_wait_budget(&args).unwrap().is_some());
    }
}
