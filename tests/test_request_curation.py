import copy
import json
import os
from pathlib import Path
import sys
import subprocess
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]/'scripts'))
import request_curation as c
import curate_targets as producer


def issue(number=1, body=None):
    return {'number':number, 'title':'[Formalization] Coprime coefficients', 'state':'open',
            'updated_at':'2026-11-29T00:00:00Z', 'body':body or '## Exact mathematical statement\n\nFor all positive coprime exponents, prove every stated coefficient divisibility.\n\n## Why formalize it\n\nThis supplies the integer coefficient construction.\n\n## Source and exact location\n\nhttps://example.invalid/source, Lemma 1.\n\n<!-- old-registration -->'}


def candidate(record):
    source = b'For positive N and m coprime to N!, all low nonconstant coefficients of B^m are divisible by m.'
    lean = 'import Mathlib\ndef wishpool_target_prop : Prop := forall n : Nat, n + 0 = n\n'
    # Explicit transport-only fixture, not an actual semantic approval.
    proposal = {'schema':'mathesis.target-proposal.v1', 'request':record['request'], 'source_digest':record['source_digest'],
                'producer_operation':'author-fixture', 'target_id':'request-1',
                'target':{'request':1, 'request_source_digest':record['source_digest'], 'title':'Transport fixture', 'source_url':'https://example.invalid/source',
                          'state':'preparing', 'lean':lean, 'target_digest':c.digest(lean.encode()), 'review':{}},
                'sources':{'source.txt':{'url':'https://example.invalid/source', 'sha256':c.digest(source), 'locator':'all'}},
                'clauses':[{'id':'all', 'source':'source.txt', 'excerpt':source.decode(), 'lean_fragment':'forall n : Nat'}],
                'environment':{'lean_toolchain':'leanprover/lean4:v4.35.0', 'mathlib_revision':'56a005855ea17e0b0958f73ec801ae140b0a1679'}, 'environment_files':{}}
    proposal['reading']={lang:{field:'Transport fixture only; no semantic approval or mathematical credit.' for field in ('statement','motivation','credit','contribution')} for lang in ('en','zh')}
    reasoning = 'Transport fixture only; this text is not evidence of mathematical correspondence.'
    row = {key:reasoning for key in ('quantifiers','definitions','hypotheses','conclusion','boundary_cases','nonvacuity','dependencies','scope_and_credit')}
    row.update(clause='all', verdict='matches')
    audit = {'schema':'mathesis.target-audit.v1', 'request':record['request'], 'source_digest':record['source_digest'],
             'reviewer_operation':'independent-fixture', 'proposal_digest':c.digest(c.packed(proposal)), 'disposition':'supported', 'clauses':[row],
             'omitted_source_clauses':[], 'source_completeness_argument':reasoning*2}
    return proposal, audit, {'source.txt':source}


