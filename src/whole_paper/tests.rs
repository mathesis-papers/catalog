//! Packet/transport fixtures, not mathematical audits or proof CI evidence.
use super::*;

const PAPER: &str = include_str!("../../tests/fixtures/whole-paper/prose-paper.txt");
const EXISTING: &str = r#"import Mathlib
def fixtureClosure (X : Type) (C : Set X → Set X) : Prop :=
  (∀ S, S ⊆ C S) ∧ Monotone C ∧ (∀ S, C (C S) = C S)
def wishpool_target_prop : Prop :=
  ∀ (X : Type) (C : Set X → Set X), fixtureClosure X C →
    ∀ (F : Set (Set X)), (∀ S ∈ F, C S = S) → C (sInter F) = sInter F
"#;

#[test]
fn new_whole_paper_navigation_preserves_origin_plan_requests_and_strict_pure_loader() {
    use crate::paper_targets::location::RepositoryOrigin;
    let mut original = fixture();
    let packet: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/paper-targets/repository-location.json"
    ))
    .unwrap();
    original.input.repository = s(&packet["continuity"]["origin_repository"]).into();
    original.registry["repository"] = json!(original.input.repository);
    let sources = original
        .sources
        .iter()
        .map(|s| (s.member.path.clone(), s.text.as_bytes().to_vec()))
        .collect();
    let targets = original
        .existing_targets
        .iter()
        .map(|(id, text)| (id.clone(), text.as_bytes().to_vec()))
        .collect();
    let registry = packed(&original.registry);
    let plan =
        plan_from_bytes(&original.input, &sources, &registry, &targets, &execution()).unwrap();
    let origin = RepositoryOrigin::captured(
        &original.input.repository,
        &original.registry,
        &packet["repository"],
        s(&packet["checked_revision"]),
        Some(s(&packet["merged_continuity"]).as_bytes()),
        &packet,
    )
    .unwrap();
    let before = operation(
        &plan,
        Stage::Proposal,
        None,
        "cma",
        "collection",
        crate::provider::ORIGIN,
    )
    .unwrap();
    let mut input = original.input.clone();
    input.repository = origin.current().into();
    assert!(plan_from_bytes(&input, &sources, &registry, &targets, &execution()).is_err());
    for _ in 0..2 {
        let migrated =
            plan_from_bytes_at_origin(&input, &sources, &registry, &targets, &execution(), &origin)
                .unwrap();
        assert_eq!(migrated, plan);
        assert_eq!(
            operation(
                &migrated,
                Stage::Proposal,
                None,
                "cma",
                "collection",
                crate::provider::ORIGIN
            )
            .unwrap(),
            before
        );
        validate_plan(&migrated).unwrap();
    }
    input.repository = "foreign/copied-source".into();
    assert!(plan_from_bytes_at_origin(
        &input,
        &sources,
        &registry,
        &targets,
        &execution(),
        &origin
    )
    .is_err());
}

fn execution() -> Value {
    let policy = "Fixture of the caller-owned native execution policy; no backend is invoked.";
    let schema = r#"{"$id":"mathesis.paper-intake.v1"}"#;
    json!({"schema":"mathesis.paper-execution-policy.v1","model":"caller-selected-model",
        "reasoning_effort":"high","deadline_seconds":900,"output_bytes":512*1024,
        "policy":policy,"policy_sha256":sha(policy.as_bytes()),"intake_schema":schema,
        "intake_schema_sha256":sha(schema.as_bytes())})
}
pub(crate) fn fixture() -> Plan {
    fixture_in("fixture-owner/closure-paper")
}
/// The same fixture bound to another repository, hence another plan key.
pub(crate) fn fixture_in(repository: &str) -> Plan {
    let input = Input {
        schema: INPUT_SCHEMA.into(),
        repository: repository.into(),
        branch: "main".into(),
        base_revision: "a".repeat(40),
        members: vec![Member {
            revision: "a".repeat(40),
            path: "paper.txt".into(),
            sha256: sha(PAPER.as_bytes()),
        }],
        authors: vec!["Teaching fixture authors".into()],
        prior_credit: "Teaching example; no original research or proof credit is asserted.".into(),
    };
    let registry = json!({"schema":"mathesis.paper-targets.v1","repository":input.repository,"branch":"main",
        "environment":{"lean":"caller-pinned-fixture","mathlib":"b".repeat(40)},"targets":{"intersections":{
        "kind":"written-result","state":"preparing","target_digest":sha(EXISTING.as_bytes()),
        "source":{"revision":input.base_revision,"path":"paper.txt","sha256":sha(PAPER.as_bytes()),
            "locator":"intersection paragraph","authors":input.authors,"prior_credit":input.prior_credit}}}});
    plan_from_bytes(
        &input,
        &BTreeMap::from([("paper.txt".into(), PAPER.as_bytes().to_vec())]),
        &packed(&registry),
        &BTreeMap::from([("intersections".into(), EXISTING.as_bytes().to_vec())]),
        &execution(),
    )
    .map(legacy_plan)
    .unwrap()
}
/// A source-first (independent) plan over the same fixture paper, bound to
/// another repository so distinct works get distinct plan keys.
pub(crate) fn source_first_fixture_in(repository: &str) -> Plan {
    let original = fixture_in(repository);
    let environment = original.registry["environment"].clone();
    let file = "fixture profile bytes";
    let context = SourcePreparation {
        pdf_reading: None,
        work: json!({"publication":"public","license":"CC-BY-4.0","work":repository.rsplit('/').next().unwrap(),"current_version":1,"source":{"sha256":"f".repeat(64),"bytes":100}}),
        repository_id: 123,
        current_repository: original.input.repository.clone(),
        tree: "d".repeat(40),
        archive_format: "zip".into(),
        archive_members: original
            .input
            .members
            .iter()
            .map(|m| (m.path.clone(), m.clone()))
            .collect(),
        member_kinds: original
            .input
            .members
            .iter()
            .map(|m| (m.path.clone(), member_kind(&m.path).into()))
            .collect(),
        registry_original_utf8: None,
        prior_formalization: json!({"coverage":"unknown","published_index":[]}),
        profile: json!({"schema":"mathesis.paper-preparation-profile.v1","profile":"mathlib","environment":environment,"files":{"lean-toolchain":file},"file_sha256":{"lean-toolchain":sha(file.as_bytes())}}),
    };
    source_first_plan(
        &original.input,
        &original
            .sources
            .iter()
            .map(|s| (s.member.path.clone(), s.text.as_bytes().to_vec()))
            .collect(),
        &BTreeMap::new(),
        context,
        &execution(),
    )
    .unwrap()
}
fn paragraph(index: usize) -> String {
    PAPER.split("\n\n").nth(index).unwrap().trim_end().into()
}
fn clause(id: &str, paragraph_index: usize, facets: Vec<Facet>) -> Clause {
    Clause {
        id: id.into(),
        source: Anchor {
            member: "paper.txt".into(),
            quote: paragraph(paragraph_index),
            occurrence: 0,
        },
        facets,
    }
}
fn reading(text: &str, clause_ids: &[&str]) -> SourcedText {
    SourcedText {
        text: text.into(),
        clauses: clause_ids.iter().map(|s| (*s).into()).collect(),
        support: Support::Explicit,
    }
}
#[allow(clippy::too_many_arguments)]
fn entry(
    id: &str,
    title: &str,
    index: usize,
    role: Role,
    mathematics: Mathematics,
    disposition: Disposition,
    relation: Relation,
) -> Entry {
    Entry {id:id.into(),title:title.into(),role,mathematics,disposition,primary:false,
        clauses:vec![clause("statement",index,vec![Facet::Conclusions]),
            clause("definitions",2,vec![Facet::Definitions,Facet::Domains,Facet::Assumptions,Facet::Prerequisites]),
            clause("credit",1,vec![Facet::Credit])],brief:None,
        prerequisites:reading("The closure operator is extensive, monotone and idempotent on subsets of X.",&["definitions"]),
        dependencies:vec![],comparisons:vec![Comparison {target_id:"intersections".into(),relation,
            argument:match relation {
                Relation::SameOrSubsumed=>"The pinned intersection proposition includes arbitrary families, so its empty-family specialization is already included.",
                _=>"This entry concerns a different construction or supporting source context; the pinned proposition is only intersection closure.",
            }.into()}],
        assessment:reading("This is a teaching fixture; it creates no research proof, authorship or publication credit.",&["credit"]),gaps:vec![]}
}
pub(crate) fn proposal(plan: &Plan) -> Decomposition {
    let definitions = entry(
        "closure-definition",
        "Closure operators and fixed sets",
        2,
        Role::Definition,
        Mathematics::NotAResult,
        Disposition::SupportingOnly,
        Relation::Distinct,
    );
    let mut intersections = entry(
        "intersection-result",
        "Intersections of fixed sets",
        3,
        Role::KeyLemma,
        Mathematics::WrittenResult,
        Disposition::ReuseExisting,
        Relation::SameOrSubsumed,
    );
    intersections.dependencies.push("closure-definition".into());
    let mut least = entry(
        "least-extension",
        "Least fixed extension",
        4,
        Role::MainResult,
        Mathematics::WrittenResult,
        Disposition::Candidate,
        Relation::Distinct,
    );
    least.primary = true;
    least.dependencies.push("closure-definition".into());
    least.clauses[0].facets.extend([
        Facet::Quantifiers,
        Facet::Boundaries,
        Facet::Nonvacuity,
        Facet::WhyUseful,
    ]);
    least.clauses[1].facets.push(Facet::Boundaries);
    least
        .clauses
        .push(clause("proof-prerequisite", 8, vec![Facet::Prerequisites]));
    least.prerequisites = reading("Idempotence makes C(S) fixed and monotonicity proves minimality; the intersection theorem is not needed.",&["proof-prerequisite"]);
    least.brief = Some(Brief {
        definitions:reading("A fixed set T satisfies C(T)=T; closure operators are extensive, monotone and idempotent.",&["definitions"]),
        domains:reading("A finite set X, an operator C on its subsets, and S contained in X.",&["definitions"]),
        quantifiers:reading("For every finite X, every closure operator C and every subset S of X.",&["statement"]),
        assumptions:reading("C is extensive, monotone and idempotent; there is no extra assumption that S is fixed.",&["definitions"]),
        conclusions:reading("C(S) is fixed, contains S, and is contained in every fixed set containing S.",&["statement"]),
        boundaries:reading("The empty X and empty S are allowed. The identity closure realizes the hypotheses.",&["definitions","statement"]),
        nonvacuity:reading("The identity closure on any finite X, including empty X, realizes all hypotheses.",&["statement"]),
        why_useful:reading("The least fixed extension is the canonical solution to a system of closure constraints.",&["statement"]),
    });
    let mut empty = entry(
        "empty-family",
        "Empty-family consequence",
        5,
        Role::OtherResult,
        Mathematics::WrittenResult,
        Disposition::ReuseExisting,
        Relation::SameOrSubsumed,
    );
    empty.dependencies.push("intersection-result".into());
    let known = entry(
        "finite-iteration",
        "Source-reported standard finite iteration",
        6,
        Role::OtherResult,
        Mathematics::WrittenResult,
        Disposition::KnownInSource,
        Relation::Distinct,
    );
    let mut question = entry(
        "weighted-question",
        "Unspecified weighted iteration",
        7,
        Role::OpenQuestion,
        Mathematics::Unresolved,
        Disposition::SourceIncomplete,
        Relation::Distinct,
    );
    question.gaps.push("The source supplies neither weights, iteration rule nor an exact bound; acquire those definitions before fixing an open proposition.".into());
    let entries = vec![definitions, intersections, least, empty, known, question];
    // The complete prose fixture has nine paragraphs, no theorem headings.
    assert_eq!(plan.blocks.len(), 9);
    let all: Vec<String> = entries.iter().map(|e| e.id.clone()).collect();
    let ids: Vec<Vec<String>> = vec![
        vec![],
        all.clone(),
        all,
        vec!["intersection-result".into()],
        vec!["least-extension".into()],
        vec!["empty-family".into()],
        vec!["finite-iteration".into()],
        vec!["weighted-question".into()],
        vec!["least-extension".into()],
    ];
    let coverage = plan
        .blocks
        .iter()
        .zip(ids)
        .map(|(block, ids)| Coverage {
            block_id: block.id.clone(),
            kind: if ids.is_empty() {
                CoverageKind::Context
            } else {
                CoverageKind::Mathematical
            },
            entries: ids,
            argument: format!(
                "This complete source paragraph is accounted for: {}",
                &PAPER[block.start..block.end]
            ),
        })
        .collect();
    Decomposition {schema:version(plan).unwrap().proposal().into(),plan_key:plan.key.clone(),producer_operation:operation_key(plan,Stage::Proposal),
        story:"A closure operator admits canonical fixed extensions. The paper records two written results, one redundant consequence, a source-reported standard construction, and an unspecified weighted question.".into(),entries,coverage,selection:None}
}

