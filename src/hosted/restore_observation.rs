//! Latest failed saved-source preflight, separate from the historical failure.
use super::*;
use sha2::{Digest, Sha256};
use std::io::Read;

pub(super) const FIELD: &str = "source_restore_observation";
const CONTEXT_LIMIT: u64 = 16 * 1024 * 1024;

fn context_file(stage: &Path, name: &str) -> Value {
    let observed = (|| -> Result<String> {
        let path = confined(stage, name)?;
        ensure(
            fs::symlink_metadata(&path)?.is_file(),
            "stage context is not a file",
        )?;
        let mut file = fs::File::open(path)?.take(CONTEXT_LIMIT + 1);
        let mut hasher = Sha256::new();
        let mut length = 0_u64;
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = file.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            length += count as u64;
            ensure(
                length <= CONTEXT_LIMIT,
                "stage context exceeds observation bound",
            )?;
            hasher.update(&buffer[..count]);
        }
        Ok(format!("{:x}", hasher.finalize()))
    })();
    match observed {
        Ok(hash) => json!({"state":"observed","sha256":hash}),
        Err(_) => json!({"state":"unavailable","sha256":null}),
    }
}

fn observation(stage: &Path, error: &Error) -> Value {
    let class = match error {
        Error::Invalid(_) => "invalid",
        Error::Conflict(_) => "conflict",
        Error::Retryable(_) => "retryable",
        Error::Dependency(_) => "dependency",
        Error::Uncertain(_) => "uncertain",
        Error::Http { .. } | Error::GitTreeBlobUnavailable { .. } => "http",
        Error::Command(_) => "command",
        Error::Io(_) => "io",
        Error::Json(_) => "json",
    };
    let mut result = json!({"schema":"mathesis.source-restore-observation.v1","outcome":"deferred",
        "stage_context":{"meaning":"Raw files observed for correlation; no stage validation is asserted.",
            "seal":context_file(stage,"seal.json"),"plan":context_file(stage,"plan.json")},
        "error":{"class":class,"reason":error.to_string().chars().take(1000).collect::<String>()}});
    if let Error::Http {
        status,
        code,
        field,
        ..
    } = error
    {
        result["error"]["status"] = json!(status);
        result["error"]["code"] = json!(code
            .as_ref()
            .map(|text| text.chars().take(128).collect::<String>()));
        result["error"]["field"] = json!(field
            .as_ref()
            .map(|text| text.chars().take(128).collect::<String>()));
    } else if matches!(error, Error::GitTreeBlobUnavailable { .. }) {
        result["error"]["status"] = json!(422);
    }
    result
}

/// Call only after a read-only/local preparation failure, never after an SDK
/// admission, ledger transition, or ready-file failure. A failed observation CAS
/// propagates unchanged; no stale checkpoint or historical error is rewritten.
pub(super) fn deferred(
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    stage: &Path,
    error: &Error,
) -> Result<bool> {
    ensure(
        stage_adaptation::pending_restore(state),
        "observation requires a pending original source restore",
    )?;
    let mut observed = observation(stage, error);
    let mut previous = state[FIELD].clone();
    if let Some(object) = previous.as_object_mut() {
        object.remove("observed_at");
    }
    if previous == observed {
        return Ok(false);
    }
    observed["observed_at"] = json!(now());
    let mut updated = state.clone();
    updated[FIELD] = observed;
    ledger.save(&updated)?;
    *state = updated;
    Ok(true)
}

/// Complete work is deliberately outside this boundary: SDK admission and CAS
/// failures must not be mistaken for another read-only preparation failure.
pub(super) fn preflight<T>(
    ledger: &mut Ledger<'_>,
    state: &mut Value,
    stage: &Path,
    result: Result<T>,
) -> Result<Result<T>> {
    match result {
        Ok(prepared) => Ok(Ok(prepared)),
        Err(error) => {
            deferred(ledger, state, stage, &error)?;
            Ok(Err(error))
        }
    }
}

#[cfg(test)]
mod tests;