class InventoryTests(unittest.TestCase):
    def note_issue(self, locator, number=1):
        return issue(number, body=(
            '## Exact mathematical statement\n\nThe derived result.\n\n'
            '## Why formalize it\n\nCertify the derived extension.\n\n'
            '## Source and exact location\n\n'
            '- Public source: https://example.invalid/posing-article.pdf\n'
            '- Note location: Theorem 1, sharp start\n'
            '- Written proof: '+locator+'\n'))

    def assert_unreviewed_source(self, original, record):
        self.assertEqual(record['source_digest'], c.binding(original))
        self.assertEqual(record['state'], 'preparing')
        self.assertIsNone(record['target'])
        self.assertEqual(record['basis'], 'canonical_issue_text')
        codes = {gap['code'] for gap in record['gaps']}
        self.assertTrue({'source_audit', 'coverage', 'target', 'independent_review'} <= codes)
        self.assertFalse({'source', 'result_source'} & codes)
        detail = next(gap['detail'] for gap in record['gaps'] if gap['code'] == 'source_audit')
        self.assertIn('exact-version source bytes', detail)
        self.assertIn('Theorem 1, sharp start', detail)
        self.assertIn('separately from the posing literature', detail)
        self.assertIn('do not attribute the derived result to the posing article', detail)
        # References and credit are presentation data in the existing producer
        # packet; neither a link nor its absence is a source-review receipt.
        packet = producer.input_packet(record)
        self.assertEqual(packet['gaps'], record['gaps'])
        self.assertEqual(packet['credit'], record['credit'])
        self.assertIn(c.extract(original['body'], r'^source and exact location$'), packet['credit'])

    def test_source_verification_is_independent_of_all_navigation_hint_values(self):
        original = self.note_issue('A supplied locator, not yet independently opened.')
        before = copy.deepcopy(original)
        baseline = c.inventory([original], {'targets':{}})[0]
        # This checks the data-flow boundary for the whole hint class: even an
        # extractor omission, false positive or arbitrary candidate cannot alter
        # any non-reference output, including source guidance and readiness.
        for hints in ([], ['unparseable locator'], ['https://zenodo.org/records/24406600'],
                      ['https://example.invalid/?source=(https://zenodo.org/records/24406600)']):
            with self.subTest(hints=hints), patch.object(c, 'source_references', return_value=hints):
                actual = c.inventory([original], {'targets':{}})[0]
                self.assert_unreviewed_source(original, actual)
                self.assertEqual(actual, dict(baseline, references=hints))
        self.assertEqual(original, before)

    def test_inventory_cli_preserves_locators_and_source_review_for_every_record(self):
        # Falsifiable examples exercise real extraction, CLI, page serialization,
        # digests and the producer consumer, rather than defining a host policy.
        locators = (
            '', 'doi:10.1234/a-genuine-note', 'arXiv:2611.12345v2, Theorem 1',
            'https://library.example.edu/derived_(sharp_start).pdf#theorem-1',
            'https://zenodo.org/records/24406600',
            'http://example.invalid/?source=(https://zenodo.org/records/24406600)',
            'https://example.invalid/?source=(https://zenodo.org/records/24406600)',
            'custom+source:opaque(https://zenodo.org/records/24406600)',
            '[https://zenodo.org/records/24406600](https://example.invalid/unrelated)',
            '[note](https://example.invalid/unrelated "https://zenodo.org/records/24406600")',
            'https://[malformed/source',
        )
        issues = [self.note_issue(locator, n) for n, locator in enumerate(locators, 1)]
        issues[-1]['state'] = 'closed'
        original = copy.deepcopy(issues)
        with tempfile.TemporaryDirectory() as name:
            root = Path(name); contribute = root/'contribute'; contribute.mkdir()
            (contribute/'targets.json').write_bytes(c.packed({'targets':{}}))
            source = root/'issues.json'; source.write_bytes(c.packed(issues))
            raw = source.read_bytes()
            result = subprocess.run([sys.executable, str(Path(c.__file__)), 'inventory',
                                     '--issues', str(source), '--contribute', str(contribute),
                                     '--output', str(root/'curation')], text=True, capture_output=True, check=True)
            self.assertEqual(json.loads(result.stdout)['records'], len(issues))
            manifest = json.loads((root/'curation'/'index.json').read_bytes())
            records = []
            for page in manifest['pages']:
                data = (root/page['path']).read_bytes()
                self.assertEqual(len(data), page['bytes'])
                self.assertEqual(c.digest(data), page['sha256'])
                rows = json.loads(data); self.assertEqual(len(rows), page['records']); records.extend(rows)
            self.assertEqual([r['request'] for r in records], [i['number'] for i in issues])
            self.assertEqual(manifest['source_digest'], c.digest(c.packed([
                {'request':i['number'], 'source_digest':c.binding(i)} for i in issues])))
            for original_issue, locator, record in zip(issues, locators, records):
                with self.subTest(locator=locator):
                    if original_issue['state'] == 'closed':
                        self.assertEqual(record['state'], 'historical')
                        record = dict(record, state='preparing')
                    self.assert_unreviewed_source(original_issue, record)
                    self.assertIn(('- Written proof: '+locator).rstrip(), record['credit'])
                    self.assertEqual(record['gaps'], records[0]['gaps'])
            self.assertEqual(source.read_bytes(), raw)
        self.assertEqual(issues, original)

    def test_navigation_hints_preserve_destination_identity_without_source_judgment(self):
        destination = 'http://example.invalid/?source=(https://zenodo.org/records/24406600)'
        for presentation in (destination, '['+destination+']('+destination+')',
                             '[proof](<'+destination+'> "Exact locator")',
                             '\n[source]: '+destination+' "Exact locator"'):
            with self.subTest(presentation=presentation):
                original = self.note_issue(presentation)
                record = c.inventory([original], {'targets':{}})[0]
                self.assert_unreviewed_source(original, record)
                self.assertIn(destination, record['references'])
                self.assertNotIn('https://zenodo.org/records/24406600', record['references'])
        # Opaque outer URI syntax is consumed too; HTTP(S) links are only hints.
        original = self.note_issue('custom+source:opaque('+destination+')')
        record = c.inventory([original], {'targets':{}})[0]
        self.assert_unreviewed_source(original, record)
        self.assertEqual(record['references'], ['https://example.invalid/posing-article.pdf'])

    def test_no_locator_still_requires_verification_without_claiming_one_is_missing(self):
        original = issue(body='## Exact statement\nA result.\n\n## Why formalize it\nIts use.')
        record = c.inventory([original], {'targets':{}})[0]
        self.assertEqual(record['references'], [])
        codes = {g['code'] for g in record['gaps']}
        self.assertIn('source_audit', codes)
        self.assertFalse({'source', 'result_source'} & codes)
        detail = next(g['detail'] for g in record['gaps'] if g['code'] == 'source_audit')
        self.assertIn('obtain an accessible version and exact statement locator if needed', detail)

    def test_full_pagination_including_nonproof_and_historical_ids(self):
        rows = [issue(n) for n in range(1, 743)]
        rows[-1]['state'] = 'closed'
        rows[-2]['title'] = '[Verifier] Preserve exact axiom closure'
        seen=[]
        def page(path):
            n=int(path.split('page=')[-1]);seen.append(n)
            return rows[(n-1)*100:n*100]
        actual=c.fetch(page)
        self.assertEqual(seen,list(range(1,9)))
        records=c.inventory(actual, {'targets':{}})
        self.assertEqual(len(records),742)
        self.assertEqual(records[-1]['state'],'historical')
        self.assertEqual(records[-2]['request_kind'],'verification_maintenance')
        with tempfile.TemporaryDirectory() as root:
            manifest=c.write_inventory(records,Path(root))
            self.assertEqual(sum(p['records'] for p in manifest['pages']),742)
            for page in manifest['pages']:
                data=(Path(root)/Path(page['path']).name).read_bytes()
                self.assertEqual(c.digest(data),page['sha256'])
                self.assertLessEqual(len(data),c.PAGE_CAP)

    def test_duplicate_or_partial_queue_is_rejected(self):
        with self.assertRaisesRegex(ValueError,'moved'):
            c.fetch(lambda path:[issue(),issue()])
        with self.assertRaisesRegex(ValueError,'duplicate'):
            c.inventory([issue(),issue()],{'targets':{}})

    def test_lean_link_is_not_coverage_and_issue_edits_invalidate_reading(self):
        first=issue(body='## Exact statement\nA real statement\n\nhttps://github.com/owner/repo/blob/'+('a'*40)+'/Lemma.lean')
        row=c.inventory([first],{'targets':{}})[0]
        self.assertIn('coverage',[g['code'] for g in row['gaps']])
        self.assertIn('value',[g['code'] for g in row['gaps']])
        changed=copy.deepcopy(first);changed['body']+=' An extra conclusion.'
        self.assertNotEqual(c.binding(first),c.binding(changed))
        changed['updated_at']='2026-11-30T00:00:00Z'
        self.assertEqual(c.inventory([first],{'targets':{}})[0]['source_digest'],c.binding(first))

    def test_new_issue_contract_keeps_complete_nested_statement(self):
        value={'schema':'mathesis.formalization-request.v1','title':'Coprime coefficients',
               'source':{'url':'https://example.invalid/source','revision':'v2','sha256':'a'*64,'locator':'Lemma 1','authors':'Original authors','prior_credit':'Earlier sequence author'},
               'statement':{k:'Exact '+k for k in ('definitions','domains','quantifiers','hypotheses','conclusions','boundary_cases')},
               'value':{'why':'Used in integral construction.','proof_contribution':'General exponents, not only primes.'},'evidence':[],'dependencies':[],'existing_requests':[]}
        body=c.request_markdown(value)
        row=c.inventory([issue(body=body)],{'targets':{}})[0]
        self.assertIn('Exact boundary_cases',row['statement'])
        self.assertIn('General exponents',row['motivation'])
        value['statement']['hypotheses']=''
        with self.assertRaisesRegex(ValueError,'hypotheses'):c.request_markdown(value)


