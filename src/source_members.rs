//! Bounded, byte-preserving manuscript members. No uploaded program executes.
use crate::common::*;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Cursor, Read, Write},
    path::{Path, PathBuf},
};
use unicode_casefold::UnicodeCaseFold;
use unicode_normalization::UnicodeNormalization;

pub const REPORT: &str = ".mathesis/manuscript-members.json";
pub const CONTRACT: &str = "mathesis.manuscript-members.v1";
pub const ARCHIVE_LIMIT: usize = 32 * 1024 * 1024;
const MEMBERS: usize = 16;
const ENTRIES: usize = 256;
const EXPANDED: usize = crate::whole_paper::SOURCE_LIMIT;
pub(crate) const TEX_MEMBER: &str = "main.tex";
pub(crate) const LEGACY_TEX_MEMBER: &str = "manuscript.tex";

pub fn report_path(version: u64) -> String {
    format!("versions/v{version}/{REPORT}")
}

#[derive(Clone, Debug)]
pub struct Package {
    pub format: &'static str,
    pub members: BTreeMap<String, Vec<u8>>,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub schema: &'static str,
    pub version: u64,
    pub archive_sha256: Option<String>,
    pub archive_bytes: Option<u64>,
    pub state: &'static str,
    pub format: Option<String>,
    pub members: BTreeMap<String, Value>,
    pub gap: Option<String>,
}

fn member_path(name: &str) -> Result<()> {
    safe_path(name)?;
    ensure(
        name.len() <= 4096
            && !name.starts_with('-')
            && !name.contains(['*', '?', '[', ']'])
            && !name.chars().any(char::is_control)
            && name
                .split('/')
                .all(|part| part.nfc().case_fold().collect::<String>() != ".git"),
        "unsupported manuscript member path",
    )
}

fn readable(data: &[u8]) -> bool {
    !data.is_empty()
        && !data.starts_with(b"%PDF-")
        && !data.starts_with(b"PK\x03\x04")
        && !data.contains(&0)
        && std::str::from_utf8(data).is_ok()
}

fn insert(files: &mut BTreeMap<String, Vec<u8>>, name: &str, data: Vec<u8>) -> Result<()> {
    member_path(name)?;
    ensure(
        files.len() < MEMBERS
            && !files.contains_key(name)
            && files.values().map(Vec::len).sum::<usize>() + data.len() <= EXPANDED,
        "complete manuscript package duplicates a member or exceeds the 16-member/2-MiB bound",
    )?;
    ensure(
        readable(&data),
        "complete source package contains an empty or binary member",
    )?;
    files.insert(name.into(), data);
    Ok(())
}

fn contents(reader: impl Read) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    reader.take(EXPANDED as u64 + 1).read_to_end(&mut data)?;
    ensure(
        data.len() <= EXPANDED,
        "expanded manuscript member exceeds bound",
    )?;
    Ok(data)
}

fn inventory(names: &mut BTreeMap<String, bool>, name: &str, directory: bool) -> Result<()> {
    let key: String = name.nfc().case_fold().collect();
    ensure(
        !names.contains_key(&key),
        "duplicate or colliding manuscript archive path",
    )?;
    for (i, _) in key.match_indices('/') {
        ensure(
            names.get(&key[..i]) != Some(&false),
            "manuscript file/directory collision",
        )?;
    }
    if !directory {
        let prefix = format!("{key}/");
        ensure(
            !names.keys().any(|old| old.starts_with(&prefix)),
            "manuscript file/directory collision",
        )?;
    }
    names.insert(key, directory);
    Ok(())
}

