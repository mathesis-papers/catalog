//! Mechanical checks of model output. Nothing a model wrote is trusted: quotes
//! must be exact substrings of the copied manuscript, Lean files must have the
//! pinned target shape, and every author-confirmed claim must be covered or
//! excluded. The same checks run as the agents' `direct-selfcheck` tool and as
//! the orchestrator's acceptance gate.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

pub const ROLES: [&str; 4] = ["main_result", "key_lemma", "other_result", "open_question"];
pub const FIELDS: [&str; 9] = [
    "definitions",
    "domains",
    "quantifiers",
    "assumptions",
    "conclusions",
    "boundaries",
    "nonvacuity",
    "why_useful",
    "prerequisites",
];
pub const READING_FIELDS: [&str; 5] =
    ["title", "statement", "motivation", "credit", "contribution"];
pub const PRIORITIES: [&str; 3] = ["start_here", "next", "deep"];
const MAX_FIELD: usize = 20_000;

static FORBIDDEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"\b(sorry|admit|axiom|opaque|native_decide|implemented_by|set_option|macro|elab|syntax|theorem|lemma|variable)\b",
    )
    .expect("forbidden-token pattern")
});
static COMMENTS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)--[^\n]*|/-.*?-/").expect("comment pattern"));

/// `path` resolved inside `root`, if it names an existing file there.
fn inside(dir: &Path, root: &str, path: &str) -> Option<PathBuf> {
    let root = dir.join(root).canonicalize().ok()?;
    let file = dir.join(path).canonicalize().ok()?;
    (file.starts_with(&root) && file.is_file()).then_some(file)
}

fn text(v: &Value) -> Option<&str> {
    v.as_str().filter(|t| !t.trim().is_empty())
}

/// Lean shape problems of one target file.
pub fn lean_problems(body: &str) -> Vec<String> {
    let mut p = Vec::new();
    let stripped = COMMENTS.replace_all(body, "");
    if !body.starts_with("import Mathlib\n") || body.matches("import ").count() != 1 {
        p.push("lean must start with exactly `import Mathlib`".to_owned());
    }
    if !stripped.contains("def wishpool_target_prop : Prop") {
        p.push("no `def wishpool_target_prop : Prop`".to_owned());
    }
    let bad: BTreeSet<_> = FORBIDDEN
        .find_iter(&stripped)
        .map(|m| m.as_str().to_owned())
        .collect();
    if !bad.is_empty() {
        p.push(format!("forbidden Lean tokens {bad:?}"));
    }
    p
}

/// Problems by candidate id (`_coverage` for claim coverage); empty when clean.
pub fn validate(dir: &Path) -> Result<BTreeMap<String, Vec<String>>> {
    let out = read(&dir.join("out/candidates.json"))?;
    let claims: BTreeSet<String> = arr(&read(&dir.join("input/claims.json"))?["claims"])
        .iter()
        .map(|c| s(&c["claim"]).to_owned())
        .collect();
    let mut problems: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut ids = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut members: BTreeMap<PathBuf, String> = BTreeMap::new();
    for cand in arr(&out["candidates"]) {
        let id = s(&cand["id"]).to_owned();
        let mut p = Vec::new();
        if id.is_empty() || !ids.insert(id.clone()) {
            p.push("missing or duplicate id".to_owned());
        }
        if !ROLES.contains(&s(&cand["role"])) {
            p.push(format!("bad role {}", cand["role"]));
        }
        for k in FIELDS {
            if !text(&cand["fields"][k]).is_some_and(|v| v.chars().count() <= MAX_FIELD) {
                p.push(format!("field {k} missing/oversized"));
            }
        }
        let quotes = arr(&cand["source"]);
        if quotes.is_empty() {
            p.push("no source quote".to_owned());
        }
        for q in quotes {
            let member = s(&q["member"]);
            match inside(dir, "input/manuscript", member) {
                None => p.push(format!("source member {member} absent")),
                Some(file) => {
                    if !members.contains_key(&file) {
                        let data = fs::read(&file)?;
                        members.insert(file.clone(), String::from_utf8_lossy(&data).into_owned());
                    }
                    let quote = s(&q["quote"]);
                    if quote.is_empty() || !members[&file].contains(quote) {
                        let head: String = quote.chars().take(80).collect();
                        p.push(format!("quote not an exact substring of {member}: {head}"));
                    }
                }
            }
        }
        match inside(dir, "out/lean", s(&cand["lean_file"])) {
            None => p.push("lean file absent".to_owned()),
            Some(file) => p.extend(lean_problems(&fs::read_to_string(file)?)),
        }
        seen.extend(arr(&cand["claims"]).iter().map(|c| s(c).to_owned()));
        if !p.is_empty() {
            problems.entry(id).or_default().extend(p);
        }
    }
    for e in arr(&out["excluded"]) {
        seen.extend(arr(&e["claims"]).iter().map(|c| s(c).to_owned()));
    }
    let missing: Vec<_> = claims.difference(&seen).collect();
    if !missing.is_empty() {
        problems
            .entry("_coverage".into())
            .or_default()
            .push(format!("claims neither covered nor excluded: {missing:?}"));
    }
    Ok(problems)
}

/// Problems of `out/reading.json`; empty when clean.
pub fn validate_reading(dir: &Path) -> Result<Vec<String>> {
    let ids: BTreeSet<String> = arr(&read(&dir.join("out/candidates.json"))?["candidates"])
        .iter()
        .map(|c| s(&c["id"]).to_owned())
        .collect();
    let reading = read(&dir.join("out/reading.json"))?;
    let empty = serde_json::Map::new();
    let entries = reading["entries"].as_object().unwrap_or(&empty);
    let mut problems = Vec::new();
    let keys: BTreeSet<String> = entries.keys().cloned().collect();
    if keys != ids {
        problems.push(format!("entries {keys:?} differ from candidates {ids:?}"));
    }
    let mut graph: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (id, e) in entries {
        for lang in ["en", "zh"] {
            for k in READING_FIELDS {
                let limit = if k == "title" { 2000 } else { MAX_FIELD };
                if !text(&e["reading"][lang][k]).is_some_and(|v| v.chars().count() <= limit) {
                    problems.push(format!("{id} reading.{lang}.{k} missing/oversized"));
                }
            }
            if !e["reason"][lang].is_string() {
                problems.push(format!("{id} reason.{lang} missing"));
            }
        }
        if !PRIORITIES.contains(&s(&e["priority"])) {
            problems.push(format!("{id} bad priority"));
        }
        let deps: Vec<&str> = arr(&e["dependencies"]).iter().map(s).collect();
        if deps.iter().any(|d| !ids.contains(*d) || d == id) {
            problems.push(format!("{id} bad dependencies"));
        }
        graph.insert(id, deps.into_iter().filter(|d| ids.contains(*d)).collect());
    }
    fn cyclic<'a>(
        n: &'a str,
        g: &BTreeMap<&'a str, Vec<&'a str>>,
        done: &mut BTreeSet<&'a str>,
        path: &mut BTreeSet<&'a str>,
    ) -> bool {
        if path.contains(n) {
            return true;
        }
        if !done.insert(n) {
            return false;
        }
        path.insert(n);
        let bad = g
            .get(n)
            .into_iter()
            .flatten()
            .any(|m| cyclic(m, g, done, path));
        path.remove(n);
        bad
    }
    let (mut done, mut path) = (BTreeSet::new(), BTreeSet::new());
    if graph
        .keys()
        .any(|n| cyclic(n, &graph, &mut done, &mut path))
    {
        problems.push("dependency cycle".into());
    }
    Ok(problems)
}