class EvidenceTests(unittest.TestCase):
    def setUp(self):
        self.record=c.inventory([issue()],{'targets':{}})[0]
        self.proposal,self.audit,self.sources=candidate(self.record)

    def check(self):return c.validate_proposal(self.record,self.proposal,self.audit,self.sources)

    def test_host_fences_bind_real_bytes_and_separate_operations(self):
        self.assertEqual(self.check()['state'],'awaiting_pinned_elaboration_and_owner_review')
        self.assertNotIn('ready',self.check())
        self.audit['reviewer_operation']=self.proposal['producer_operation']
        with self.assertRaisesRegex(ValueError,'separate'):self.check()

    def test_stale_request_altered_source_and_omitted_clause_fail(self):
        for mutation in ('stale','source','omitted','missing-reason','unsupported'):
            with self.subTest(mutation=mutation):
                self.setUp()
                if mutation=='stale':self.proposal['source_digest']='f'*64
                elif mutation=='source':self.sources['source.txt']+=b' Changed.'
                elif mutation=='omitted':self.audit['clauses']=[]
                elif mutation=='missing-reason':self.audit['clauses'][0]['nonvacuity']='yes'
                elif mutation=='unsupported':self.audit['clauses'][0]['verdict']='gap'
                with self.assertRaises(ValueError):self.check()

    def test_vacuous_replacement_cannot_reuse_a_source_audit(self):
        self.proposal['target']['lean']='import Mathlib\ndef wishpool_target_prop : Prop := True\n'
        self.proposal['target']['target_digest']=c.digest(self.proposal['target']['lean'].encode())
        with self.assertRaisesRegex(ValueError,'another proposal'):self.check()

    def test_positive_model_flag_cannot_replace_completeness_evidence(self):
        self.audit={'schema':'mathesis.target-audit.v1','request':1,'source_digest':self.record['source_digest'],
                    'reviewer_operation':'other','proposal_digest':c.digest(c.packed(self.proposal)),'disposition':'supported','approved':True,'clauses':[]}
        with self.assertRaisesRegex(ValueError,'incomplete source audit'):self.check()

    def test_existing_target_is_not_replaced_and_stage_keeps_environment(self):
        with self.assertRaisesRegex(ValueError,'immutable'):
            c.maintenance_files(self.record,self.proposal,self.audit,self.sources,{'targets':{'request-1':self.proposal['target']},'environment':self.proposal['environment']})
        with tempfile.TemporaryDirectory() as root:
            c.stage(self.proposal,Path(root))
            self.assertEqual(json.loads((Path(root)/'environment.json').read_bytes()),self.proposal['environment'])
            self.assertFalse((Path(root)/'elaboration.json').exists())

    def test_missing_rust_validator_never_falls_back_to_python_policy(self):
        with patch.dict(os.environ, {'MATHESIS_PROOF_HARNESS_BINARY':''}), patch.object(c.shutil, 'which', return_value=None):
            with self.assertRaisesRegex(ValueError, 'build the pinned'):
                self.check()

    def test_separate_preparation_reading_stays_preparing_without_target_authority(self):
        with tempfile.TemporaryDirectory() as root:
            root=Path(root); folder=root/'preparation'/'request-1'; (folder/'sources').mkdir(parents=True)
            (folder/'proposal.json').write_bytes(c.packed(self.proposal)); (folder/'audit.json').write_bytes(c.packed(self.audit))
            for name,data in self.sources.items():(folder/'sources'/name).write_bytes(data)
            rows=c.admitted_readings([copy.deepcopy(self.record)],root,{'targets':{}})
            self.assertEqual(rows[0]['state'],'preparing')
            self.assertIsNone(rows[0]['target'])
            self.assertEqual(rows[0]['basis'],'separately_audited_proposal_pending_admission')
            self.assertIn('protected maintainer acceptance',rows[0]['known_evidence'])
            (folder/'sources'/'source.txt').write_bytes(b'changed source')
            with self.assertRaisesRegex(ValueError,'source bytes differ'):
                c.admitted_readings([copy.deepcopy(self.record)],root,{'targets':{}})
            (folder/'sources'/'source.txt').unlink()
            outside=root.parent/(root.name+'-outside.txt')
            try:
                outside.write_text('Private fixture outside source root')
                (folder/'sources'/'source.txt').symlink_to(outside)
                with self.assertRaisesRegex(ValueError,'unsafe preparation'):
                    c.admitted_readings([copy.deepcopy(self.record)],root,{'targets':{}})
            finally:outside.unlink(missing_ok=True)

    def test_shared_capacity_does_not_allocate_a_new_pool(self):
        self.assertEqual(producer.phase({'kind':producer.KIND,'phase':'authoring'}),{'phase':'authoring'})
        self.assertEqual(producer.phase({'kind':producer.KIND,'phase':'awaiting_maintenance'}),{'phase':'published'})
        intent=producer.intent(self.record,'a'*40,'existing-workspace')
        again=producer.intent(self.record,'a'*40,'existing-workspace')
        self.assertEqual(intent['idempotency_key'],again['idempotency_key'])
        self.assertEqual(intent['request']['workspace_id'],'existing-workspace')
        self.assertNotIn('approve',intent['request'])
        self.assertNotEqual(intent['key'],producer.intent(self.record,'a'*40,'existing-workspace','audit',self.proposal)['key'])