/// A later teaching-source version adds a written join result. The old target,
/// known iteration and redundant consequence retain their original identities
/// and dispositions. Both new candidates carry the very same complete map.
pub(crate) fn shared_conclusions(execution: &Value) -> (Plan, Decomposition) {
    const JOIN: &str = "For every pair of fixed sets A and B, C(A union B) is their least fixed upper bound. Extensivity places both sets inside it, and idempotence makes it fixed. Every fixed upper bound contains A union B, so the least-fixed-extension result gives minimality. This constructs joins in the lattice of closed constraints. Empty sets and empty X are allowed; the identity closure realizes the hypotheses.";
    let original = fixture();
    let mut output = proposal(&original);
    let source = format!("{PAPER}\n{JOIN}\n");
    let mut input = original.input.clone();
    input.base_revision = "c".repeat(40);
    input.members[0].revision = input.base_revision.clone();
    input.members[0].sha256 = sha(source.as_bytes());
    let plan = plan_from_bytes(
        &input,
        &BTreeMap::from([("paper.txt".into(), source.into_bytes())]),
        &packed(&original.registry),
        &BTreeMap::from([("intersections".into(), EXISTING.as_bytes().to_vec())]),
        execution,
    )
    .unwrap();
    output.schema = version(&plan).unwrap().proposal().into();
    output.plan_key = plan.key.clone();
    output.producer_operation = operation_key(&plan, Stage::Proposal);
    let least = &mut output.entries[2];
    least.clauses.push(Clause {
        id: "join-statement".into(),
        source: Anchor {
            member: "paper.txt".into(),
            quote: JOIN.into(),
            occurrence: 0,
        },
        facets: vec![
            Facet::Conclusions,
            Facet::Quantifiers,
            Facet::Assumptions,
            Facet::Boundaries,
            Facet::Nonvacuity,
            Facet::WhyUseful,
            Facet::Prerequisites,
        ],
    });
    let mut join = least.clone();
    join.id = "fixed-join".into();
    join.title = "Least fixed upper bound of two fixed sets".into();
    join.role = Role::OtherResult;
    join.primary = false;
    join.dependencies = vec!["least-extension".into()];
    join.prerequisites = reading("The join argument uses extensivity, idempotence and the preceding least-fixed-extension result.", &["join-statement"]);
    let brief = join.brief.as_mut().unwrap();
    brief.quantifiers = reading(
        "For every finite X, closure operator C and fixed subsets A and B of X.",
        &["join-statement"],
    );
    brief.assumptions = reading(
        "C is a closure operator, and A and B are fixed: C(A)=A and C(B)=B.",
        &["definitions", "join-statement"],
    );
    // These are distinct exact selections from identical clause maps.
    brief.conclusions = reading(
        "C(A union B) is the least fixed upper bound of A and B.",
        &["join-statement"],
    );
    brief.boundaries = reading(
        "Empty X, empty A and empty B are allowed; no nonempty-set hypothesis is added.",
        &["join-statement"],
    );
    brief.nonvacuity = reading(
        "The identity closure and A=B=empty realize every hypothesis, including empty X.",
        &["join-statement"],
    );
    brief.why_useful = reading(
        "This constructs joins in the lattice of closed constraints.",
        &["join-statement"],
    );
    // Reverse source inventory order to exercise dependency traversal as well.
    output.entries.insert(0, join);
    output.coverage = plan.blocks.iter().map(|block| {
        let entries: Vec<_> = output.entries.iter().filter(|entry| entry.clauses.iter().any(|clause| {
            let bound = bind(&plan, &clause.source).unwrap();
            bound.source.path == block.member && bound.start < block.end && bound.end > block.start
        })).map(|entry| entry.id.clone()).collect();
        Coverage { block_id: block.id.clone(), kind: if entries.is_empty() { CoverageKind::Context } else { CoverageKind::Mathematical }, entries,
            argument: "All exact clauses intersecting this complete source block are retained, including shared context for both written results.".into() }
    }).collect();
    (plan, output)
}

