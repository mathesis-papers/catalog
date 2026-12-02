//! Finite navigation for the five transferred core repositories. Mathematical
//! and provider records keep their original names; only transport addresses move.
use crate::common::*;
use serde_json::Value;

#[derive(Clone, Copy, Debug)]
pub(super) struct Core {
    pub old: &'static str,
    pub current: &'static str,
    pub id: u64,
    pub private: bool,
}
pub(super) const CORES: [Core; 5] = [
    Core {
        old: "mathesis-papers/catalog",
        current: "the-omega-institute/mathesis-catalog",
        id: 1455219990,
        private: false,
    },
    Core {
        old: "mathesis-papers/contribute",
        current: "the-omega-institute/mathesis-contribute",
        id: 1475848738,
        private: false,
    },
    Core {
        old: "mathesis-papers/formalization",
        current: "the-omega-institute/mathesis-formalization",
        id: 1456642364,
        private: false,
    },
    Core {
        old: "mathesis-papers/paper-template",
        current: "the-omega-institute/mathesis-paper-template",
        id: 1455220077,
        private: false,
    },
    Core {
        old: "mathesis-papers/production-state",
        current: "the-omega-institute/mathesis-production-state",
        id: 1464303124,
        private: true,
    },
];
pub fn navigation(repository: &str) -> &str {
    CORES
        .iter()
        .find(|r| repository == r.old || repository == r.current)
        .map_or(repository, |r| r.current)
}
pub(crate) fn same_navigation(left: &str, right: &str) -> bool {
    left == right
        || CORES.iter().any(|core| {
            [core.old, core.current].contains(&left) && [core.old, core.current].contains(&right)
        })
}
pub(super) struct Route {
    pub core: &'static Core,
    pub path: String,
    pub paper_destination: bool,
}
fn tail<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    path.strip_prefix(prefix)
        .filter(|s| s.is_empty() || s.starts_with('/') || s.starts_with('?'))
}
pub(super) fn api_route(method: &str, path: &str, body: Option<&Value>) -> Result<Option<Route>> {
    for core in &CORES {
        let suffix = tail(path, &format!("/repos/{}", core.old))
            .or_else(|| tail(path, &format!("/repos/{}", core.current)))
            .or_else(|| tail(path, &format!("/repositories/{}", core.id)));
        let Some(suffix) = suffix else {
            continue;
        };
        let generation = core.old == "mathesis-papers/paper-template" && suffix == "/generate";
        if generation {
            ensure(
                method == "POST" && body.is_some_and(|b| b["owner"] == super::ORG),
                "core template generation requires the paper destination owner and its credential",
            )?;
        }
        let mut destination = if generation {
            format!("/repos/{}{suffix}", core.current)
        } else {
            format!("/repositories/{}{suffix}", core.id)
        };
        // A transferred branch remains the same branch; GitHub's PR head filter
        // must use its actual current owner to recover an existing maintenance PR.
        if destination.contains('?') {
            let mut parsed = url::Url::parse(&format!("https://api.github.com{destination}"))
                .map_err(|_| Error::Invalid("invalid core GitHub query".into()))?;
            let query: Vec<_> = parsed
                .query_pairs()
                .map(|(k, v)| {
                    let value = if k == "head" {
                        v.strip_prefix("mathesis-papers:")
                            .map(|branch| format!("the-omega-institute:{branch}"))
                            .unwrap_or_else(|| v.to_string())
                    } else {
                        v.to_string()
                    };
                    (k.to_string(), value)
                })
                .collect();
            parsed.query_pairs_mut().clear().extend_pairs(query);
            destination = format!("{}?{}", parsed.path(), parsed.query().unwrap_or_default());
        }
        return Ok(Some(Route {
            core,
            path: destination,
            paper_destination: generation,
        }));
    }
    Ok(None)
}
pub(super) fn public_url(input: &str) -> Result<String> {
    let mut parsed =
        url::Url::parse(input).map_err(|_| Error::Invalid("invalid public URL".into()))?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.fragment().is_some()
    {
        return Ok(input.into());
    }
    let host = parsed.host_str().unwrap_or_default();
    if host == "api.github.com" {
        let path = format!(
            "{}{}",
            parsed.path(),
            parsed.query().map(|q| format!("?{q}")).unwrap_or_default()
        );
        if let Some(route) = api_route("GET", &path, None)? {
            ensure(
                !route.core.private,
                "private core state requires the authenticated core transport",
            )?;
            return Ok(format!("https://api.github.com{}", route.path));
        }
    } else if ["raw.githubusercontent.com", "codeload.github.com"].contains(&host) {
        for core in &CORES {
            if let Some(suffix) = tail(parsed.path(), &format!("/{}", core.old))
                .or_else(|| tail(parsed.path(), &format!("/{}", core.current)))
            {
                ensure(
                    !core.private,
                    "private core state cannot be fetched as a public source",
                )?;
                parsed.set_path(&format!("/{}{suffix}", core.current));
                return Ok(parsed.into());
            }
        }
    }
    Ok(input.into())
}

#[cfg(test)]
mod tests;