class QueueIntegrationTests(unittest.TestCase):
    def ledger(self, jobs=()):
        class Ledger:
            def __init__(self):self.rows=copy.deepcopy(list(jobs));self.saved={}
            def jobs(self):return self.rows
            def get(self,key):return next((r for r in self.rows if r['key']==key),None)
            def put(self,state,files=None):
                old=self.get(state['key'])
                if old is None:self.rows.append(state)
                elif old is not state:old.update(copy.deepcopy(state))
                self.saved.update(files or {})
        return Ledger()

    def test_existing_provider_handle_resumes_without_new_admission_when_capacity_full(self):
        record=c.inventory([issue()],{'targets':{}})[0]
        state=producer.intent(record,'a'*40,'same-existing-workspace')
        state.update(phase='authoring',agent_id='original-agent')
        ledger=self.ledger([state,{'schema':'mathesis.cma-content.v1','key':'material','phase':'authoring'}])
        observed=[]
        with patch.object(producer.cma_content,'reconcile',side_effect=lambda provider,s,save:observed.append(s['agent_id'])):
            result=producer.reconcile([record],ledger,object(),'same-existing-workspace',2,'a'*40)
        self.assertEqual(observed,['original-agent'])
        self.assertEqual(len(ledger.rows),2)
        self.assertEqual(result['jobs'],1)

    def test_completed_source_is_preserved_before_cleanup_and_separate_audit(self):
        record=c.inventory([issue()],{'targets':{}})[0]
        state=producer.intent(record,'a'*40,'same-existing-workspace')
        state.update(phase='sources_ready',agent_id='original-agent',worktree_path='/home/worktree')
        proposal,_,_=candidate(record);proposal['producer_operation']=state['key']
        ledger=self.ledger([state]);data=c.packed(proposal)
        class Provider:
            def file(self,agent,path):return data
        admitted=[]
        def cleanup(provider,ledger,s):
            assert ledger.saved and s['output_saved']
            s['cleanup_complete']=True;ledger.put(s)
        def observe(provider,s,save):
            admitted.append(s);s.update(phase='provisioning',lifecycle_id='original-lifecycle');save(s)
        with patch.object(producer,'cleanup',side_effect=cleanup),patch.object(producer.cma_content,'reconcile',side_effect=observe):
            producer.reconcile([record],ledger,Provider(),'same-existing-workspace',1,'a'*40)
        self.assertEqual(len(admitted),1)
        self.assertEqual(admitted[0]['identity']['stage'],'audit')
        self.assertNotEqual(admitted[0]['key'],state['key'])
        self.assertEqual(admitted[0]['proposal'],proposal)

    def test_unstopped_completed_agent_still_counts_against_shared_capacity(self):
        self.assertEqual(producer.phase({'kind':producer.KIND,'phase':'awaiting_review','agent_id':'still-live'}),{'phase':'authoring'})

