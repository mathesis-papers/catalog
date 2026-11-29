#!/usr/bin/env python3
"""Source-bound preparation of the canonical queue; never proof admission or credit.

Inventory is a deterministic projection. A proposed target and a separately
produced correspondence audit are untrusted until protected maintenance review.
"""
from __future__ import annotations
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import shutil
import urllib.request

QUEUE = 'the-omega-institute/trureturing-requests'
CONTRACT = 'mathesis.request-curation.v1'
PAGE_CAP = 512 * 1024
REGISTRY_CAP = 32 * 1024 * 1024


def require(ok, message):
    if not ok:
        raise ValueError(message)


def packed(value):
    return (json.dumps(value, ensure_ascii=False, sort_keys=True, indent=2) + '\n').encode()


def digest(data):
    return hashlib.sha256(data).hexdigest()


def binding(issue):
    return digest((issue['title'] + '\n' + (issue.get('body') or '')).encode())


def get(path):
    require(path.startswith('/repos/' + QUEUE + '/'), 'noncanonical queue read')
    headers = {'User-Agent': 'Mathesis-request-curation', 'Accept': 'application/vnd.github+json'}
    if os.environ.get('GH_TOKEN'):
        headers['Authorization'] = 'Bearer ' + os.environ['GH_TOKEN']
    with urllib.request.urlopen(urllib.request.Request('https://api.github.com' + path, headers=headers), timeout=45) as response:
        data = response.read(8 * 1024 * 1024 + 1)
    require(len(data) <= 8 * 1024 * 1024, 'queue page exceeds bound')
    return json.loads(data)


def fetch(fetch_page=get):
    rows = []
    for page in range(1, 101):
        batch = fetch_page(f'/repos/{QUEUE}/issues?state=all&sort=created&direction=asc&per_page=100&page={page}')
        require(isinstance(batch, list), 'invalid queue page')
        rows.extend(r for r in batch if 'pull_request' not in r)
        if len(batch) < 100:
            require(len({r['number'] for r in rows}) == len(rows), 'queue moved during pagination; retry the whole snapshot')
            return sorted(rows, key=lambda r: r['number'])
    raise ValueError('queue exceeds 100-page bound; no partial snapshot')


def sections(body):
    out = []
    headings = list(re.finditer(r'^#{1,2}\s+(.+)\s*$', body, re.M))
    if not headings:
        headings = list(re.finditer(r'^#{3,6}\s+(.+)\s*$', body, re.M))
    for i, match in enumerate(headings):
        out.append((match[1].lower(), body[match.end():headings[i+1].start() if i+1 < len(headings) else len(body)].strip()))
    return out


def clean(text):
    return re.sub(r'<!--.*?-->', '', text, flags=re.S).strip()


def extract(body, pattern):
    return '\n\n'.join(clean(v) for k, v in sections(body) if re.search(pattern, k) and clean(v))


def bullets(body, label):
    return '\n'.join(m[1].strip() for m in re.finditer(r'^- ' + label + r':\s*(.+)$', body, re.M))


def source_bindings(contribute):
    file = contribute/'source-bindings.json'
    return json.loads(preparation_bytes(contribute, file, 8*1024*1024)) if file.exists() else None