fn bytes<T: Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_vec(value).unwrap()
}
pub(crate) fn audit(plan: &Plan, proposal_bytes: &[u8]) -> Audit {
    let proposal: Decomposition = serde_json::from_slice(proposal_bytes).unwrap();
    Audit {schema:version(plan).unwrap().audit().into(),plan_key:plan.key.clone(),proposal_sha256:sha(proposal_bytes),reviewer_operation:operation_key(plan,Stage::Audit),
        disposition:AuditDisposition::Supported,
        entries:proposal.entries.iter().map(|entry|EntryAudit {entry_id:entry.id.clone(),verdict:Verdict::Matches,
            exact_statement:format!("Fixture packet check for {}; original source is retained and not replaced by a title.",entry.title),
            definitions_domains:"The source defines closure operators on subsets of a finite set; fixed means C(S)=S.".into(),
            quantifiers_assumptions:"The written conclusions range over all subsets and retain extensivity, monotonicity and idempotence.".into(),
            conclusions_boundaries:"The written result retains minimality and the empty-set case; the weighted question remains incomplete.".into(),
            nonvacuity_use:"The identity operator realizes the hypotheses, and least fixed extensions solve closure constraints.".into(),
            prerequisites_credit:"Definitions and source reasoning are retained as teaching examples with no research proof credit.".into(),
            status_and_deduplication:format!("The inventory keeps {:?} separate from {:?}; intersections retain their original owner ID.",entry.mathematics,entry.disposition),
        }).collect(),
        coverage:plan.blocks.iter().map(|b|BlockAudit {block_id:b.id.clone(),verdict:Verdict::Matches,
            argument:format!("Fixture coverage argument for complete paragraph {}. No source bytes are excluded from the packet.",b.id)}).collect(),
        omitted_source_clauses:vec![],completeness_argument:"This test packet accounts for the closure definitions, the intersection and least-extension arguments, the redundant empty-family consequence, the source-reported known iteration and the incomplete weighted question. It is a transport fixture and is not an independent mathematical audit.".into(),selection_checks:None}
}

#[test]
fn prose_paper_yields_one_complete_intake_and_explicit_other_results() {
    let plan = fixture();
    let output = bytes(&proposal(&plan));
    let result = validate(&plan, &output, &bytes(&audit(&plan, &output))).unwrap();
    assert_eq!(result.inventory.entries.len(), 6);
    assert_eq!(result.candidates.len(), 1);
    let candidate = &result.candidates[0];
    assert_eq!(candidate.entry_id, "least-extension");
    assert_eq!(candidate.intake["kind"], "written-result");
    assert_eq!(candidate.intake["source"]["sha256"], sha(PAPER.as_bytes()));
    assert!(candidate.intake["brief"]["conclusions"]
        .as_str()
        .unwrap()
        .contains("every fixed set"));
    assert_eq!(candidate.intake["brief"].as_object().unwrap().len(), 8);
    let intake: crate::paper_pipeline::Intake =
        serde_json::from_value(candidate.intake.clone()).unwrap();
    assert_eq!(intake.source.sha256, sha(PAPER.as_bytes()));
    assert!(intake.primary);
    assert!(!result.source_admitted && !result.proof_credit);
    assert_eq!(
        result.inventory.entries[5].mathematics,
        Mathematics::Unresolved
    );
    assert_eq!(
        result.inventory.entries[4].disposition,
        Disposition::KnownInSource
    );
    for clause in candidate.clauses.values() {
        assert_eq!(&PAPER[clause.start..clause.end], clause.quote);
        assert_eq!(sha(clause.quote.as_bytes()), clause.quote_sha256);
    }
}

#[test]
fn distinct_selected_conclusions_with_the_same_complete_clause_map_have_distinct_ids() {
    let (plan, output) = shared_conclusions(&execution());
    let proposal = bytes(&output);
    let handoff = validate(&plan, &proposal, &bytes(&audit(&plan, &proposal))).unwrap();
    assert_eq!(handoff.candidates.len(), 2);
    let join = &handoff.candidates[0];
    let least = &handoff.candidates[1];
    assert_eq!(join.entry_id, "fixed-join");
    assert_eq!(least.entry_id, "least-extension");
    assert_eq!(bytes(&join.clauses), bytes(&least.clauses));
    assert_eq!(join.intake["source"], least.intake["source"]);
    assert_ne!(join.intake["target_id"], least.intake["target_id"]);
    assert_eq!(join.dependency_entries, vec!["least-extension"]);
    assert!(!handoff.source_admitted && !handoff.proof_credit);
    assert_eq!(
        handoff.inventory.entries[2].disposition,
        Disposition::ReuseExisting
    );
    assert_eq!(
        handoff.inventory.entries[5].disposition,
        Disposition::KnownInSource
    );
    assert_eq!(handoff.proposal_sha256, sha(&proposal));
}

#[test]
fn candidate_identity_tracks_exact_selection_and_pins_without_local_labels_or_context() {
    let (plan, output) = shared_conclusions(&execution());
    let target_id = |plan: &Plan, output: &Decomposition| {
        let proposal = bytes(output);
        validate(plan, &proposal, &bytes(&audit(plan, &proposal)))
            .unwrap()
            .candidates
            .into_iter()
            .find(|c| c.entry_id == "least-extension")
            .unwrap()
            .intake["target_id"]
            .clone()
    };
    let original = target_id(&plan, &output);
    let mut renamed = output.clone();
    let least = renamed
        .entries
        .iter_mut()
        .find(|e| e.id == "least-extension")
        .unwrap();
    least.title = "A presentation-only title change".into();
    least
        .clauses
        .iter_mut()
        .find(|c| c.id == "statement")
        .unwrap()
        .id = "renamed-conclusion".into();
    let brief = least.brief.as_mut().unwrap();
    for field in [
        &mut brief.quantifiers,
        &mut brief.conclusions,
        &mut brief.boundaries,
        &mut brief.nonvacuity,
        &mut brief.why_useful,
    ] {
        for id in &mut field.clauses {
            if id.as_str() == "statement" {
                *id = "renamed-conclusion".into();
            }
        }
    }
    least.clauses.reverse();
    // Unselected shared context may change without manufacturing a new result.
    least.clauses.retain(|c| c.id != "join-statement");
    assert_eq!(target_id(&plan, &renamed), original);

    let mut input = plan.input.clone();
    input.members[0].revision = "e".repeat(40);
    input.base_revision = input.members[0].revision.clone();
    let repinned = plan_from_bytes(
        &input,
        &BTreeMap::from([("paper.txt".into(), plan.sources[0].text.as_bytes().to_vec())]),
        &packed(&plan.registry),
        &BTreeMap::from([("intersections".into(), EXISTING.as_bytes().to_vec())]),
        &execution(),
    )
    .unwrap();
    let mut repinned_output = output;
    repinned_output.plan_key = repinned.key.clone();
    repinned_output.producer_operation = operation_key(&repinned, Stage::Proposal);
    assert_ne!(target_id(&repinned, &repinned_output), original);
}

#[test]
fn duplicate_generated_identity_from_conclusion_aliases_cannot_yield_a_handoff() {
    let plan = fixture();
    let mut output = proposal(&plan);
    let first = &mut output.entries[2];
    let mut alias = first.clauses[0].clone();
    alias.id = "statement-alias".into();
    first.clauses.push(alias);
    let mut second = first.clone();
    second.id = "alias-result".into();
    second.primary = false;
    second
        .brief
        .as_mut()
        .unwrap()
        .conclusions
        .clauses
        .push("statement-alias".into());
    output.entries.push(second);
    for block in &mut output.coverage {
        if block.entries.iter().any(|id| id == "least-extension") {
            block.entries.push("alias-result".into());
        }
    }
    let proposal = bytes(&output);
    // Different selector lists can pass the proposal's anchor-vector check,
    // while canonical binding folds aliases to the same generated identity.
    validate_proposal(&plan, &proposal).unwrap();
    let audit = bytes(&audit(&plan, &proposal));
    let error = validate(&plan, &proposal, &audit).unwrap_err();
    assert!(error
        .to_string()
        .contains("duplicate generated candidate target ID"));
}

