//! A selector over the existing original-job recovery; never new admission.
use super::*;

pub(crate) fn validate_key(key: &str) -> Result<()> {
    ensure(
        key.len() == 64
            && key
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "material key must be its exact 64-character lowercase SHA-256",
    )
}

pub(crate) fn check_ready(workspace: &Path, key: &str) -> Result<()> {
    let path = workspace.join("ready.json");
    match fs::symlink_metadata(&path) {
        Ok(metadata) => {
            ensure(
                metadata.is_file(),
                "material ready marker must be a regular file",
            )?;
            ensure(
                read(&path)?["key"] == key,
                "workspace contains a ready marker for another material job; use a separate workspace",
            )
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(super) fn jobs(all: &[Value], key: Option<&str>) -> Result<Vec<Value>> {
    if let Some(key) = key {
        validate_key(key)?;
        let mut matches = all.iter().filter(|job| job["key"] == key);
        let original = matches.next().ok_or_else(|| {
            Error::Invalid("selected original material job does not exist".into())
        })?;
        ensure(
            matches.next().is_none(),
            "selected original material key is ambiguous",
        )?;
        ensure(
            owns_material_job(original),
            "selected job is not an original material operation",
        )?;
        Ok(vec![original.clone()])
    } else {
        Ok(all
            .iter()
            .filter(|job| owns_material_job(job))
            .cloned()
            .collect())
    }
}

#[cfg(test)]
mod tests;