def source_references(body):
    """Best-effort navigation hints, with no source-evidence authority.

    Retain destinations as written, not decoded or host-normalized. Consume
    outer URI tokens before looking for another hint. This is not a complete
    Markdown/URI parser: exact locators remain in the canonical issue body and
    source/credit text. No preparation gap or verification state depends on hints.
    """
    label = r'\[(?:\\.|[^\]\\])*\]'
    starts = re.compile(r'(?P<definition>^[ ]{0,3}'+label+r':[ \t]*)|(?P<link>'+label+r'\([ \t]*)|[A-Za-z][A-Za-z0-9+.-]*:', re.M)
    title = r'''(?:"[^"\n]*"|'[^'\n]*'|\([^()\n]*\))'''
    link_end = re.compile(r'\s*(?:'+title+r')?\s*\)')
    definition_end = re.compile(r'[ \t]*(?:'+title+r')?[ \t]*(?:\n|$)')
    token = re.compile(r'\S*')
    refs, position = [], 0
    while match := starts.search(body, position):
        markdown = bool(match['link'] or match['definition'])
        start = match.end() if markdown else match.start()
        end = start
        if markdown:
            # The opening Markdown delimiter supplies the destination boundary.
            suffix = definition_end if match['definition'] else link_end
            angle = body[start:start+1] == '<'
            if angle:
                start += 1
                end = re.compile(r'[^>\s]*').match(body, start).end()
                tail = suffix.match(body, end+1) if body[end:end+1] == '>' else None
            else:
                depth = 0
                while end < len(body) and not body[end].isspace():
                    ch = body[end]
                    if ch == ')' and depth == 0:
                        break
                    if ch == '(':
                        depth += 1
                    elif ch == ')':
                        depth -= 1
                    end += 1
                tail = suffix.match(body, end)
            if tail:
                url = body[start:end]
                if url.lower().startswith(('https://', 'http://')):
                    refs.append(url)
                position = tail.end()
            else:
                # Skip a broken destination without salvaging nested hints;
                # its exact source text remains in the canonical issue.
                position = token.match(body, match.end()).end()
            continue
        end = token.match(body, start).end()
        url = body[start:end].rstrip('.,;')
        # Strip paired outer prose/autolink/code wrappers only when the source
        # text actually opened them before the candidate. Preserve URI brackets.
        before = start-1
        closers = {'(':')', '<':'>', '`':'`', '"':'"', "'":"'"}
        while before >= 0 and body[before] in closers:
            opener = body[before]
            if not url.endswith(closers[opener]):
                break
            if opener == '(' and url.count(')') <= url.count('('):
                break
            url = url[:-1]
            before -= 1
        if url.lower().startswith(('https://', 'http://')):
            refs.append(url)
        position = end
    return sorted(set(refs))