#[test]
fn stale_source_omitted_clause_duplicate_target_and_missing_definition_fail() {
    let plan = fixture();
    let original = proposal(&plan);
    let mut stale = original.clone();
    stale.entries[2].clauses[0].source.quote = "C(S) is least only when S is already fixed".into();
    assert!(validate_proposal(&plan, &bytes(&stale)).is_err());
    let mut omitted = original.clone();
    omitted.coverage.remove(4);
    assert!(validate_proposal(&plan, &bytes(&omitted)).is_err());
    let mut duplicate = original.clone();
    duplicate.entries[2].comparisons[0].relation = Relation::SameOrSubsumed;
    assert!(validate_proposal(&plan, &bytes(&duplicate)).is_err());
    let mut no_definition = original.clone();
    no_definition.entries[2]
        .clauses
        .retain(|c| c.id != "definitions");
    assert!(validate_proposal(&plan, &bytes(&no_definition)).is_err());
    let mut no_comparison = original;
    no_comparison.entries[2].comparisons.clear();
    assert!(validate_proposal(&plan, &bytes(&no_comparison)).is_err());
}

fn source_anchor_diagnostics(plan: &Plan, output: &Decomposition) -> (String, Value) {
    let error = validate_proposal(plan, &bytes(output))
        .unwrap_err()
        .to_string();
    let details = serde_json::from_str(
        error
            .strip_prefix("exact source anchor validation failed: ")
            .unwrap(),
    )
    .unwrap();
    (error, details)
}

#[test]
fn source_anchor_batch_identifies_all_entries_without_relaxing_exact_quotes_or_occurrences() {
    for plan in [fixture(), v2_plan()] {
        let original = proposal(&plan);
        let raw = bytes(&original);
        assert_eq!(bytes(&validate_proposal(&plan, &raw).unwrap()), raw);
        for out_of_range in [false, true] {
            let mut output = original.clone();
            output.entries[1].clauses[0]
                .source
                .quote
                .make_ascii_uppercase();
            if out_of_range {
                output.entries[2].clauses[0].source.occurrence = usize::MAX;
            } else {
                output.entries[2].clauses[0].source.quote = output.entries[2].clauses[0]
                    .source
                    .quote
                    .replacen("For every S", "For every\nS", 1);
            }
            let before = bytes(&output);
            let (error, batch) = source_anchor_diagnostics(&plan, &output);
            assert_eq!(batch["invalid"], 2);
            assert_eq!(batch["shown"], 2);
            assert_eq!(batch["omitted"], 0);
            for (index, entry_index) in [1usize, 2].into_iter().enumerate() {
                let row = &batch["details"][index];
                let entry = &output.entries[entry_index];
                let clause = &entry.clauses[0];
                assert_eq!(row["entry_index"], entry_index);
                assert_eq!(row["entry_id"], entry.id);
                assert_eq!(row["clause_index"], 0);
                assert_eq!(row["clause_id"], clause.id);
                assert_eq!(row["member"], "paper.txt");
                assert_eq!(row["member_truncated"], false);
                assert_eq!(row["occurrence"], clause.source.occurrence);
                assert_eq!(row["quote_sha256"], sha(clause.source.quote.as_bytes()));
                assert_eq!(
                    row["reason"],
                    "stale or invented exact source clause/occurrence"
                );
                assert!(!error.contains(&clause.source.quote));
            }
            assert_eq!(
                bytes(&output),
                before,
                "diagnosis must preserve producer bytes"
            );
            assert!(proposal_rejection_matches(&plan, &before, &json!(error)).unwrap());
            assert!(proposal_rejection_matches(
                &plan,
                &before,
                &json!("stale or invented exact source clause/occurrence")
            )
            .unwrap());
            assert!(!proposal_rejection_matches(
                &plan,
                &before,
                &json!("stale or invented exact source clause/occurrence forged suffix")
            )
            .unwrap());
        }
    }
}

#[test]
fn source_anchor_batch_caps_details_counts_omissions_and_escapes_untrusted_metadata() {
    let plan = fixture();
    let mut output = proposal(&plan);
    let mut entry = output.entries.remove(0);
    entry.id = "unsafe-entry-identifier".repeat(100);
    let oversized = "private quote bytes".repeat(4000);
    let member = format!("\"\\\n{}", "界".repeat(1000));
    entry.clauses = (0..40)
        .map(|index| Clause {
            id: if index == 0 {
                "unsafe\nclause".repeat(100)
            } else {
                format!("clause-{index}")
            },
            source: Anchor {
                member: member.clone(),
                quote: if index == 0 {
                    oversized.clone()
                } else {
                    format!("private missing quote {index}")
                },
                occurrence: usize::MAX,
            },
            facets: vec![Facet::Conclusions],
        })
        .collect();
    output.entries = vec![entry];
    let (error, batch) = source_anchor_diagnostics(&plan, &output);
    assert_eq!(batch["invalid"], 40);
    assert_eq!(batch["shown"], 16);
    assert_eq!(batch["omitted"], 24);
    assert_eq!(batch["details"].as_array().unwrap().len(), 16);
    assert_eq!(batch["details"][0]["entry_id"], Value::Null);
    assert_eq!(batch["details"][0]["clause_id"], Value::Null);
    assert_eq!(
        batch["details"][0]["reason"],
        "empty/oversized exact source clause"
    );
    assert_eq!(
        batch["details"][0]["quote_sha256"],
        sha(oversized.as_bytes())
    );
    assert_eq!(
        batch["details"][1]["reason"],
        "clause names an undeclared source member"
    );
    for row in batch["details"].as_array().unwrap() {
        assert_eq!(s(&row["member"]).chars().count(), 128);
        assert!(member.starts_with(s(&row["member"])));
        assert_eq!(row["member_truncated"], true);
    }
    assert!(error.len() < 32 * 1024);
    assert!(
        !error.contains('\n'),
        "control characters must be JSON escaped"
    );
    assert!(!error.contains(&member));
    assert!(!error.contains("private quote bytes"));
    assert!(!error.contains("private missing quote"));
    assert!(!error.contains(&output.entries[0].id));
    assert!(!error.contains(&output.entries[0].clauses[0].id));
}

#[test]
fn source_anchor_batch_checks_complete_inventory_bounds_before_scanning() {
    let plan = fixture();
    let mut output = proposal(&plan);
    output.entries[0].clauses[0].source.quote = "missing private source bytes".into();
    let mut excessive_entries = output.clone();
    excessive_entries.entries = vec![output.entries[0].clone(); 65];
    assert_eq!(
        validate_proposal(&plan, &bytes(&excessive_entries))
            .unwrap_err()
            .to_string(),
        "whole-paper proposal identity/inventory differs"
    );
    let mut excessive_clauses = output.clone();
    excessive_clauses.entries[0].clauses = vec![output.entries[0].clauses[0].clone(); 1025];
    assert_eq!(
        validate_proposal(&plan, &bytes(&excessive_clauses))
            .unwrap_err()
            .to_string(),
        "missing source clauses or clause bound exceeded"
    );
    output.entries.last_mut().unwrap().clauses.clear();
    assert_eq!(
        validate_proposal(&plan, &bytes(&output))
            .unwrap_err()
            .to_string(),
        "missing source clauses or clause bound exceeded"
    );
}

#[test]
fn every_citation_in_a_supplied_reuse_brief_requires_its_field_facet() {
    let plan = fixture();
    let mut output = proposal(&plan);
    let mut brief = output.entries[2].brief.clone().unwrap();
    brief.quantifiers = reading(
        "For every family of fixed sets, including the empty family.",
        &["statement"],
    );
    brief.conclusions = reading("The intersection of the family is fixed.", &["statement"]);
    brief.boundaries = reading(
        "The empty family has intersection X, which is fixed.",
        &["definitions", "statement"],
    );
    brief.nonvacuity = reading(
        "The empty family satisfies the premise and has fixed intersection X.",
        &["statement"],
    );
    brief.why_useful = reading(
        "Intersection combines independent closed constraints.",
        &["statement"],
    );
    let reused = &mut output.entries[1];
    assert_eq!(reused.disposition, Disposition::ReuseExisting);
    reused.clauses[0].facets.extend([
        Facet::Quantifiers,
        Facet::Boundaries,
        Facet::Nonvacuity,
        Facet::WhyUseful,
    ]);
    reused.clauses[1].facets.push(Facet::Boundaries);
    reused.brief = Some(brief);
    validate_proposal(&plan, &bytes(&output)).unwrap();

    for field in [
        "definitions",
        "domains",
        "quantifiers",
        "assumptions",
        "conclusions",
        "boundaries",
        "nonvacuity",
        "why_useful",
    ] {
        let mut invalid = serde_json::to_value(&output).unwrap();
        // Existing citations carry the field facet. This second exact clause
        // belongs to the same entry but has only Credit, so it must still fail.
        invalid["entries"][1]["brief"][field]["clauses"]
            .as_array_mut()
            .unwrap()
            .push(json!("credit"));
        let error = validate_proposal(&plan, &bytes(&invalid)).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("missing exact source support/definition/facet"),
            "{field}: {error}"
        );
    }

    output.entries[1].brief = None;
    validate_proposal(&plan, &bytes(&output)).unwrap();
    output.entries[2].brief = None;
    let error = validate_proposal(&plan, &bytes(&output)).unwrap_err();
    assert!(error
        .to_string()
        .contains("candidate lacks complete source-derived brief"));
}