class MaintenanceHandoffTests(unittest.TestCase):
    def test_retry_reuses_one_protected_branch_and_pr_without_writing_main(self):
        class API:
            def __init__(self):self.ref=None;self.files={};self.posts=[];self.pulls=[]
            def state(self,name):return ('main','a'*40,'b'*40,{})
            def sync(self,name,files,managed,message,state):
                assert state[0].startswith('curation/')
                self.files=files;self.ref={'object':{'sha':'c'*40}}
            def call(self,method,path,data=None,missing=False):
                if '/git/ref/heads/' in path:return self.ref
                if path.endswith('/git/refs'):
                    self.posts.append((path,data));self.ref={'object':{'sha':data['sha']}};return self.ref
                if '/git/trees/' in path:return {'truncated':False,'tree':[{'path':p,'type':'blob','sha':producer.publish.sha(b)} for p,b in self.files.items()]}
                if method=='GET' and '/pulls?' in path:return self.pulls
                if method=='POST' and path.endswith('/pulls'):
                    self.posts.append((path,data));self.pulls=[{'html_url':'https://github.com/mathesis-papers/contribute/pull/1'}];return self.pulls[0]
                raise AssertionError((method,path))
        api=API();files={'targets.json':b'{"schema":"fixture"}'}
        first=producer.propose_maintenance(api,files)
        self.assertEqual(producer.propose_maintenance(api,files),first)
        self.assertEqual(len(api.posts),2)
        self.assertEqual(api.posts[-1][1]['base'],'main')
        self.assertNotIn('merge',api.posts[-1][0])