def inventory(issues, registry, solutions=(), source_bindings=None):
    require(len(issues) == len({r['number'] for r in issues}), 'duplicate canonical ID')
    fixed = {v['request']: (key, v) for key, v in registry['targets'].items() if v['state'] == 'ready'}
    bindings = rust_check('source-bindings', registry=registry, evidence=source_bindings)['bindings'] if fixed else {}
    records = []
    for issue in sorted(issues, key=lambda r: r['number']):
        body = issue.get('body') or ''
        number = issue['number']
        stale_target, binding_gap = None, None
        if number in fixed:
            association = bindings[fixed[number][0]]
            if association['source_digest'] != binding(issue):
                stale_target = fixed.pop(number)[0]
                binding_gap = association['gap']
        kind = ('attribution_review' if 'outreach-prior-work' in body else 'verification_maintenance' if issue['title'].startswith('[Verifier]') else 'proof_improvement' if issue['title'].startswith(('[Quasi-RH]', '[Proof compression]')) else 'formalization')
        statement = extract(body, r'^(exact .*?(statement|task|scope|target|result)|statement|source statement|posed statement|requested result|mathematical scope|formalization scope)$')
        if not statement:
            statement = bullets(body, 'Exact statement to formalize')
        # Do not elevate a pointer to "the statement below" into an exact result.
        if statement and re.fullmatch(r'(the )?statement below.*', statement, re.I | re.S):
            statement = ''
        motivation = extract(body, r'^why formalize it$') or bullets(body, 'Use')
        evidence = extract(body, r'(lean|prerequisit|existing .*?(evidence|proof|formal|comparison)|dependenc|library comparison)') or bullets(body, 'Lean search')
        credit = extract(body, r'(source.*(location|attribution|mathesis)|public source|prior.work|attribution)')
        if not credit:
            credit = '\n'.join(filter(None, (bullets(body, label) for label in ('Paper', 'Attribution', 'Original problem and prior work', 'Prior work', 'Authors'))))
        if not credit:
            match = re.search(r'^Request Lean formalization[^\n]+', body, re.M)
            credit = match[0] if match else ''
        refs = source_references(body)
        gaps = []
        if kind in ('proof_improvement', 'verification_maintenance'):
            statement = clean(body)
            gaps.append({'code':'dependency_profile', 'detail':'This request depends on an existing specialized proof or verifier environment. The public contribution harness currently supports Mathlib only; source-specific dependency preparation and owner-scoped review are required before any fixed target can be offered.'})
        elif kind != 'formalization':
            gaps.append({'code':'credit_review', 'detail':'This is a prior-work/attribution request. Audit the cited earlier result and credit; it is not a new proof target.'})
        else:
            for ok, code, detail in [
                (statement, 'statement', 'Extract the complete source statement, including referenced definitions and every conclusion; the registration does not supply a self-contained statement.'),
                (motivation, 'value', 'Explain the specific mathematical use and what an exact formal proof adds; no checked target-specific motivation is recorded.'),
                (False, 'source_audit', 'Verify the supplied source locators against exact-version source bytes; obtain an accessible version and exact statement locator if needed. Resolve all symbols, dependencies, quantifiers, hypotheses and boundary cases against that source. Issue text and links are unreviewed source evidence.'),
                (False, 'coverage', 'Compare all clauses with exact pinned declarations and their joint hypotheses. A linked Lean file does not establish complete coverage.'),
                (False, 'target', 'Prepare a closed complete Lean proposition in the public Mathlib profile; preserve all clauses and exhibit consistent hypotheses.'),
                (False, 'independent_review', 'Obtain a separate source-correspondence and nonvacuity audit with clause-level evidence, then pinned elaboration and maintainer admission.')]:
                if not ok:
                    gaps.append({'code':code, 'detail':detail})
        if kind == 'formalization':
            if not credit:
                gaps.append({'code':'credit', 'detail':'Extract and verify the original source authors and earlier attribution from the cited work. The issue registrant is not automatically the mathematical author.'})
            locations = extract(body, r'^source and exact location$')
            note = re.search(r'^- Note location:\s*(.+)$', locations, re.M)
            # A note locator adds source-specific reading instructions, never a
            # lexical assertion that the note is present, absent or retrievable.
            if note:
                source_gap = next(g for g in gaps if g['code'] == 'source_audit')
                source_gap['detail'] += " For "+note[1]+", verify the exact written-proof note and version separately from the posing literature; preserve each source's authorship and do not attribute the derived result to the posing article."
            if not evidence and not number in fixed:
                gaps.append({'code':'dependency_search', 'detail':'No reusable declaration comparison is recorded for “'+issue['title'].removeprefix('[Formalization] ').split(' | ')[0]+'”. Locate its definitions and prerequisite lemmas at exact revisions before selecting a library profile.'})
        if stale_target:
            kind = 'fixed_target_revision'
            gaps.insert(0, {'code':'source_binding' if binding_gap else 'target_revision', 'detail':binding_gap or 'The admitted target '+stale_target+' is bound to earlier canonical input. Preserve its original statement and proof. Review the changed request and its scope through protected maintenance before preparing any revision; the earlier target does not establish coverage of this input.'})
        state, target = ('historical' if issue['state'] == 'closed' else 'preparing'), None
        if number in fixed:
            target, value = fixed[number]
            statement = value['review']['source_statement']
            credit = value['review']['scope']
            evidence = value['review']['correspondence']
            state = 'historical' if issue['state'] == 'closed' else 'proof_submitted' if target in solutions else 'fixed_target'
            # These reviews remain authoritative as admitted, never retroactively
            # described as this new contract's semantic-audit receipt.
            gaps = []
            if number == 97:
                motivation = 'An explicit proper factor rules out this proposed Pell-prime candidate. A formal proof must connect the efficient modular certificate to the original recurrence and prove the strict factor bound; a zero residue alone does not prove compositeness.'
            elif number == 735:
                motivation = 'This finite Euler-form witness tests the universal inclusion claim with arbitrary intercepts. Checking membership and both inequalities exposes the precise failed implication while preserving the separate asymptotic-density question.'
            elif number == 737:
                motivation = 'These two exclusions check the complete complementary-divisor condition without adding endpoint membership. They distinguish the source question from a stronger endpoint-containing variant and require ruling out every admissible subset at each integer.'
        records.append({'request':number, 'request_kind':kind, 'source_digest':binding(issue),
                        'title':issue['title'],
                        'statement':statement, 'motivation':motivation, 'known_evidence':evidence, 'contribution':fixed[number][1]['review']['scope'] if number in fixed else '',
                        'credit':credit, 'references':refs, 'state':state, 'target':target,
                        'gaps':gaps, 'basis':'canonical_issue_text' if target is None else 'existing_admitted_target',
                        'translations':{}})
    return records