#[test]
fn credit_only_bibliography_clauses_require_bound_coverage_for_every_entry_and_block() {
    let original = fixture();
    let mut output = proposal(&original);
    let bibliography = "[1] Teaching fixture authors, Closure systems. Original mathematical authorship.\n\n[2] Teaching fixture editors, Monotone maps. Prior exposition credit.";
    let source = format!("{PAPER}\n\nReferences\n\n{bibliography}\n");
    let mut input = original.input.clone();
    input.members[0].sha256 = sha(source.as_bytes());
    let plan = plan_from_bytes(
        &input,
        &BTreeMap::from([("paper.txt".into(), source.as_bytes().to_vec())]),
        &packed(&original.registry),
        &BTreeMap::from([("intersections".into(), EXISTING.as_bytes().to_vec())]),
        &execution(),
    )
    .unwrap();
    output.schema = version(&plan).unwrap().proposal().into();
    output.plan_key = plan.key.clone();
    output.producer_operation = operation_key(&plan, Stage::Proposal);
    let anchor = Anchor {
        member: "paper.txt".into(),
        quote: bibliography.into(),
        occurrence: 0,
    };
    let bound = bind(&plan, &anchor).unwrap();
    let mut intersected = Vec::new();
    for block in &plan.blocks[original.blocks.len()..] {
        let index = output.coverage.len();
        if bound.start < block.end && bound.end > block.start {
            intersected.push(index);
        }
        output.coverage.push(Coverage {
            block_id: block.id.clone(),
            kind: CoverageKind::References,
            entries: vec![],
            argument: "This bibliography block records teaching-source references and prior authorship, without asserting a new result.".into(),
        });
    }
    // References without bound clauses remain references; the original title
    // block also retains Context. Neither category is globally prohibited.
    validate_proposal(&plan, &bytes(&output)).unwrap();
    assert_eq!(intersected.len(), 2);
    let entry_ids = [output.entries[1].id.clone(), output.entries[2].id.clone()];
    for entry in &mut output.entries[1..3] {
        let credit = entry.clauses.iter_mut().find(|c| c.id == "credit").unwrap();
        assert_eq!(credit.facets, vec![Facet::Credit]);
        credit.source = anchor.clone();
    }
    for kind in [CoverageKind::Mathematical, CoverageKind::Uncertain] {
        for &index in &intersected {
            output.coverage[index].kind = kind;
            output.coverage[index].entries = entry_ids.to_vec();
        }
        validate_proposal(&plan, &bytes(&output)).unwrap();
    }
    for &index in &intersected {
        for kind in [CoverageKind::References, CoverageKind::Context] {
            let mut invalid = output.clone();
            invalid.coverage[index].kind = kind;
            let error = validate_proposal(&plan, &bytes(&invalid)).unwrap_err();
            assert!(error
                .to_string()
                .contains("exact mathematical clause omitted/misclassified"));
        }
        for id in &entry_ids {
            let mut invalid = output.clone();
            invalid.coverage[index].entries.retain(|entry| entry != id);
            let error = validate_proposal(&plan, &bytes(&invalid)).unwrap_err();
            assert!(error
                .to_string()
                .contains("exact mathematical clause omitted/misclassified"));
        }
    }
}

#[test]
fn unclear_question_and_written_results_cannot_be_promoted_to_unsolved_targets() {
    let plan = fixture();
    let mut output = proposal(&plan);
    output.entries[5].disposition = Disposition::Candidate;
    assert!(validate_proposal(&plan, &bytes(&output)).is_err());
    let mut output = proposal(&plan);
    output.entries[2].role = Role::OpenQuestion;
    assert!(validate_proposal(&plan, &bytes(&output)).is_err());
    let mut output = proposal(&plan);
    output.entries[4].mathematics = Mathematics::Unresolved;
    assert!(validate_proposal(&plan, &bytes(&output)).is_err());
}

#[test]
fn audit_gap_omission_and_exact_original_bytes_are_enforced() {
    let plan = fixture();
    let mut weakened = proposal(&plan);
    weakened.entries[2].brief.as_mut().unwrap().conclusions.text =
        "C(S) is fixed when S is already fixed.".into();
    let output = bytes(&weakened);
    // Mechanical support alone cannot detect arbitrary semantic weakening. A
    // substantive independent operation must reject it, and even support is
    // only a candidate for the original per-target owner-admission route.
    let mut review = audit(&plan, &output);
    review.entries[2].verdict = Verdict::Gap;
    review.entries[2].conclusions_boundaries = "The proposed conclusion loses minimality and restricts S to an already fixed set, weakening the complete source.".into();
    assert!(validate(&plan, &output, &bytes(&review)).is_err());
    review.disposition = AuditDisposition::Revise;
    assert!(validate(&plan, &output, &bytes(&review))
        .unwrap()
        .candidates
        .is_empty());
    let mut missing = audit(&plan, &output);
    missing.omitted_source_clauses.push(Anchor {
        member: "paper.txt".into(),
        quote: paragraph(4),
        occurrence: 0,
    });
    assert!(validate(&plan, &output, &bytes(&missing)).is_err());
    let mut incomplete = audit(&plan, &output);
    incomplete.coverage.pop();
    assert!(validate(&plan, &output, &bytes(&incomplete)).is_err());
    let mut changed_bytes = output.clone();
    changed_bytes.push(b'\n');
    assert!(validate(&plan, &changed_bytes, &bytes(&audit(&plan, &output))).is_err());
}

#[test]
fn policy_bytes_pins_registry_and_original_operation_are_preserved() {
    let plan = fixture();
    let output = bytes(&proposal(&plan));
    let local = operation(
        &plan,
        Stage::Proposal,
        None,
        "local-codex",
        "",
        crate::provider::ORIGIN,
    )
    .unwrap();
    let cma = operation(
        &plan,
        Stage::Proposal,
        None,
        "cma",
        "existing-workspace",
        crate::provider::ORIGIN,
    )
    .unwrap();
    assert_eq!(local["key"], cma["key"]);
    assert_eq!(
        local["request"]["initial_message"],
        cma["request"]["initial_message"]
    );
    assert_eq!(
        local["request"]["profile"]["model"],
        "caller-selected-model"
    );
    let audited = operation(
        &plan,
        Stage::Audit,
        Some(&output),
        "local-codex",
        "",
        crate::provider::ORIGIN,
    )
    .unwrap();
    assert_ne!(local["key"], audited["key"]);
    assert_eq!(audited["identity"]["proposal_digest"], sha(&output));
    let mut changed = plan.clone();
    changed.sources[0].text.push_str("Unpinned new conclusion.");
    assert!(validate_proposal(&changed, &output).is_err());
    let mut changed = plan.clone();
    changed.registry["environment"]["lean"] = json!("untrusted-change");
    assert!(validate_proposal(&changed, &output).is_err());
    let mut changed = plan.clone();
    changed.resources["instructions"] = json!("skip the audit");
    assert!(validate_proposal(&changed, &output).is_err());
    let mut oversized = output.clone();
    oversized.resize(512 * 1024 + 1, b' ');
    assert!(validate_proposal(&plan, &oversized).is_err());
    let mut substituted = audit(&plan, &output);
    substituted.reviewer_operation = operation_key(&plan, Stage::Proposal);
    assert!(validate(&plan, &output, &bytes(&substituted)).is_err());
}