class DerivedPublicationTests(unittest.TestCase):
    def test_discovery_uses_existing_projection_without_touching_protected_proof_base(self):
        class API:
            def __init__(self): self.receipts={}; self.calls=[]; self.proof_base='a'*40
            def sync(self, name, files, managed, message):
                self.calls.append((name,files)); self.receipts[name]={'after':'b'*40}
                self.asserted = managed('curation/index.json') and not managed('targets.json') and not managed('proofs/request-97/Solution.lean')
        api=API()
        with tempfile.TemporaryDirectory() as root:
            output=Path(root)
            c.write_inventory(c.inventory([issue()], {'targets':{}}),output)
            result=producer.publish_inventory(api,output)
        self.assertEqual(api.calls[0][0],'formalization')
        self.assertTrue(api.asserted)
        self.assertEqual(api.proof_base,'a'*40)
        self.assertEqual(result,{'after':'b'*40})
        self.assertIsNone(producer.propose_maintenance(api,{}))
        with self.assertRaisesRegex(ValueError,'derived inventory'):
            producer.propose_maintenance(api,{'curation/index.json':b'{}'})

class PublicReadbackTests(unittest.TestCase):
    def test_readback_uses_canonical_digest_before_display_title_trimming(self):
        record=c.inventory([issue()],{'targets':{}})[0]
        proposal,_,_=candidate(record)
        snapshot={'revision':9,'observed_at':'2026-11-29T00:00:00Z','requests':[{
            'number':1,'title':'Coprime coefficients','body':issue()['body'],'source_digest':record['source_digest'],
            'contribution_target':{'id':'request-1','target_digest':proposal['target']['target_digest'],'revision':'a'*40}}]}
        class Response:
            def __enter__(self):return self
            def __exit__(self,*args):pass
            def read(self,limit):return json.dumps(snapshot).encode()
        with patch.object(producer.urllib.request,'urlopen',return_value=Response()):
            self.assertEqual(producer.public_readback('https://mathesis-omega-research.apps.chrono-ai.fun',record,proposal)['snapshot_revision'],9)
            snapshot['requests'][0]['source_digest']='b'*64
            with self.assertRaisesRegex(ValueError,'stale'):producer.public_readback('https://mathesis-omega-research.apps.chrono-ai.fun',record,proposal)