def apply_reading(record, proposal):
    require(proposal['source_digest'] == record['source_digest'], 'stale bilingual reading')
    reading = proposal['reading']
    rust_check('reading', proposal=proposal)
    record.update(statement=reading['en']['statement'], motivation=reading['en']['motivation'], credit=reading['en']['credit'], contribution=reading['en']['contribution'])
    record['translations'] = {'zh':{k:reading['zh'][k] for k in ('statement','motivation','credit','contribution')}}
    return record


def preparation_bytes(root, file, cap):
    # Static checked-out source is data: bound IO before invoking Rust and do
    # not follow a preparation path into another workspace or private file.
    relative=file.relative_to(root)
    require(all(not (root/Path(*relative.parts[:i])).is_symlink() for i in range(1,len(relative.parts)+1)), 'unsafe preparation file')
    require(file.is_file() and file.resolve().is_relative_to(root.resolve()), 'unsafe preparation file')
    with file.open('rb') as stream:data=stream.read(cap+1)
    require(len(data) <= cap, 'preparation file exceeds bound')
    return data


def admitted_readings(records, contribute, registry):
    by_request={r['request']:r for r in records}
    for target_id, target in registry['targets'].items():
        folder=contribute/'preparation'/target_id
        if not (folder/'proposal.json').exists() or not (folder/'audit.json').exists():continue
        proposal=json.loads(preparation_bytes(contribute,folder/'proposal.json',512*1024))
        audit=json.loads(preparation_bytes(contribute,folder/'audit.json',512*1024))
        record=by_request.get(target['request'])
        if record and record['target'] == target_id and record['basis'] == 'existing_admitted_target' and proposal['source_digest'] == record['source_digest'] and proposal['target']['target_digest'] == target['target_digest'] and audit['disposition'] == 'supported':
            apply_reading(record,proposal)
    # A separately reviewed preparation can inform the reading while remaining
    # outside the ready registry. It confers no proof, coverage or target authority.
    for folder in sorted((contribute/'preparation').glob('request-*')):
        if folder.name in registry['targets'] or not (folder/'proposal.json').is_file() or not (folder/'audit.json').is_file(): continue
        proposal=json.loads(preparation_bytes(contribute,folder/'proposal.json',512*1024))
        audit=json.loads(preparation_bytes(contribute,folder/'audit.json',512*1024))
        record=by_request.get(proposal.get('request'))
        if not record or record['state'] != 'preparing' or proposal.get('source_digest') != record['source_digest']: continue
        require(folder.name == proposal['target_id'], 'preparation folder identity differs')
        sources={}
        for name in proposal['sources']:
            require(re.fullmatch(r'[A-Za-z0-9_-]+\.(tex|txt|md)', name), 'unsafe source attachment name')
            sources[name]=preparation_bytes(contribute,folder/'sources'/name,2*1024*1024)
        validate_proposal(record,proposal,audit,sources)
        if audit['disposition'] != 'supported': continue
        apply_reading(record,proposal)
        record['basis']='separately_audited_proposal_pending_admission'
        record['references']=sorted(set(record['references']+[proposal['target']['source_url']]))
        record['known_evidence'] += '\n\nA separate source-correspondence and nonvacuity audit has been supplied for the proposed statement. It still requires protected maintainer acceptance and actual pinned Lean elaboration. It is not a proof receipt or a complete-library coverage certificate.'
        details={
            'source_audit':'A separate source-correspondence audit has been supplied against the immutable source. Protected maintainers must assess its complete argument before accepting the target.',
            'target':'The complete proposed Lean proposition is supplied; real elaboration in the pinned public environment is still required before it becomes a fixed target.',
            'independent_review':'A separate source and nonvacuity review has been delivered. Actual pinned elaboration and protected maintainer acceptance remain required; no proof or credit is issued.'}
        for gap in record['gaps']:
            if gap['code'] in details:gap['detail']=details[gap['code']]
    return records