#[test]
fn cross_member_definition_is_retained_as_an_integration_gap() {
    let plan = fixture();
    let appendix = "The auxiliary weight function is not specified in the main manuscript.\n";
    let mut input = plan.input.clone();
    input.members.push(Member {
        revision: input.base_revision.clone(),
        path: "appendix.txt".into(),
        sha256: sha(appendix.as_bytes()),
    });
    let multi = plan_from_bytes(
        &input,
        &BTreeMap::from([
            ("paper.txt".into(), PAPER.as_bytes().to_vec()),
            ("appendix.txt".into(), appendix.as_bytes().to_vec()),
        ]),
        &packed(&plan.registry),
        &BTreeMap::from([("intersections".into(), EXISTING.as_bytes().to_vec())]),
        &execution(),
    )
    .unwrap();
    let mut output = proposal(&plan);
    output.schema = version(&multi).unwrap().proposal().into();
    output.plan_key = multi.key.clone();
    output.producer_operation = operation_key(&multi, Stage::Proposal);
    output.entries[2].clauses.push(Clause {
        id: "auxiliary-definition".into(),
        source: Anchor {
            member: "appendix.txt".into(),
            quote: appendix.trim_end().into(),
            occurrence: 0,
        },
        facets: vec![Facet::Definitions],
    });
    output.coverage.push(Coverage {block_id:multi.blocks.last().unwrap().id.clone(),kind:CoverageKind::Uncertain,
        entries:vec!["least-extension".into()],argument:"The prerequisite definition is supplied in a second pinned source member; the existing single-member Intake cannot carry both.".into()});
    assert!(validate_proposal(&multi, &bytes(&output)).is_err());
    // Moving the appendix anchor into a supporting dependency cannot hide the
    // same per-target reader limitation.
    let appendix_clause = output.entries[2].clauses.pop().unwrap();
    output.entries[0].clauses.push(appendix_clause);
    output.coverage.last_mut().unwrap().entries = vec!["closure-definition".into()];
    assert!(validate_proposal(&multi, &bytes(&output)).is_err());
    output.entries[2].disposition = Disposition::SourceIncomplete;
    output.entries[2].gaps.push("The current per-target source reader accepts one member; its prerequisite would require an explicit multi-member source contract.".into());
    let output = bytes(&output);
    assert!(validate(&multi, &output, &bytes(&audit(&multi, &output)))
        .unwrap()
        .candidates
        .is_empty());
}

#[test]
fn missing_and_cyclic_prerequisites_are_rejected_without_partial_handoff() {
    let plan = fixture();
    let mut output = proposal(&plan);
    output.entries[0]
        .dependencies
        .push("absent-definition".into());
    assert!(validate_proposal(&plan, &bytes(&output)).is_err());
    let mut output = proposal(&plan);
    output.entries[0]
        .dependencies
        .push("least-extension".into());
    assert!(validate_proposal(&plan, &bytes(&output)).is_err());
    let mut output = proposal(&plan);
    output.entries[0].disposition = Disposition::SourceIncomplete;
    output.entries[0].gaps.push("The source's idempotence definition is missing; acquire its exact definition before preparing dependent targets.".into());
    assert!(validate_proposal(&plan, &bytes(&output)).is_err());
}

#[test]
fn real_hanna_oracle_excerpts_cannot_masquerade_as_the_complete_pinned_member() {
    let oracle: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/whole-paper/hanna-source-oracle.json"
    ))
    .unwrap();
    let mut excerpt = Vec::new();
    for clause in oracle["clauses"].as_array().unwrap() {
        let source = &clause["source"];
        let quote = s(&source["exact_quote"]);
        assert_eq!(sha(quote.as_bytes()), s(&source["quote_sha256"]));
        assert_eq!(
            quote.len() as u64,
            source["byte_end_exclusive"].as_u64().unwrap() - source["byte_start"].as_u64().unwrap()
        );
        assert_eq!(source["sha256"], oracle["source"]["sha256"]);
        excerpt.extend_from_slice(quote.as_bytes());
        excerpt.push(b'\n');
    }
    let member: Member = serde_json::from_value(json!({"revision":oracle["source"]["revision"],
        "path":oracle["source"]["path"],"sha256":oracle["source"]["sha256"]}))
    .unwrap();
    let input = Input {
        schema: INPUT_SCHEMA.into(),
        repository: s(&oracle["repository"]).into(),
        branch: "main".into(),
        base_revision: member.revision.clone(),
        members: vec![member.clone()],
        authors: vec!["Haobo Ma".into(), "Wenlin Zhang".into()],
        prior_credit: serde_json::to_string(&oracle["original_credit"]).unwrap(),
    };
    let registry = json!({"schema":"mathesis.paper-targets.v1","repository":input.repository,"branch":"main", "environment":{},"targets":{}});
    assert!(plan_from_bytes(
        &input,
        &BTreeMap::from([(member.path, excerpt)]),
        &packed(&registry),
        &BTreeMap::new(),
        &execution()
    )
    .is_err());
}

#[test]
fn retained_policy_is_used_verbatim_after_a_catalog_policy_deployment() {
    let mut plan = fixture();
    let instructions = "A retained previous compatible v1 discovery instruction bundle. Preserve this original request exactly.";
    plan.resources["instructions"] = json!(instructions);
    plan.resources["instructions_sha256"] = json!(sha(instructions.as_bytes()));
    plan.key = sha(&packed(&json!({"schema":INPUT_SCHEMA,"input":plan.input,
        "registry_sha256":plan.registry_sha256,"registry":plan.registry,
        "existing_targets":plan.existing_targets,"resources":plan.resources})));
    let op = operation(
        &plan,
        Stage::Proposal,
        None,
        "local-codex",
        "local",
        crate::provider::ORIGIN,
    )
    .unwrap();
    assert!(s(&op["request"]["initial_message"]).starts_with(instructions));
    assert!(validate_proposal(&plan, &bytes(&proposal(&plan))).is_ok());
}

#[test]
fn binary_documents_are_not_readable_whole_papers_even_when_bytes_are_utf8() {
    let plan = fixture();
    for source in [
        b"%PDF-1.4\nASCII PDF is not extracted manuscript text".as_slice(),
        b"PK\x03\x04archive",
        b"text\0binary",
    ] {
        let mut input = plan.input.clone();
        input.members[0].sha256 = sha(source);
        assert!(plan_from_bytes(
            &input,
            &BTreeMap::from([("paper.txt".into(), source.to_vec())]),
            &packed(&plan.registry),
            &BTreeMap::from([("intersections".into(), EXISTING.as_bytes().to_vec())]),
            &execution()
        )
        .is_err());
    }
}

#[test]
fn file_loading_shape_uses_provided_context_and_independent_missing_dependency_audit() {
    let original = fixture();
    let main = format!("{PAPER}\n\\input{{appendix.tex}}\n");
    let appendix = "Ancillary fixture context; no additional mathematical statement.\n";
    let mut input = original.input.clone();
    input.members[0].sha256 = sha(main.as_bytes());
    input.members.push(Member {
        revision: input.base_revision.clone(),
        path: "appendix.tex".into(),
        sha256: sha(appendix.as_bytes()),
    });
    let sources = BTreeMap::from([
        ("paper.txt".into(), main.into_bytes()),
        ("appendix.tex".into(), appendix.as_bytes().to_vec()),
    ]);
    let targets = BTreeMap::from([("intersections".into(), EXISTING.as_bytes().to_vec())]);
    let plan = plan_from_bytes(
        &input,
        &sources,
        &packed(&original.registry),
        &targets,
        &execution(),
    )
    .unwrap();
    let mut output = proposal(&original);
    output.schema = version(&plan).unwrap().proposal().into();
    output.plan_key = plan.key.clone();
    output.producer_operation = operation_key(&plan, Stage::Proposal);
    // Retain complete byte coverage; the additional provided context is not
    // itself another target, and no theorem is inferred from a TeX directive.
    for block in plan.blocks.iter().skip(original.blocks.len()) {
        output.coverage.push(Coverage {block_id:block.id.clone(), kind:CoverageKind::Context,
            entries:vec![], argument:"This fixture block supplies the file-loading directive or its explicitly provided nonmathematical appendix context.".into()});
    }
    let proposal = bytes(&output);
    assert_eq!(
        validate(&plan, &proposal, &bytes(&audit(&plan, &proposal)))
            .unwrap()
            .candidates
            .len(),
        1
    );
    // Even mechanically valid complete packets cannot certify an unresolved
    // external dependency. The independent audit retains its gap, with zero
    // candidate handoff; the host does not add a regex-based truth rule.
    let mut review = audit(&plan, &proposal);
    review.disposition = AuditDisposition::Revise;
    review.coverage.last_mut().unwrap().verdict = Verdict::Gap;
    review.coverage.last_mut().unwrap().argument = "The independent audit reports that a necessary external definition is not supplied; source completeness is unresolved.".into();
    assert!(validate(&plan, &proposal, &bytes(&review))
        .unwrap()
        .candidates
        .is_empty());
}

