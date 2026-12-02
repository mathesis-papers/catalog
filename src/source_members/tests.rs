use super::*;
use std::io::Write;

fn zipped(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn projection(root: &Path, bytes: &[u8]) -> PathBuf {
    let projection = root.join("projection");
    atomic(&projection.join("source.archive"), bytes).unwrap();
    write(
        &projection.join("paper.json"),
        &json!({
            "work":{"current_version":2,"source":{"sha256":sha(bytes),"bytes":bytes.len()}},
            "files":{"source":{"path":"source.archive","sha256":sha(bytes)}}
        }),
    )
    .unwrap();
    projection
}

#[test]
fn complete_zip_stages_exact_members_and_retries_without_changing_archive_or_report() {
    let temp = tempfile::tempdir().unwrap();
    let archive = zipped(&[
        (
            "manuscript/main.tex",
            b"\\documentclass{article}\n\\input{appendix/proof}",
        ),
        (
            "manuscript/appendix/proof.tex",
            b"Every supporting argument is retained.\n",
        ),
        (
            "manuscript/references.bib",
            b"@article{example,title={A reference}}\n",
        ),
    ]);
    let projection = projection(temp.path(), &archive);
    let dest = temp.path().join("publication");
    let report = materialize(&projection, &dest).unwrap();
    assert_eq!(report.state, "available");
    assert_eq!(report.format.as_deref(), Some("zip"));
    assert_eq!(report.members.len(), 3);
    assert!(report
        .members
        .contains_key("versions/v2/manuscript/manuscript/main.tex"));
    for (path, member) in &report.members {
        assert!(path.starts_with("versions/v2/manuscript/"));
        let data = fs::read(dest.join(path)).unwrap();
        assert_eq!(member["sha256"], sha(&data));
        assert_eq!(member["bytes"], data.len());
        assert!(member["archive_path"]
            .as_str()
            .unwrap()
            .starts_with("manuscript/"));
    }
    let first = fs::read(dest.join(report_path(2))).unwrap();
    materialize(&projection, &dest).unwrap();
    assert_eq!(fs::read(dest.join(report_path(2))).unwrap(), first);
    assert_eq!(
        fs::read(projection.join("source.archive")).unwrap(),
        archive
    );
}

#[test]
fn pdf_only_and_large_source_collections_publish_with_explicit_gaps() {
    for source in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let large = source.then(|| vec![b'x'; ARCHIVE_LIMIT + 1]);
        let projection = projection(temp.path(), large.as_deref().unwrap_or(b"unused"));
        let mut paper = crate::common::read(&projection.join("paper.json")).unwrap();
        paper["work"]["publication"] = json!("public");
        paper["work"]["license"] = json!("CC-BY-4.0");
        paper["work"]["work"] = json!("fixture");
        paper["work"]["repository_name"] = json!("fixture");
        if !source {
            paper["files"]["source"] = Value::Null;
            paper["work"]["source"] = Value::Null;
            fs::remove_file(projection.join("source.archive")).unwrap();
        }
        write(&projection.join("paper.json"), &paper).unwrap();
        atomic(&projection.join("paper.pdf"), b"%PDF transport fixture").unwrap();
        let dest = temp.path().join("publication");
        crate::collection::prepare_new(
            &projection,
            &json!({"id":"fixture","version":2}),
            &dest,
            "https://example.invalid",
        )
        .unwrap();
        let report = crate::common::read(&dest.join(report_path(2))).unwrap();
        assert_eq!(report["state"], "unavailable");
        assert_eq!(report["members"], json!({}));
        assert!(!dest.join("versions/v2/manuscript").exists());
        assert_eq!(
            fs::read(dest.join("paper.pdf")).unwrap(),
            b"%PDF transport fixture"
        );
        let owner = crate::common::read(&dest.join(crate::collection::MARKER)).unwrap();
        assert_eq!(
            owner["sha256"][report_path(2)],
            sha(&fs::read(dest.join(report_path(2))).unwrap())
        );
        if let Some(bytes) = &large {
            assert_eq!(report["archive_sha256"], sha(bytes));
            assert_eq!(report["archive_bytes"], bytes.len());
            assert_eq!(fs::read(dest.join("source.archive")).unwrap(), *bytes);
            assert!(report["gap"].as_str().unwrap().contains("32-MiB"));
        } else {
            assert!(report["archive_sha256"].is_null());
            assert!(report["archive_bytes"].is_null());
        }
    }
}