class ChangedAcceptedInputTests(unittest.TestCase):
    def test_actual_legacy_and_563_candidate_bindings_fail_closed_without_retagging(self):
        fixtures=Path(__file__).parent/'fixtures'/'source-bindings'
        registry=json.loads((fixtures/'targets.json').read_bytes())
        self.assertEqual(c.digest((fixtures/'targets.json').read_bytes()),'34ad8f31ae7808910510761d5d940ea9e6a0bf4a2f5c5f62eb7be3a0aeb84a1b')
        evidence=json.loads((fixtures/'source-bindings.json').read_bytes())
        issues=[dict(number=v['request'],title=v['canonical_input']['title'],body=v['canonical_input']['body'],state='open') for v in evidence['bindings'].values()]
        proposal=json.loads((fixtures/'candidate-563.json').read_bytes())
        self.assertNotIn('request-563',registry['targets'])
        self.assertEqual(proposal['target']['state'],'preparing')
        # A transport-only ready control tests the embedded source-binding path;
        # it does not admit this candidate or create a proof/elaboration receipt.
        registry['targets']['request-563']=copy.deepcopy(proposal['target'])
        registry['targets']['request-563']['state']='ready'
        issues.append(json.loads((fixtures/'issue-563.json').read_bytes()))
        source_bytes=c.packed(registry)
        for mutation in ('unchanged','claim_comment','title','body','missing','mismatched','missing_candidate'):
            current=copy.deepcopy(issues);reviewed=copy.deepcopy(evidence);targets=copy.deepcopy(registry)
            if mutation=='missing':reviewed=None
            if mutation=='mismatched':
                for v in reviewed['bindings'].values():v['target_record_digest']='f'*64
            if mutation=='missing_candidate':del targets['targets']['request-563']['request_source_digest']
            for i in current:
                if mutation=='title':i['title']+='; also prove an additional conclusion'
                if mutation=='body':i['body']+='\nAlso prove an additional conclusion.'
                if mutation=='claim_comment':i.update(updated_at='2026-11-30T00:00:00Z',comments=2,assignees=[{'login':'participant'}])
            records=c.inventory(current,targets,('request-735','request-737'),reviewed)
            for row in records:
                associated=(mutation in ('unchanged','claim_comment') or mutation in ('missing','mismatched') and row['request']==563 or mutation=='missing_candidate' and row['request']!=563)
                with self.subTest(mutation=mutation,request=row['request']):
                    self.assertEqual(row['target'] is not None,associated)
                    self.assertEqual(not row['gaps'],associated)
                    if associated:
                        self.assertEqual(row['state'],'proof_submitted' if row['request'] in (735,737) else 'fixed_target')
                        self.assertEqual(row['statement'],targets['targets'][row['target']]['review']['source_statement'])
                    else:
                        self.assertEqual(row['state'],'preparing')
                        self.assertEqual(row['request_kind'],'fixed_target_revision')
                        self.assertTrue({'target_revision','source_binding'} & {g['code'] for g in row['gaps']})
                        self.assertNotEqual(row['basis'],'existing_admitted_target')
            self.assertEqual(c.packed(registry),source_bytes)

    def test_changed_input_does_not_inherit_a_previously_admitted_statement_or_repeat_completed_authoring(self):
        original=issue()
        record=c.inventory([original],{'targets':{}})[0]
        proposal,_,_=candidate(record)
        target=copy.deepcopy(proposal['target']);target['state']='ready'
        changed=copy.deepcopy(original);changed['body']+='\nA genuinely changed conclusion.'
        actual=c.inventory([changed],{'targets':{'request-1':target}})[0]
        self.assertEqual(actual['state'],'preparing')
        self.assertEqual(actual['request_kind'],'fixed_target_revision')
        self.assertIn('target_revision',[r['code'] for r in actual['gaps']])
        self.assertIsNone(actual['target'])
        self.assertNotEqual(actual['statement'],target['review'].get('source_statement'))


class SeedAuditTests(unittest.TestCase):
    def test_source_identical_review_resumes_across_control_pin_changes(self):
        record=c.inventory([issue()],{'targets':{}})[0]
        proposal,_,sources=candidate(record)
        existing=producer.intent(record,'a'*40,'existing-workspace','audit',proposal)
        existing.update(phase='authoring',agent_id='original-reviewer')
        ledger=QueueIntegrationTests().ledger([existing])
        with patch.object(producer,'source_bytes',return_value=sources),patch.object(producer.cma_content,'reconcile',side_effect=AssertionError('must not restart the reviewer')):
            self.assertTrue(producer.seed_audit(record,proposal,{'environment':proposal['environment']},ledger,object(),'existing-workspace',1,'b'*40))
        self.assertEqual(len(ledger.rows),1)
        self.assertEqual(ledger.rows[0]['agent_id'],'original-reviewer')

if __name__=='__main__':unittest.main()