fn rekey(plan: &mut Plan) {
    plan.key = sha(&packed(&json!({"schema":INPUT_SCHEMA,"input":plan.input,
        "registry_sha256":plan.registry_sha256,"registry":plan.registry,
        "existing_targets":plan.existing_targets,"resources":plan.resources})));
}
fn legacy_plan(mut plan: Plan) -> Plan {
    plan.resources["schema"] = json!("mathesis.whole-paper-resources.v1");
    plan.resources["instructions"] = json!(POLICY);
    plan.resources["instructions_sha256"] = json!(sha(POLICY.as_bytes()));
    plan.resources["contract"] = json!(SCHEMA);
    plan.resources["contract_sha256"] = json!(sha(SCHEMA.as_bytes()));
    rekey(&mut plan);
    plan
}
fn v2_plan() -> Plan {
    let mut plan = fixture();
    plan.resources = resources(&execution()).unwrap();
    rekey(&mut plan);
    plan
}

#[test]
fn frozen_v1_plan_outputs_requests_and_handoff_replay_exactly() {
    let frozen: Value = serde_json::from_str(include_str!(
        "../../tests/fixtures/whole-paper/v1-replay.json"
    ))
    .unwrap();
    let plan: Plan = serde_json::from_value(frozen["plan"].clone()).unwrap();
    let proposal = s(&frozen["proposal_utf8"]).as_bytes();
    let audit = s(&frozen["audit_utf8"]).as_bytes();
    assert_ne!(resources(&execution()).unwrap(), plan.resources);
    validate_plan(&plan).unwrap();
    let handoff = serde_json::to_value(validate(&plan, proposal, audit).unwrap()).unwrap();
    assert_eq!(sha(&packed(&handoff)), frozen["handoff_sha256"]);
    for (index, stage) in [Stage::Proposal, Stage::Audit].into_iter().enumerate() {
        assert_eq!(
            sha(&packed(
                &operation(
                    &plan,
                    stage,
                    if stage == Stage::Audit {
                        Some(proposal)
                    } else {
                        None
                    },
                    "local-codex",
                    "local",
                    crate::provider::ORIGIN
                )
                .unwrap()
            )),
            frozen["operation_sha256"][index]
        );
    }
    let decoded: Handoff = serde_json::from_value(handoff.clone()).unwrap();
    assert!(decoded.claimed_uses.is_none());
    for extra in [Value::Null, json!({})] {
        let mut changed = handoff.clone();
        changed["claimed_uses"] = extra;
        assert!(serde_json::from_value::<Handoff>(changed).is_err());
    }
    let mut malformed: Value = serde_json::from_slice(proposal).unwrap();
    malformed["entries"][2]["clauses"][0]
        .as_object_mut()
        .unwrap()
        .remove("facets");
    assert!(validate_proposal(&plan, &bytes(&malformed)).is_err());
    malformed["entries"][2]["clauses"][0]["facets"] = json!([]);
    assert!(validate_proposal(&plan, &bytes(&malformed)).is_err());
}

fn fields_mut(entry: &mut Entry) -> Vec<(Facet, &mut SourcedText)> {
    let mut fields = Vec::new();
    if let Some(brief) = &mut entry.brief {
        fields.extend([
            (Facet::Definitions, &mut brief.definitions),
            (Facet::Domains, &mut brief.domains),
            (Facet::Quantifiers, &mut brief.quantifiers),
            (Facet::Assumptions, &mut brief.assumptions),
            (Facet::Conclusions, &mut brief.conclusions),
            (Facet::Boundaries, &mut brief.boundaries),
            (Facet::Nonvacuity, &mut brief.nonvacuity),
            (Facet::WhyUseful, &mut brief.why_useful),
        ]);
    }
    fields.extend([
        (Facet::Prerequisites, &mut entry.prerequisites),
        (Facet::Credit, &mut entry.assessment),
    ]);
    fields
}

#[test]
fn v2_all_ten_roles_and_all_dispositions_derive_exact_citation_closure() {
    let plan = v2_plan();
    for disposition in [
        Disposition::Candidate,
        Disposition::ReuseExisting,
        Disposition::KnownInSource,
        Disposition::Uncertain,
        Disposition::SourceIncomplete,
        Disposition::SupportingOnly,
    ] {
        let mut output = proposal(&plan);
        let entry = &mut output.entries[2];
        entry.disposition = disposition;
        entry.comparisons[0].relation = if disposition == Disposition::ReuseExisting {
            Relation::SameOrSubsumed
        } else {
            Relation::Distinct
        };
        if matches!(
            disposition,
            Disposition::Uncertain | Disposition::SourceIncomplete
        ) {
            entry.gaps.push("A fixture deliberately retains this concrete source interpretation gap for independent review.".into());
        }
        // Arbitrary labels, aliased/shared exact quotes, source-only proof
        // annotations, and an unreferenced inventory clause all survive.
        let mut first = entry.clauses[0].clone();
        first.id = "Q_72-arbitrary".into();
        first.facets = vec![Facet::Proof];
        let mut second = first.clone();
        second.id = "shared-quote-9".into();
        second.facets.clear();
        let mut unused = first.clone();
        unused.id = "inventory-only".into();
        entry.clauses.extend([first, second, unused]);
        for (_, field) in fields_mut(entry) {
            field.clauses = vec!["Q_72-arbitrary".into(), "shared-quote-9".into()];
        }
        // Retain explicit versus derived as claims, without making tags truth.
        entry.brief.as_mut().unwrap().definitions.support = Support::DerivedFromSource;
        let original = bytes(&output);
        let index = claimed_uses(&plan, &original).unwrap();
        let uses = &index.entries["least-extension"];
        let roles = vec![
            Facet::Definitions,
            Facet::Domains,
            Facet::Quantifiers,
            Facet::Assumptions,
            Facet::Conclusions,
            Facet::Boundaries,
            Facet::Nonvacuity,
            Facet::WhyUseful,
            Facet::Prerequisites,
            Facet::Credit,
        ];
        assert_eq!(uses["Q_72-arbitrary"], roles);
        assert_eq!(uses["shared-quote-9"], roles);
        assert!(uses["inventory-only"].is_empty());
        assert!(uses["statement"].is_empty());
        assert_eq!(index.proposal_sha256, sha(&original));
        assert_eq!(index.plan_key, plan.key);
        let h = validate(&plan, &original, &bytes(&audit(&plan, &original))).unwrap();
        assert_eq!(h.claimed_uses.unwrap(), index);
        assert_eq!(
            h.inventory.entries[2].clauses.last().unwrap().facets,
            vec![Facet::Proof]
        );
        assert_eq!(
            h.candidates.len(),
            usize::from(disposition == Disposition::Candidate)
        );
        // Each individual role rejects empty, unknown, duplicate, or blank use.
        for role in 0..10 {
            for bad in 0..4 {
                let mut invalid = output.clone();
                let (_, field) = fields_mut(&mut invalid.entries[2]).remove(role);
                match bad {
                    0 => field.clauses.clear(),
                    1 => field.clauses.push("absent-id".into()),
                    2 => field.clauses.push(field.clauses[0].clone()),
                    _ => field.text.clear(),
                }
                assert!(
                    validate_proposal(&plan, &bytes(&invalid)).is_err(),
                    "{disposition:?}, role {role}, invalid {bad}"
                );
            }
        }
    }
}

#[test]
fn v2_null_briefs_source_annotations_candidate_requirements_and_anchor_failures() {
    let plan = v2_plan();
    let output = proposal(&plan);
    let original = bytes(&output);
    let index = claimed_uses(&plan, &original).unwrap();
    assert!(index.entries["closure-definition"]["statement"].is_empty());
    for change in 0..7 {
        let mut invalid = serde_json::to_value(&output).unwrap();
        match change {
            0 => invalid["entries"][2]["brief"] = Value::Null,
            1 => {
                invalid["entries"][2]["brief"]
                    .as_object_mut()
                    .unwrap()
                    .remove("domains");
            }
            2 => {
                invalid["entries"][2]["brief"]["conclusions"]["support"] =
                    json!("derived_from_source")
            }
            3 => invalid["entries"][2]["clauses"][0]["source"]["occurrence"] = json!(999),
            4 => invalid["entries"][2]["clauses"][0]["source"]["member"] = json!("invented.txt"),
            5 => {
                invalid["entries"][2]["clauses"][0]["source"]["quote"] =
                    json!("invented exact quote")
            }
            _ => invalid["entries"][2]["clauses"][0]["source"]["quote"] = json!(""),
        }
        assert!(
            validate_proposal(&plan, &bytes(&invalid)).is_err(),
            "change {change}"
        );
    }
    // Matching selected conclusions preserve the exact original Intake/ID/BoundClause formula.
    let old_plan = fixture();
    let old = bytes(&proposal(&old_plan));
    let old_handoff = validate(&old_plan, &old, &bytes(&audit(&old_plan, &old))).unwrap();
    let new_handoff = validate(&plan, &original, &bytes(&audit(&plan, &original))).unwrap();
    assert_eq!(
        serde_json::to_value(old_handoff.candidates).unwrap(),
        serde_json::to_value(new_handoff.candidates).unwrap()
    );
}