def write_inventory(records, destination):
    destination.mkdir(parents=True, exist_ok=True)
    pages, group = [], []
    for record in records:
        require(len(packed([record])) < PAGE_CAP, 'single request exceeds page bound')
        if len(packed(group + [record])) > PAGE_CAP:
            pages.append(group)
            group = []
        group.append(record)
    if group:
        pages.append(group)
    require(len(pages) <= 64 and len(records) <= 10000, 'curation inventory exceeds bound')
    manifest = {'schema':CONTRACT, 'queue':QUEUE, 'records':len(records),
                'source_digest':digest(packed([{'request':r['request'], 'source_digest':r['source_digest']} for r in records])),
                'pages':[]}
    for i, rows in enumerate(pages):
        data = packed(rows)
        name = f'page-{i+1:03}.json'
        manifest['pages'].append({'path':'curation/'+name, 'bytes':len(data), 'sha256':digest(data), 'records':len(rows)})
        (destination / name).write_bytes(data)
    # The index is replaced last; consumers reject any mismatched page.
    tmp = destination / 'index.json.tmp'
    tmp.write_bytes(packed(manifest))
    tmp.replace(destination / 'index.json')
    return manifest


def rust_check(action, **fields):
    """Thin transport to the SAME Rust evidence validator used at admission."""
    binary = os.environ.get('MATHESIS_PROOF_HARNESS_BINARY') or shutil.which('mathesis-proof-harness')
    require(binary, 'build the pinned mathesis-proof-harness and set MATHESIS_PROOF_HARNESS_BINARY')
    result = subprocess.run([binary, 'preparation-check'], input=json.dumps({'schema':'mathesis.preparation-check.v1', 'action':action, **fields}, ensure_ascii=False), text=True, capture_output=True, timeout=30, check=False)
    require(result.returncode == 0, 'Rust preparation check refused: ' + result.stderr.strip()[:2000])
    return json.loads(result.stdout)


def validate_proposal(record, proposal, audit, sources):
    return rust_check('validate', record=record, proposal=proposal, audit=audit,
                      sources={key:data.decode('utf-8') for key,data in sources.items()})


def stage(proposal, destination):
    """Candidate data for the EXISTING pinned elaborator, with no proof receipt."""
    target = proposal['target']
    require(target['request'] == proposal['request'] and target['state'] == 'preparing', 'proposal is not preparing')
    require(digest(target['lean'].encode()) == target['target_digest'], 'target digest differs')
    require(re.fullmatch(r'request-[1-9][0-9]*', proposal['target_id']), 'unsafe target ID')
    require(proposal['environment']['lean_toolchain'] == 'leanprover/lean4:v4.35.0' and
            proposal['environment']['mathlib_revision'] == '56a005855ea17e0b0958f73ec801ae140b0a1679', 'unsupported public profile')
    destination.mkdir(parents=True, exist_ok=True)
    (destination / (proposal['target_id'] + '.lean')).write_text(target['lean'])
    (destination / 'environment.json').write_bytes(packed(proposal['environment']))
    (destination / 'environment-files.json').write_bytes(packed(proposal['environment_files']))