#[test]
fn unsafe_incomplete_or_oversized_packages_leave_zero_source_members_and_an_explicit_gap() {
    let excessive = (0..17)
        .map(|n| (format!("{n}.tex"), b"text".as_slice()))
        .collect::<Vec<_>>();
    let oversized = vec![b'x'; EXPANDED + 1];
    let archives = vec![
        zipped(&[("../escape.tex", b"text")]),
        zipped(&[("main.tex", b"text"), ("figure.pdf", b"%PDF-1.4")]),
        zipped(&[("main.tex", b"text"), ("nul.tex", b"bad\0input")]),
        zipped(&[("main.tex", b"text"), ("empty.tex", b"")]),
        zipped(&[("main.tex", b"text"), ("invalid.tex", &[0xff])]),
        zipped(&[("A.tex", b"text"), ("a.tex", b"other")]),
        zipped(&[("e\u{301}.tex", b"text"), ("é.tex", b"other")]),
        zipped(&[("folder", b"text"), ("FOLDER/child.tex", b"other")]),
        zipped(&[("manuscript/a.tex", b"text"), ("a.tex", b"other")]),
        zipped(&[("versions/v1/manuscript/main.tex", b"text")]),
        zipped(
            &excessive
                .iter()
                .map(|(name, data)| (name.as_str(), *data))
                .collect::<Vec<_>>(),
        ),
        zipped(&[("main.tex", &oversized)]),
        b"This package has no supported source format".to_vec(),
    ];
    for bytes in archives {
        let temp = tempfile::tempdir().unwrap();
        let projection = projection(temp.path(), &bytes);
        let dest = temp.path().join("publication");
        let report = materialize(&projection, &dest).unwrap();
        assert_eq!(report.state, "unavailable");
        assert!(report.members.is_empty());
        assert!(report.gap.as_deref().is_some_and(|g| !g.is_empty()));
        assert!(!dest.join("versions/v2/manuscript").exists());
        assert_eq!(fs::read(projection.join("source.archive")).unwrap(), bytes);
    }
}

#[test]
fn duplicate_zip_directory_entries_and_links_are_rejected() {
    let mut duplicate = zipped(&[("main.tex", b"text")]);
    let footer = duplicate.len() - 22;
    let size = u32::from_le_bytes(duplicate[footer + 12..footer + 16].try_into().unwrap()) as usize;
    let start =
        u32::from_le_bytes(duplicate[footer + 16..footer + 20].try_into().unwrap()) as usize;
    let directory = duplicate[start..start + size].to_vec();
    duplicate.splice(footer..footer, directory);
    let footer = footer + size;
    duplicate[footer + 8..footer + 10].copy_from_slice(&2_u16.to_le_bytes());
    duplicate[footer + 10..footer + 12].copy_from_slice(&2_u16.to_le_bytes());
    duplicate[footer + 12..footer + 16].copy_from_slice(&(2 * size as u32).to_le_bytes());
    assert!(parse(&duplicate)
        .unwrap_err()
        .to_string()
        .contains("inventory"));

    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_symlink(
            "linked.tex",
            "../outside",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
    assert!(parse(&writer.finish().unwrap().into_inner()).is_err());
}

#[test]
fn dual_zip_headers_cannot_publish_an_ambiguous_or_partial_manuscript() {
    let mut bytes = zipped(&[
        ("first.tex", b"An ordinary first manuscript member.\n"),
        (
            "claim.tex",
            b"The second member must retain one exact identity.\n",
        ),
    ]);
    let mut central = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let second = central.by_index(1).unwrap();
    assert_eq!(second.name_raw(), b"claim.tex");
    let local = second.header_start() as usize;
    drop(second);
    drop(central);
    assert_eq!(&bytes[local..local + 4], b"PK\x03\x04");
    assert_eq!(&bytes[local + 30..local + 39], b"claim.tex");
    // Both names are safe and the same length: the conflicting identity itself
    // must fail, rather than being caught incidentally as path traversal.
    bytes[local + 30..local + 39].copy_from_slice(b"other.tex");
    let mut central = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(central.by_index(1).unwrap().name_raw(), b"claim.tex");
    assert!(central.validate_header_consistency().is_err());
    assert!(parse(&bytes)
        .unwrap_err()
        .to_string()
        .contains("inconsistent ZIP source headers"));

    let temp = tempfile::tempdir().unwrap();
    let projection = projection(temp.path(), &bytes);
    // The other existing source reader must also encounter the discrepancy.
    // It only writes this tiny fixture to stdout; no uploaded program executes.
    let readback = std::process::Command::new("unzip")
        .env("LC_ALL", "C")
        .arg("-p")
        .arg(projection.join("source.archive"))
        .arg("claim.tex")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&readback.stderr).contains("mismatch"));
    let dest = temp.path().join("publication");
    let report = materialize(&projection, &dest).unwrap();
    assert_eq!(report.state, "unavailable");
    assert!(report.members.is_empty());
    assert!(report
        .gap
        .unwrap()
        .contains("inconsistent ZIP source headers"));
    assert!(!dest.join("versions/v2/manuscript").exists());
    let saved = crate::common::read(&dest.join(report_path(2))).unwrap();
    assert_eq!(saved["state"], "unavailable");
    assert_eq!(saved["members"], json!({}));
    assert_eq!(fs::read(projection.join("source.archive")).unwrap(), bytes);
}