#[test]
fn v2_raw_byte_bound_audit_view_and_semantic_gap_cannot_admit() {
    let plan = v2_plan();
    let mut output = proposal(&plan);
    output.entries[2].brief.as_mut().unwrap().conclusions.text = "Every subset is fixed, without applying C; this deliberately false explicit claim overstates the source.".into();
    let original = serde_json::to_vec_pretty(&output).unwrap();
    // Mechanical citation closure deliberately cannot decide source truth.
    let index = claimed_uses(&plan, &original).unwrap();
    let op = operation(
        &plan,
        Stage::Audit,
        Some(&original),
        "local-codex",
        "local",
        crate::provider::ORIGIN,
    )
    .unwrap();
    let prompt = s(&op["request"]["initial_message"]);
    let packet_text = prompt
        .split("Complete host packet:\n")
        .nth(1)
        .unwrap()
        .split("\n\nReturn only")
        .next()
        .unwrap();
    let packet: Value = serde_json::from_str(packet_text).unwrap();
    assert_eq!(packet["claimed_uses"], serde_json::to_value(index).unwrap());
    assert_eq!(
        packet["proposal_original_utf8"],
        std::str::from_utf8(&original).unwrap()
    );
    let mut review = audit(&plan, &original);
    review.entries[2].verdict = Verdict::Gap;
    review.entries[2].exact_statement = "The claimed explicit conclusion falsely says every subset is fixed; the source only says C(S) is fixed.".into();
    assert!(validate(&plan, &original, &bytes(&review)).is_err());
    review.disposition = AuditDisposition::Revise;
    let handoff = validate(&plan, &original, &bytes(&review)).unwrap();
    assert!(handoff.candidates.is_empty());
    assert!(!handoff.source_admitted && !handoff.proof_credit);
    let mut other_bytes = original.clone();
    other_bytes.push(b'\n');
    assert!(validate(&plan, &other_bytes, &bytes(&review)).is_err());
    assert_ne!(
        claimed_uses(&plan, &other_bytes).unwrap(),
        handoff.claimed_uses.unwrap()
    );
}

#[test]
fn versions_bind_saved_resources_and_fail_closed_without_changing_defaults() {
    let plan = v2_plan();
    for change in 0..4 {
        let mut changed = plan.clone();
        match change {
            0 => changed.resources["schema"] = json!("mathesis.whole-paper-resources.v3"),
            1 => changed.resources["schema"] = json!("mathesis.whole-paper-resources.v1"),
            2 => {
                let mut contract: Value =
                    serde_json::from_str(s(&changed.resources["contract"])).unwrap();
                contract["$id"] = json!("mathesis.whole-paper.v3");
                changed.resources["contract"] = json!(serde_json::to_string(&contract).unwrap());
                changed.resources["contract_sha256"] =
                    json!(sha(s(&changed.resources["contract"]).as_bytes()));
            }
            _ => changed.resources["contract_sha256"] = json!("0".repeat(64)),
        }
        rekey(&mut changed);
        assert!(validate_plan(&changed).is_err());
    }
    let mut wrong = proposal(&plan);
    wrong.schema = PROPOSAL_SCHEMA.into();
    assert!(validate_proposal(&plan, &bytes(&wrong)).is_err());
    let legacy = fixture();
    let mut wrong = proposal(&legacy);
    wrong.schema = Version::V2.proposal().into();
    assert!(validate_proposal(&legacy, &bytes(&wrong)).is_err());
}

#[test]
fn v2_repeated_utf8_anchors_keep_exact_occurrence_offsets_and_digests() {
    let original = fixture();
    let quote = "Précondition α: 空集合 is allowed; preserve this source-only proof annotation.";
    let text = format!("{PAPER}\n\n{quote}\n\n{quote}\n");
    let mut input = original.input.clone();
    input.members[0].sha256 = sha(text.as_bytes());
    let plan = plan_from_bytes(
        &input,
        &BTreeMap::from([("paper.txt".into(), text.as_bytes().to_vec())]),
        &packed(&original.registry),
        &BTreeMap::from([("intersections".into(), EXISTING.as_bytes().to_vec())]),
        &execution(),
    )
    .unwrap();
    let mut output = proposal(&original);
    output.schema = version(&plan).unwrap().proposal().into();
    output.plan_key = plan.key.clone();
    output.producer_operation = operation_key(&plan, Stage::Proposal);
    output.entries[2].clauses.push(Clause {
        id: "unicode-source-only".into(),
        source: Anchor {
            member: "paper.txt".into(),
            quote: quote.into(),
            occurrence: 1,
        },
        facets: vec![Facet::Proof, Facet::WhyUseful],
    });
    for block in plan.blocks.iter().skip(output.coverage.len()) {
        output.coverage.push(Coverage {block_id:block.id.clone(),kind:CoverageKind::Uncertain,
            entries:vec!["least-extension".into()],argument:"This complete block retains a repeated UTF-8 source annotation; its citation use is independently indexed.".into()});
    }
    let raw = bytes(&output);
    let handoff = validate(&plan, &raw, &bytes(&audit(&plan, &raw))).unwrap();
    let bound = &handoff.candidates[0].clauses["unicode-source-only"];
    let start = text.match_indices(quote).nth(1).unwrap().0;
    assert_eq!((bound.start, bound.end), (start, start + quote.len()));
    assert_eq!(bound.quote_sha256, sha(quote.as_bytes()));
    assert_eq!(bound.source, input.members[0]);
    assert_eq!(&text.as_bytes()[bound.start..bound.end], quote.as_bytes());
    assert!(
        handoff.claimed_uses.as_ref().unwrap().entries["least-extension"]["unicode-source-only"]
            .is_empty()
    );
    assert_eq!(
        handoff.inventory.entries[2].clauses.last().unwrap().facets,
        vec![Facet::Proof, Facet::WhyUseful]
    );
    output.entries[2]
        .clauses
        .last_mut()
        .unwrap()
        .source
        .occurrence = 2;
    assert!(validate_proposal(&plan, &bytes(&output)).is_err());
}

#[test]
fn versioned_publication_uses_legacy_layout_only_when_current_directory_absent() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    cmd(&["git", "init", "-q"], Some(repo)).unwrap();
    std::fs::create_dir_all(repo.join("versions/v2")).unwrap();
    std::fs::write(repo.join("versions/v2/paper.json"), b"legacy record").unwrap();
    std::fs::write(repo.join("versions/v2/source.archive"), b"legacy archive").unwrap();
    let commit = || {
        cmd(&["git", "add", "."], Some(repo)).unwrap();
        cmd(
            &[
                "git",
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.test",
                "commit",
                "-qm",
                "fixture",
            ],
            Some(repo),
        )
        .unwrap();
        cmd(&["git", "rev-parse", "HEAD"], Some(repo)).unwrap()
    };
    let legacy = commit();
    assert_eq!(
        published_edition(repo, &legacy, 2).unwrap(),
        (b"legacy record".to_vec(), b"legacy archive".to_vec())
    );
    std::fs::create_dir_all(repo.join("versions/v2/publication")).unwrap();
    std::fs::write(
        repo.join("versions/v2/publication/paper.json"),
        b"current record",
    )
    .unwrap();
    let incomplete = commit();
    assert!(published_edition(repo, &incomplete, 2).is_err());
    std::fs::write(
        repo.join("versions/v2/publication/source.archive"),
        b"current archive",
    )
    .unwrap();
    let current = commit();
    assert_eq!(
        published_edition(repo, &current, 2).unwrap(),
        (b"current record".to_vec(), b"current archive".to_vec())
    );
}