def request_markdown(value):
    return rust_check('request', value=value)['body']


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=['inventory', 'stage', 'check', 'request'])
    parser.add_argument('--issues', type=Path)
    parser.add_argument('--contribute', type=Path)
    parser.add_argument('--output', type=Path)
    parser.add_argument('--proposal', type=Path)
    parser.add_argument('--audit', type=Path)
    parser.add_argument('--sources', type=Path)
    args = parser.parse_args()
    if args.action == 'request':
        value = json.loads(args.proposal.read_bytes())
        body = request_markdown(value)
        import urllib.parse
        print(json.dumps({'title':'[Formalization] '+value['title'], 'body':body, 'prefilled_url':'https://github.com/'+QUEUE+'/issues/new?'+urllib.parse.urlencode({'title':'[Formalization] '+value['title'], 'body':body})}, ensure_ascii=False))
    elif args.action == 'inventory':
        issues = json.loads(args.issues.read_bytes()) if args.issues else fetch()
        registry = json.loads((args.contribute/'targets.json').read_bytes())
        solutions = [p.parent.name for p in (args.contribute/'proofs').glob('*/Solution.lean')]
        rows = admitted_readings(inventory(issues, registry, solutions, source_bindings(args.contribute)), args.contribute, registry)
        result = write_inventory(rows, args.output)
        print(json.dumps({'records':len(rows), 'open':sum(r['state'] != 'historical' for r in rows), 'pages':len(result['pages']),
                          'states':{s:sum(r['state']==s for r in rows) for s in sorted({r['state'] for r in rows})}}))
    elif args.action == 'stage':
        stage(json.loads(args.proposal.read_bytes()), args.output)
    else:
        proposal, audit = json.loads(args.proposal.read_bytes()), json.loads(args.audit.read_bytes())
        rows = inventory(json.loads(args.issues.read_bytes()) if args.issues else fetch(), {'targets':{}})
        row = next(r for r in rows if r['request'] == proposal['request'])
        sources = {key:(args.sources/key).read_bytes() for key in proposal['sources'] if re.fullmatch(r'[a-zA-Z0-9_-]+\.(tex|txt|md)', key)}
        print(json.dumps(validate_proposal(row, proposal, audit, sources)))



def maintenance_files(record, proposal, audit, sources, registry):
    """Complete protected-maintenance candidate; CI elaboration is still required."""
    result = validate_proposal(record, proposal, audit, sources)
    require(audit['disposition'] == 'supported', 'audit requests revision')
    target_id = proposal['target_id']
    require(re.fullmatch(r'request-[1-9][0-9]*', target_id), 'unsafe target ID')
    require(target_id not in registry['targets'] and all(t['request'] != proposal['request'] for t in registry['targets'].values()),
            'existing targets are immutable; this is not a replacement route')
    require(proposal['environment'] == registry['environment'], 'public environment changed')
    value = json.loads(json.dumps(registry))
    value['targets'][target_id] = dict(proposal['target'], state='ready')
    require(len(packed(value)) <= REGISTRY_CAP, 'target registry exceeds bounded reader capacity')
    prefix = 'preparation/' + target_id + '/'
    files = {'targets.json':packed(value), 'targets/'+target_id+'/Target.lean':proposal['target']['lean'].encode(),
             prefix+'proposal.json':packed(proposal), prefix+'audit.json':packed(audit)}
    files.update({prefix+'sources/'+key:data for key,data in sources.items()})
    return files, result


if __name__ == '__main__':
    main()