fn zip(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
    // Check the original count as well as the reader's normalized directory.
    let footer = bytes
        .windows(4)
        .enumerate()
        .rev()
        .find_map(|(i, magic)| {
            if magic != b"PK\x05\x06" || i + 22 > bytes.len() {
                return None;
            }
            let comment = u16::from_le_bytes([bytes[i + 20], bytes[i + 21]]) as usize;
            (i + 22 + comment == bytes.len()).then_some(i)
        })
        .ok_or_else(|| Error::Invalid("complete ZIP directory is missing".into()))?;
    let count = u16::from_le_bytes([bytes[footer + 10], bytes[footer + 11]]) as usize;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| Error::Invalid(format!("unsupported ZIP source: {e}")))?;
    ensure(
        count == archive.len() && count <= ENTRIES,
        "duplicate or oversized ZIP inventory",
    )?;
    // Whole-source verification also reads this unchanged archive with unzip.
    // Require both ZIP headers to describe the same members before retaining
    // any bytes; central-directory-only inspection can hide a different file.
    archive
        .validate_header_consistency()
        .map_err(|error| Error::Invalid(format!("inconsistent ZIP source headers: {error}")))?;
    let mut files = BTreeMap::new();
    let mut names = BTreeMap::new();
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| Error::Invalid(format!("unreadable ZIP source member: {e}")))?;
        let name = std::str::from_utf8(entry.name_raw())
            .map_err(|_| Error::Invalid("manuscript member names must be UTF-8".into()))?
            .to_owned();
        let directory = entry.is_dir();
        let path = name.trim_end_matches('/');
        member_path(path)?;
        inventory(&mut names, path, directory)?;
        let kind = entry.unix_mode().unwrap_or(0) & 0o170000;
        ensure(
            kind == 0 || kind == if directory { 0o040000 } else { 0o100000 },
            "manuscript archive contains a link or special file",
        )?;
        if !directory {
            let name = path.to_owned();
            let data = contents(&mut entry)?;
            insert(&mut files, &name, data)?;
        }
    }
    Ok(files)
}

struct Limited<R> {
    inner: R,
    read: usize,
}
impl<R: Read> Read for Limited<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let left = (EXPANDED + ENTRIES * 1024).saturating_sub(self.read);
        if left == 0 {
            return Err(io::Error::other("expanded tar source exceeds bound"));
        }
        let cap = bytes.len().min(left);
        let n = self.inner.read(&mut bytes[..cap])?;
        self.read += n;
        Ok(n)
    }
}

fn tar(reader: impl Read) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut archive = tar::Archive::new(Limited {
        inner: reader,
        read: 0,
    });
    archive.set_ignore_zeros(true);
    let mut files = BTreeMap::new();
    let mut names = BTreeMap::new();
    for (index, entry) in archive.entries()?.enumerate() {
        ensure(index < ENTRIES, "tar source inventory exceeds bound")?;
        let mut entry = entry?;
        let name = std::str::from_utf8(entry.path_bytes().as_ref())
            .map_err(|_| Error::Invalid("manuscript member names must be UTF-8".into()))?
            .to_owned();
        let name = name.trim_end_matches('/');
        member_path(name)?;
        let kind = entry.header().entry_type();
        ensure(
            kind.is_file() || kind.is_dir(),
            "manuscript archive contains a link or special file",
        )?;
        inventory(&mut names, name, kind.is_dir())?;
        if kind.is_file() {
            let data = contents(&mut entry)?;
            insert(&mut files, name, data)?;
        }
    }
    Ok(files)
}

/// Read the complete bounded package, never a selected first TeX member.
pub fn read(archive: &Path) -> Result<Package> {
    parse(&read_cap(archive, ARCHIVE_LIMIT)?)
}

pub(crate) fn parse(bytes: &[u8]) -> Result<Package> {
    parse_saved(bytes, false)
}