#[test]
fn destination_conflicts_fail_before_any_new_member_or_report_is_written() {
    for bad in ["member", "parent", "report-parent", "report"] {
        let temp = tempfile::tempdir().unwrap();
        let bytes = zipped(&[("a.tex", b"first"), ("nested/z.tex", b"last")]);
        let projection = projection(temp.path(), &bytes);
        let dest = temp.path().join("publication");
        match bad {
            "member" => atomic(
                &dest.join("versions/v2/manuscript/nested/z.tex"),
                b"changed",
            )
            .unwrap(),
            "parent" => atomic(
                &dest.join("versions/v2/manuscript/nested"),
                b"not a directory",
            )
            .unwrap(),
            "report-parent" => {
                atomic(&dest.join("versions/v2/.mathesis"), b"not a directory").unwrap()
            }
            _ => atomic(&dest.join(report_path(2)), b"retained original report").unwrap(),
        }
        let before = files(&dest, &[]).unwrap();
        assert!(materialize(&projection, &dest).is_err(), "{bad}");
        assert_eq!(files(&dest, &[]).unwrap(), before, "{bad}");
    }
}

#[cfg(unix)]
#[test]
fn symlink_destinations_and_executable_existing_members_are_rejected_without_writes() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    for bad in ["symlink", "executable"] {
        let temp = tempfile::tempdir().unwrap();
        let projection = projection(
            temp.path(),
            &zipped(&[("a.tex", b"first"), ("z.tex", b"last")]),
        );
        let dest = temp.path().join("publication");
        let existing = dest.join("versions/v2/manuscript/z.tex");
        fs::create_dir_all(existing.parent().unwrap()).unwrap();
        if bad == "symlink" {
            let external = temp.path().join("outside");
            atomic(&external, b"last").unwrap();
            symlink(&external, &existing).unwrap();
        } else {
            atomic(&existing, b"last").unwrap();
            fs::set_permissions(&existing, fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert!(materialize(&projection, &dest).is_err());
        assert!(!dest.join("versions/v2/manuscript/a.tex").exists());
        assert!(!dest.join(report_path(2)).exists());
    }
}

#[test]
fn descriptor_hash_or_length_mismatch_is_a_hard_failure() {
    let temp = tempfile::tempdir().unwrap();
    let projection = projection(temp.path(), &zipped(&[("main.tex", b"text")]));
    let original = crate::common::read(&projection.join("paper.json")).unwrap();
    for field in ["sha256", "bytes"] {
        let mut paper = original.clone();
        paper["work"]["source"][field] = json!("incorrect");
        write(&projection.join("paper.json"), &paper).unwrap();
        let dest = temp.path().join("publication");
        assert!(materialize(&projection, &dest).is_err());
        assert!(!dest.exists());
    }
}

#[test]
fn raw_tex_and_regular_tar_members_are_materialized_without_claiming_whole_plan_readiness() {
    let tex = b"\\documentclass{article}\n\\begin{document}Text.\\end{document}";
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_ustar();
    header.set_size(tex.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, "main.tex", tex.as_slice())
        .unwrap();
    let tar = builder.into_inner().unwrap();
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gzip.write_all(&tar).unwrap();
    let gzip = gzip.finish().unwrap();
    for (bytes, format) in [(tex.to_vec(), "tex"), (tar, "tar"), (gzip, "tar.gz")] {
        let package = parse(&bytes).unwrap();
        assert_eq!(package.format, format);
        assert_eq!(package.members.len(), 1);
        assert_eq!(package.members.keys().next().unwrap(), TEX_MEMBER);
        assert_eq!(package.members.values().next().unwrap().as_slice(), tex);
        let temp = tempfile::tempdir().unwrap();
        let projection = projection(temp.path(), &bytes);
        let report = materialize(&projection, &temp.path().join("publication")).unwrap();
        assert_eq!(report.state, "available");
        assert_eq!(report.format.as_deref(), Some(format));
        let member = format!("versions/v2/manuscript/{TEX_MEMBER}");
        assert_eq!(report.members[&member]["sha256"], sha(tex));
        assert_eq!(
            fs::read(temp.path().join("publication").join(member)).unwrap(),
            tex
        );
        assert_eq!(fs::read(projection.join("source.archive")).unwrap(), bytes);
    }
    let mut oversized = b"\\documentclass{article}".to_vec();
    oversized.resize(EXPANDED + 1, b'x');
    assert!(parse(&oversized).is_err());
}

#[test]
fn saved_single_tex_alias_preserves_bytes_and_never_renames_zipped_members() {
    let tex = b"\\documentclass{article}\n\\begin{document}Text.\\end{document}";
    let legacy = parse_saved(tex, true).unwrap();
    assert_eq!(legacy.members[LEGACY_TEX_MEMBER], tex);
    assert_eq!(parse(tex).unwrap().members[TEX_MEMBER], tex);
    assert!(same_member_name("tex", TEX_MEMBER, LEGACY_TEX_MEMBER));
    assert!(!same_member_name("tex", TEX_MEMBER, "uploaded-note.tex"));

    let zip = zipped(&[("uploaded-note.tex", tex)]);
    let package = parse_saved(&zip, true).unwrap();
    assert_eq!(package.members["uploaded-note.tex"], tex);
    assert!(!same_member_name(
        package.format,
        "uploaded-note.tex",
        TEX_MEMBER
    ));
    assert!(!same_member_name(
        package.format,
        TEX_MEMBER,
        LEGACY_TEX_MEMBER
    ));
}