/// Reproduce the member identity of a saved raw TeX plan.
pub(crate) fn parse_saved(bytes: &[u8], legacy_tex_name: bool) -> Result<Package> {
    let (format, members) = if bytes.starts_with(b"PK") {
        ("zip", zip(bytes)?)
    } else if bytes.starts_with(&[0x1f, 0x8b]) {
        ("tar.gz", tar(flate2::read::MultiGzDecoder::new(bytes))?)
    } else if bytes.get(257..262) == Some(b"ustar") {
        ("tar", tar(bytes)?)
    } else if readable(bytes)
        && std::str::from_utf8(bytes)
            .is_ok_and(|s| s.contains("\\documentclass") || s.contains("\\begin{document}"))
    {
        let mut files = BTreeMap::new();
        let name = if legacy_tex_name {
            LEGACY_TEX_MEMBER
        } else {
            TEX_MEMBER
        };
        insert(&mut files, name, bytes.to_vec())?;
        ("tex", files)
    } else {
        return Err(Error::Invalid("complete source format is unsupported; provide ZIP, tar, tar.gz or a UTF-8 TeX manuscript".into()));
    };
    ensure(!members.is_empty(), "complete manuscript package is empty")?;
    normalized(&members, 0)?;
    Ok(Package { format, members })
}

pub(crate) fn same_member_name(format: &str, left: &str, right: &str) -> bool {
    left == right
        || (format == "tex"
            && [left, right]
                .iter()
                .all(|name| [TEX_MEMBER, LEGACY_TEX_MEMBER].contains(name)))
}

pub(crate) fn relative(path: &str, version: u64) -> Result<&str> {
    member_path(path)?;
    if path.starts_with("versions/") {
        let prefix = format!("versions/v{version}/manuscript/");
        return path
            .strip_prefix(&prefix)
            .ok_or_else(|| Error::Invalid("source member belongs to another edition".into()));
    }
    Ok(path.strip_prefix("manuscript/").unwrap_or(path))
}

/// Keep the original package layout, so the existing archive/member verifier
/// can join every later target to exactly the same ZIP member.
pub(crate) fn published_path(path: &str, version: u64) -> Result<String> {
    relative(path, version)?;
    Ok(if path.starts_with("versions/") {
        path.to_owned()
    } else {
        format!("versions/v{version}/manuscript/{path}")
    })
}

fn normalized(files: &BTreeMap<String, Vec<u8>>, version: u64) -> Result<BTreeMap<String, String>> {
    let mut names = BTreeMap::new();
    let mut folded = BTreeSet::new();
    for name in files.keys() {
        // Version zero checks only raw path collisions; the publication binds
        // and normalizes an explicit versions/vN prefix with its actual N.
        let relative = if version == 0 {
            name.as_str()
        } else {
            relative(name, version)?
        };
        member_path(relative)?;
        let key: String = relative.nfc().case_fold().collect();
        ensure(folded.insert(key), "colliding manuscript member paths")?;
        names.insert(relative.to_owned(), name.clone());
    }
    for name in &folded {
        for (i, _) in name.match_indices('/') {
            ensure(
                !folded.contains(&name[..i]),
                "manuscript file/directory collision",
            )?;
        }
    }
    Ok(names)
}

fn output_path(root: &Path, name: &str, expected: Option<&[u8]>) -> Result<PathBuf> {
    let path = confined(root, name)?;
    let mut current = root.to_path_buf();
    if let Ok(metadata) = fs::symlink_metadata(&current) {
        ensure(
            metadata.is_dir(),
            "manuscript destination is not a directory",
        )?;
    }
    for part in Path::new(name)
        .parent()
        .into_iter()
        .flat_map(Path::components)
    {
        current.push(part);
        match fs::symlink_metadata(&current) {
            Ok(metadata) => ensure(metadata.is_dir(), "manuscript parent is not a directory")?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            ensure(
                metadata.is_file(),
                "manuscript output is not a regular file",
            )?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                ensure(
                    metadata.permissions().mode() & 0o111 == 0,
                    "existing immutable manuscript member is executable",
                )?;
            }
            if let Some(bytes) = expected {
                ensure(
                    fs::read(&path)? == bytes,
                    "existing immutable manuscript member differs",
                )?;
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(path)
}

fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| Error::Invalid("missing output parent".into()))?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file_mut().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn save_report(destination: &Path, report: &Report) -> Result<()> {
    let bytes = packed(&serde_json::to_value(report)?);
    let path = output_path(destination, &report_path(report.version), Some(&bytes))?;
    if !path.exists() {
        save(&path, &bytes)?;
    }
    Ok(())
}

// Hash every original byte with bounded memory. A large source remains a valid
// archived publication even though whole-source extraction cannot consume it.
fn archive_bytes(path: &Path) -> Result<(String, u64, Option<Vec<u8>>)> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut length = 0_u64;
    let mut retained = (file.metadata()?.len() <= ARCHIVE_LIMIT as u64).then(Vec::new);
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
        length += count as u64;
        if length > ARCHIVE_LIMIT as u64 {
            retained = None;
        } else if let Some(bytes) = retained.as_mut() {
            bytes.extend_from_slice(&buffer[..count]);
        }
    }
    Ok((format!("{:x}", hasher.finalize()), length, retained))
}

/// Stage all source members before collection ownership/sealing. Unsupported
/// packages keep the untouched archive and a concrete gap, with no member writes.
pub fn materialize(projection: &Path, destination: &Path) -> Result<Report> {
    let paper = crate::common::read(&projection.join("paper.json"))?;
    let version = paper["work"]["current_version"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(|| Error::Invalid("source edition missing".into()))?;
    let descriptor = &paper["files"]["source"];
    let mut report = Report {
        schema: CONTRACT,
        version,
        archive_sha256: None,
        archive_bytes: None,
        state: "unavailable",
        format: None,
        members: BTreeMap::new(),
        gap: None,
    };
    if descriptor.is_null() {
        report.gap = Some(
            "No original source package is available; the paper PDF remains available.".into(),
        );
        save_report(destination, &report)?;
        return Ok(report);
    }
    let path = descriptor["original_path"]
        .as_str()
        .or_else(|| descriptor["path"].as_str())
        .ok_or_else(|| Error::Invalid("source archive descriptor missing".into()))?;
    let archive = confined(projection, path)?;
    let (hash, length, bytes) = archive_bytes(&archive)?;
    ensure(
        descriptor["sha256"] == hash
            && paper["work"]["source"]["sha256"] == hash
            && paper["work"]["source"]["bytes"].as_u64() == Some(length)
            && descriptor
                .get("bytes")
                .is_none_or(|bytes| bytes.as_u64() == Some(length)),
        "source archive differs from its exact publication descriptor",
    )?;
    report.archive_sha256 = Some(hash);
    report.archive_bytes = Some(length);
    // Decode failures are explicit nonblocking source gaps. Destination
    // conflicts are hard failures and never rewrite retained source/report.
    let prepared = (|| -> Result<_> {
        let bytes = bytes.as_deref().ok_or_else(|| Error::Invalid(
            "Original source exceeds the 32-MiB manuscript materialization bound; the archive remains available.".into()))?;
        let package = parse(bytes)?;
        let names = normalized(&package.members, version)?;
        let mut writes = BTreeMap::new();
        for (_, original) in names {
            let path = published_path(&original, version)?;
            let data = &package.members[&original];
            writes.insert(path, (original, data.clone()));
        }
        Ok((package.format, writes))
    })();
    match prepared {
        Ok((format, writes)) => {
            for (path, (original, data)) in &writes {
                output_path(destination, path, Some(data))?;
                report.members.insert(
                    path.clone(),
                    json!({"archive_path":original,"sha256":sha(data),"bytes":data.len()}),
                );
            }
            report.state = "available";
            report.format = Some(format.into());
            let report_bytes = packed(&serde_json::to_value(&report)?);
            let report_path = output_path(destination, &report_path(version), Some(&report_bytes))?;
            for (path, (_, data)) in writes {
                let target = confined(destination, &path)?;
                if !target.exists() {
                    save(&target, &data)?;
                }
            }
            if !report_path.exists() {
                save(&report_path, &report_bytes)?;
            }
        }
        Err(error) => {
            report.gap = Some(error.to_string().chars().take(1000).collect());
            save_report(destination, &report)?;
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
