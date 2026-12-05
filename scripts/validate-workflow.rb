#!/usr/bin/env ruby
# Fallback when actionlint is unavailable: parse YAML, validate controls and bash -n each run block.
require 'yaml'
require 'tempfile'
require 'open3'
require 'json'
workflow = YAML.load_file('.github/workflows/publish.yml')
triggers = workflow['on'] || workflow[true] # YAML 1.1 treats "on" as a boolean.
raise 'hourly + manual triggers required' unless triggers['schedule'] == [{'cron' => '23 * * * *'}] && triggers.key?('workflow_dispatch')
raise 'selected material recovery must be an optional manual input' unless
  triggers.dig('workflow_dispatch', 'inputs', 'material_key') == {
    'description' => 'Recover only this existing material job after normal publication; skip whole-paper work (empty keeps the ordinary queue)',
    'type' => 'string', 'default' => ''
  }
raise 'excess workflow permissions' unless workflow['permissions'] == {'contents' => 'read'}
raise 'overlapping runs allowed' unless workflow['concurrency']['cancel-in-progress'] == false
publisher = workflow.fetch('jobs').fetch('publish')
# https://docs.github.com/en/actions/reference/workflows-and-actions/contexts#context-availability
# jobs.<job_id>.env excludes runner; the first step exports the existing path
# at execution time, before checkout and every native control caller.
raise 'runner path belongs in a step, not job env' if publisher.fetch('env', {}).key?('MATHESIS_LAYER_CONTROL')
layer_setup = publisher.fetch('steps').first
raise 'native layer setup must run before checkout' unless layer_setup['working-directory'] == '${{ runner.temp }}' &&
  layer_setup['run'] == %q{printf 'MATHESIS_LAYER_CONTROL=%s/mathesis-publisher/template/docs/layer-mathesis/mathesis\n' "$RUNNER_TEMP" >> "$GITHUB_ENV"}
publisher_steps = publisher.fetch('steps')
readback_index = publisher_steps.index { |step| step['id'] == 'public_readback' }
raise 'public readback required before downstream App callers' unless readback_index
# Anonymous readback and independent curation can each outlive an earlier App
# token. Each downstream caller must mint its own narrow token at its boundary.
token_inputs = {
  'app-id' => '${{ vars.MATHESIS_APP_ID }}',
  'private-key' => '${{ secrets.MATHESIS_APP_PRIVATE_KEY }}',
  'owner' => 'mathesis-papers'
}
core_token_inputs = {
  'app-id' => '${{ vars.MATHESIS_CORE_APP_ID }}',
  'private-key' => '${{ secrets.MATHESIS_CORE_APP_PRIVATE_KEY }}',
  'owner' => 'the-omega-institute'
}
core_public_repositories = "mathesis-catalog\nmathesis-contribute\nmathesis-formalization\nmathesis-paper-template\n"
core_repositories = core_public_repositories + "mathesis-production-state\n"
core_state_mint = core_token_inputs.merge('repositories' => 'mathesis-production-state', 'permission-contents' => 'write')
core_material_mint = core_token_inputs.merge(
  'repositories' => "mathesis-catalog\nmathesis-production-state\n", 'permission-contents' => 'write'
)
core_publisher_mint = core_token_inputs.merge('repositories' => core_repositories, 'permission-contents' => 'write', 'permission-pull-requests' => 'read')
def core_env(id, profile, conditional = false)
  gate = "steps.#{id}.outputs.token"
  {
    'PUBLISHER_CORE_TOKEN' => "${{ steps.#{id}.outputs.token }}",
    'PUBLISHER_CORE_APP_ID' => conditional ? "${{ #{gate} && vars.MATHESIS_CORE_APP_ID || '' }}" : '${{ vars.MATHESIS_CORE_APP_ID }}',
    'PUBLISHER_CORE_APP_INSTALLATION_ID' => "${{ steps.#{id}.outputs.installation-id }}",
    'PUBLISHER_CORE_APP_PRIVATE_KEY' => conditional ? "${{ #{gate} && secrets.MATHESIS_CORE_APP_PRIVATE_KEY || '' }}" : '${{ secrets.MATHESIS_CORE_APP_PRIVATE_KEY }}',
    'PUBLISHER_CORE_PROFILE' => profile
  }
end
core_source_env = {
  'MATHESIS_CORE_SOURCE_TOKEN' => '${{ steps.core_source_app.outputs.token }}',
  'MATHESIS_CORE_SOURCE_APP_ID' => '${{ vars.MATHESIS_CORE_APP_ID }}',
  'MATHESIS_CORE_SOURCE_APP_INSTALLATION_ID' => '${{ steps.core_source_app.outputs.installation-id }}',
  'MATHESIS_CORE_SOURCE_APP_PRIVATE_KEY' => '${{ secrets.MATHESIS_CORE_APP_PRIVATE_KEY }}'
}
stage_core_source_env = core_source_env.merge(
  'MATHESIS_CORE_SOURCE_APP_ID' => "${{ !inputs.dry_run && vars.MATHESIS_CORE_APP_ID || '' }}",
  'MATHESIS_CORE_SOURCE_APP_PRIVATE_KEY' => "${{ !inputs.dry_run && secrets.MATHESIS_CORE_APP_PRIVATE_KEY || '' }}"
)
whole_core_source_env = {
  'MATHESIS_CORE_SOURCE_TOKEN' => "${{ steps.whole_core_app.outputs.token && steps.core_source_app.outputs.token || '' }}",
  'MATHESIS_CORE_SOURCE_APP_ID' => "${{ steps.whole_core_app.outputs.token && vars.MATHESIS_CORE_APP_ID || '' }}",
  'MATHESIS_CORE_SOURCE_APP_INSTALLATION_ID' => "${{ steps.whole_core_app.outputs.token && steps.core_source_app.outputs.installation-id || '' }}",
  'MATHESIS_CORE_SOURCE_APP_PRIVATE_KEY' => "${{ steps.whole_core_app.outputs.token && secrets.MATHESIS_CORE_APP_PRIVATE_KEY || '' }}"
}
# The live paper-source reader needs authenticated Metadata facts before stage,
# while dry-run/probe and the existing post-stage publication fences stay intact.
stage_index = publisher_steps.index { |step| step['id'] == 'stage' }
source_index = publisher_steps.index { |step| step['id'] == 'paper_source_app' }
core_source_index = publisher_steps.index { |step| step['id'] == 'core_source_app' }
test_index = publisher_steps.index { |step| step['name'] == 'Test native publisher, provider recovery and source curation' }
archive_mint_index = publisher_steps.index { |step| step['id'] == 'archive_core_app' }
archive_index = publisher_steps.index { |step| step['id'] == 'archives' }
archives = publisher_steps.fetch(archive_index)
archive_mint = publisher_steps.fetch(archive_mint_index)
raise 'accepted archives need their own state-only Core token after tests and before source mints' unless
  archive_mint_index == test_index + 1 && archive_index == archive_mint_index + 1 &&
  archive_mint['if'] == '${{ !inputs.dry_run }}' && !archive_mint['continue-on-error'] &&
  archive_mint['uses'] == 'actions/create-github-app-token@fee1f7d63c2ff003460e3d139729b119787bc349' &&
  archive_mint['with'] == core_state_mint
raise 'Zenodo authority must stay in the native accepted-archive caller and be empty in dry runs' unless
  archives.dig('env', 'MATHESIS_ZENODO_ACCESS_TOKEN') == "${{ !inputs.dry_run && (secrets.MATHESIS_ZENODO_ACCESS_TOKEN || secrets.ZENODO_TOKEN) || '' }}" &&
  archives.dig('env', 'ARCHIVE_DRY_RUN') == "${{ inputs.dry_run && 'true' || 'false' }}" &&
  archives.dig('env', 'ARCHIVE_PRODUCTION_ENABLED') == "${{ vars.MATHESIS_ACCEPTED_ARCHIVES || 'disabled' }}" &&
  archives['run'].include?('[ "$ARCHIVE_PRODUCTION_ENABLED" = enabled ]') &&
  !archives.fetch('env').key?('PUBLISHER_TOKEN') &&
  archives['run'].include?('archive-publications reconcile') &&
  archives['run'].include?('mode+=(--apply)') &&
  publisher_steps.select { |step| step.fetch('env', {}).key?('MATHESIS_ZENODO_ACCESS_TOKEN') } == [archives]
raise 'source token must follow trusted tests and immediately precede stage' unless
  test_index && source_index && core_source_index && source_index == archive_index + 1 &&
  core_source_index == source_index + 1 && stage_index == core_source_index + 1
source_mint = publisher_steps.fetch(source_index)
raise 'source token must be read-only, default-revoked and absent in dry-run' unless
  source_mint['uses'] == 'actions/create-github-app-token@fee1f7d63c2ff003460e3d139729b119787bc349' &&
  source_mint['if'] == '${{ !inputs.dry_run }}' && !source_mint['continue-on-error'] &&
  source_mint['with'] == token_inputs.merge('permission-contents' => 'read')
core_source_mint = publisher_steps.fetch(core_source_index)
raise 'public core source mint must use only its independent read-only installation and four public repositories' unless
  core_source_mint['uses'] == source_mint['uses'] && core_source_mint['if'] == source_mint['if'] &&
  !core_source_mint['continue-on-error'] &&
  core_source_mint['with'] == core_token_inputs.merge('repositories' => core_public_repositories, 'permission-contents' => 'read')
source_env = {
  'MATHESIS_PAPER_SOURCE_TOKEN' => '${{ steps.paper_source_app.outputs.token }}',
  'MATHESIS_PAPER_SOURCE_APP_ID' => '${{ vars.MATHESIS_APP_ID }}',
  'MATHESIS_PAPER_SOURCE_APP_INSTALLATION_ID' => '${{ steps.paper_source_app.outputs.installation-id }}',
  'MATHESIS_PAPER_SOURCE_APP_PRIVATE_KEY' => '${{ secrets.MATHESIS_APP_PRIVATE_KEY }}'
}
stage_source_env = source_env.merge(
  'MATHESIS_PAPER_SOURCE_APP_ID' => "${{ !inputs.dry_run && vars.MATHESIS_APP_ID || '' }}",
  'MATHESIS_PAPER_SOURCE_APP_PRIVATE_KEY' => "${{ !inputs.dry_run && secrets.MATHESIS_APP_PRIVATE_KEY || '' }}"
)
raise 'source credentials must stay in native source-reading callers and be absent in dry-run' unless
  publisher_steps.fetch(stage_index).fetch('env') == stage_source_env.merge(stage_core_source_env) &&
  publisher_steps.select { |step| step.fetch('env', {}).keys.any? { |key| key.start_with?('MATHESIS_PAPER_SOURCE_') } }.map { |step| step['id'] } == %w[stage projection lean4human_delivery whole_reconcile materials material_publish]
%w[app app_no_issues].each do |id|
  index = publisher_steps.index { |step| step['id'] == id }
  raise 'write token must remain after successful stage and absent in dry-run' unless index && index > stage_index &&
    publisher_steps[index]['if'].include?('!inputs.dry_run') && !publisher_steps[index]['if'].include?('always()')
end
projection = publisher_steps.find { |step| step['id'] == 'projection' }
core_mint_index = publisher_steps.index { |step| step['id'] == 'core_app' }
core_mint = publisher_steps.fetch(core_mint_index)
raise 'projection core mint must follow stage and immediately precede apply with five repositories and no PR-write scope' unless
  core_mint_index > stage_index && publisher_steps.fetch(core_mint_index + 1) == projection &&
  core_mint['if'] == '${{ !inputs.dry_run }}' && !core_mint['continue-on-error'] &&
  core_mint['uses'] == source_mint['uses'] && core_mint['with'] == core_publisher_mint
renewal_env = {
  'PUBLISHER_APP_ID' => '${{ vars.MATHESIS_APP_ID }}',
  'PUBLISHER_APP_INSTALLATION_ID' => '${{ steps.app.outputs.installation-id || steps.app_no_issues.outputs.installation-id }}',
  'PUBLISHER_APP_PRIVATE_KEY' => '${{ secrets.MATHESIS_APP_PRIVATE_KEY }}'
}
raise 'projection must pass the existing App identity only to its Rust renewing client' unless
  projection['run'] == 'scripts/catalog-control publish apply --stage "$RUNNER_TEMP/mathesis-publisher"' &&
  projection.fetch('env') == renewal_env.merge(source_env).merge(core_source_env).merge(core_env('core_app', 'publisher')).merge(
    'PUBLISHER_TOKEN' => '${{ steps.app.outputs.token || steps.app_no_issues.outputs.token }}',
    'PUBLISHER_ISSUES' => "${{ steps.app.outcome == 'success' && '1' || '0' }}"
  ) && publisher_steps.select { |step| step.fetch('env', {}).keys.any? { |key| key.start_with?('PUBLISHER_APP_') } } == [projection]
write_permissions = {'permission-administration' => 'write', 'permission-contents' => 'write',
                     'permission-pull-requests' => 'write', 'permission-pages' => 'write', 'permission-workflows' => 'write'}
%w[app app_no_issues].each do |id|
  expected = token_inputs.merge(write_permissions)
  expected['permission-issues'] = 'write' if id == 'app'
  raise 'projection renewal must preserve the existing App permission selection' unless
    publisher_steps.find { |step| step['id'] == id }.fetch('with') == expected
end
raise 'probe job must remain token-free' if workflow['jobs']['material-access']['steps'].any? { |step|
  step.fetch('uses', '').include?('create-github-app-token') ||
    step.fetch('env', {}).keys.any? { |key| key.start_with?('MATHESIS_PAPER_SOURCE_', 'MATHESIS_CORE_SOURCE_', 'PUBLISHER_') }
}
whole_index = publisher_steps.index { |step| step['id'] == 'whole_app' }
whole_mint = publisher_steps.fetch(whole_index)
whole_core_mint = publisher_steps.fetch(whole_index + 1)
whole = publisher_steps.fetch(whole_index + 2)
whole_gate = "${{ !cancelled() && steps.stage.outcome == 'success' && !inputs.material_key && !inputs.dry_run && vars.MATHESIS_WHOLE_PAPER_AUTOMATION == 'enabled' }}"
raise 'whole caller must follow ordinary publication and use a fresh scoped token' unless
  whole_index > readback_index && whole['id'] == 'whole_reconcile' &&
  whole_mint['if'] == whole_gate && whole_mint['uses'] == 'actions/create-github-app-token@fee1f7d63c2ff003460e3d139729b119787bc349' &&
  whole_mint['with'] == token_inputs.merge('permission-contents' => 'write', 'permission-pull-requests' => 'write') &&
  !whole_mint['continue-on-error'] && whole['if'] == "${{ !cancelled() && steps.stage.outcome == 'success' && !inputs.material_key }}" &&
  whole_core_mint['id'] == 'whole_core_app' && whole_core_mint['if'] == whole_gate &&
  whole_core_mint['uses'] == source_mint['uses'] && !whole_core_mint['continue-on-error'] &&
  whole_core_mint['with'] == core_state_mint
whole_env = whole.fetch('env')
raise 'whole dry-run must have no provider/write/source secret capability' unless
  whole_env['PUBLISHER_TOKEN'] == '${{ steps.whole_app.outputs.token }}' &&
  whole_env['WHOLE_EFFECTS'] == "${{ !inputs.dry_run && vars.MATHESIS_WHOLE_PAPER_AUTOMATION == 'enabled' }}" &&
  whole_env['MATHESIS_PAPER_SOURCE_APP_ID'] == "${{ steps.whole_app.outputs.token && vars.MATHESIS_APP_ID || '' }}" &&
  whole_env['MATHESIS_PAPER_SOURCE_APP_INSTALLATION_ID'] == '${{ steps.whole_app.outputs.installation-id }}' &&
  whole_env['MATHESIS_PAPER_SOURCE_APP_PRIVATE_KEY'] == "${{ steps.whole_app.outputs.token && secrets.MATHESIS_APP_PRIVATE_KEY || '' }}" &&
  whole_env['CMA_TOKEN'] == "${{ steps.whole_app.outputs.token && secrets.MATHESIS_MATERIALS_CMA_TOKEN || '' }}" &&
  core_env('whole_core_app', 'state', true).merge(whole_core_source_env).all? { |key, value| whole_env[key] == value } &&
  whole['run'].include?('scripts/catalog-control paper-pipeline reconcile --source-first') &&
  whole['run'].include?('if [ "$WHOLE_EFFECTS" = true ]; then') && whole['run'].include?('mode+=(--apply)')
production = JSON.parse(File.read('production.json'))
material_build = publisher_steps.find { |step| step['id'] == 'material_build' }.fetch('run')
raise 'native runtime must be prepared before the pinned renderer, with no container bootstrap' unless
  material_build.index('hosted-materials prepare-runtime') < material_build.index('docker run') &&
  material_build.include?('--env MATHESIS_LAYER_BIN --env MATHESIS_LAYER_NO_BUILD=1') &&
  material_build.include?('--env MATERIAL_TOOLCHAIN_IMAGE="$material_image"') &&
  material_build.include?('--mount "type=bind,src=$MATHESIS_LAYER_BIN,dst=$MATHESIS_LAYER_BIN,readonly"')
renderer = material_build[material_build.index('docker run')..-1]
raise 'renderer must not inherit App, source-reader or provider credentials' if
  renderer.match?(/--env-file|(?:--env(?:\s+|=)|-e\s*)(?:PUBLISHER|MATHESIS_(?:CORE|PAPER)_SOURCE|CMA_TOKEN|GH_TOKEN)/)
whole_policy = production.fetch('whole_paper')
new_admissions = whole_policy.fetch('new_admissions')
raise 'whole-paper policy requires a boolean admission flag, enabled recovery and prepared publication, and the CMA backend' unless
  [true, false].include?(new_admissions) &&
  whole_policy.slice('enabled', 'new_admissions', 'prepared_publication', 'backend') ==
    {'enabled' => true, 'new_admissions' => new_admissions, 'prepared_publication' => true, 'backend' => 'cma'} &&
  (whole_policy.keys - %w[enabled new_admissions prepared_publication backend lane source_concurrency template_projection]).empty? &&
  [nil, 'collection', 'external'].include?(whole_policy['lane']) &&
  (whole_policy['source_concurrency'].nil? || (1..32).cover?(whole_policy['source_concurrency'])) &&
  [nil, true, false].include?(whole_policy['template_projection'])
delivery_mint_index = publisher_steps.index { |step| step['id'] == 'lean4human_app' }
delivery = publisher_steps.fetch(delivery_mint_index + 1)
delivery_mint = publisher_steps.fetch(delivery_mint_index)
raise 'Lean4Human delivery requires fresh state-only authority and opt-in' unless
  delivery_mint_index > readback_index && delivery['id'] == 'lean4human_delivery' &&
  delivery_mint['if'] == delivery['if'] && delivery['if'].include?('!inputs.dry_run') &&
  delivery['if'].include?("steps.projection.outcome == 'success'") &&
  delivery['if'].include?("steps.public_readback.outcome == 'success'") &&
  delivery['if'].include?("vars.MATHESIS_LEAN4HUMAN_AUTOMATION == 'enabled'") &&
  delivery_mint['uses'] == 'actions/create-github-app-token@fee1f7d63c2ff003460e3d139729b119787bc349' &&
  delivery_mint['with'] == core_state_mint &&
  !delivery.fetch('env').key?('PUBLISHER_TOKEN') &&
  source_env.merge(core_source_env).merge(core_env('lean4human_app', 'state')).all? { |key, value| delivery.fetch('env')[key] == value }
curation_checkout = publisher_steps.find { |step| step['name'] == 'Read protected contribution sources' }
curation_mint = publisher_steps.find { |step| step['id'] == 'curation_app' }
curation = publisher_steps.find { |step| step['name'] == 'Prepare the whole canonical queue and resume target operations' }
# Upstream curation is enabled with the material opt-in, a fresh two-repository
# contents-only Core token and a read-only contribution checkout. Downstream
# maintenance PRs (--maintenance) are never requested by the production caller.
core_curation_mint = core_token_inputs.merge(
  'repositories' => "mathesis-formalization\nmathesis-production-state\n", 'permission-contents' => 'write'
)
curation_gate = "${{ !cancelled() && !inputs.dry_run && vars.MATHESIS_MATERIALS_AUTOMATION == 'enabled' }}"
raise 'upstream curation must run without downstream PR authority and never borrow paper authority' unless
  [curation_checkout, curation_mint, curation].all? { |step| step['if'] == curation_gate } &&
  publisher_steps.index(curation_mint) > readback_index &&
  curation_checkout.dig('with', 'repository') == 'the-omega-institute/mathesis-contribute' &&
  curation_checkout.dig('with', 'ref') == 'main' &&
  curation_checkout.dig('with', 'persist-credentials') == false &&
  curation_mint['uses'] == source_mint['uses'] && curation_mint['with'] == core_curation_mint &&
  curation['run'].include?('scripts/catalog-control curate-targets --contribute') &&
  !curation['run'].include?('--maintenance') &&
  !curation.fetch('env').key?('PUBLISHER_TOKEN') &&
  core_env('curation_app', 'curation').all? { |key, value| curation.fetch('env')[key] == value }
reconcile_index = publisher_steps.index { |step| step['id'] == 'reconcile_app' }
reconcile_mint = publisher_steps.fetch(reconcile_index)
reconcile_core_mint = publisher_steps.fetch(reconcile_index + 1)
materials = publisher_steps.fetch(reconcile_index + 2)
raise 'material reconciliation must freshly mint independent paper and two-repository Core capabilities' unless
  reconcile_index > readback_index && materials['id'] == 'materials' &&
  reconcile_core_mint['id'] == 'reconcile_core_app' &&
  [reconcile_mint, reconcile_core_mint].all? { |step|
    step['if'] == materials['if'] && step['if'].include?('!inputs.dry_run') &&
      step['if'].include?("vars.MATHESIS_MATERIALS_AUTOMATION == 'enabled'") &&
      step['uses'] == source_mint['uses'] && !step['continue-on-error']
  } && reconcile_mint['with'] == token_inputs.merge('permission-contents' => 'write') &&
  reconcile_core_mint['with'] == core_material_mint &&
  materials.dig('env', 'PUBLISHER_TOKEN') == '${{ steps.reconcile_app.outputs.token }}'
raise 'manual selection must reach only the existing saved material recovery through quoted argv' unless
  materials.dig('env', 'MATERIAL_RECOVERY_KEY') == "${{ inputs.material_key || '' }}" &&
  materials['run'].include?('if [ "$PROJECTION_OUTCOME" != success ] || [ -n "$MATERIAL_RECOVERY_KEY" ]; then') &&
  materials['run'].include?('mode+=(--resume-only)') &&
  materials['run'].include?('mode+=(--key "$MATERIAL_RECOVERY_KEY")') &&
  materials['run'].include?('scripts/catalog-control hosted-materials reconcile') &&
  materials['run'].include?('"${mode[@]}"') &&
  !materials['run'].include?('${{')
# Execute the real argument preamble: normal schedule/manual behavior is
# unchanged, and even hostile input remains one literal argument for Rust.
material_preamble = materials['run'].split('scripts/catalog-control hosted-materials reconcile', 2).first
key = 'a' * 64
[['success', '', []], ['failure', '', ['--resume-only']],
 ['success', key, ['--resume-only', '--key', key]],
 ['failure', key, ['--resume-only', '--key', key]],
 ['success', '$(exit 7) with spaces', ['--resume-only', '--key', '$(exit 7) with spaces']]].each do |outcome, selected, expected|
  script = material_preamble + "\nfor argument in \"${mode[@]}\"; do printf '%s\\0' \"$argument\"; done\n"
  output, status = Open3.capture2e({'PROJECTION_OUTCOME' => outcome, 'MATERIAL_RECOVERY_KEY' => selected}, 'bash', '-c', script)
  raise 'selected material recovery changed default arguments or evaluated input' unless
    status.success? && output.split("\0") == expected
end
material_app_index = publisher_steps.index { |step| step['id'] == 'material_app' }
material_mint = publisher_steps.fetch(material_app_index)
material_core_mint = publisher_steps.fetch(material_app_index + 1)
material_publish = publisher_steps.fetch(material_app_index + 2)
material_attention = publisher_steps.fetch(material_app_index + 3)
[materials, material_publish].each do |caller|
  actual = caller.fetch('env').select { |key, _| key.start_with?('MATHESIS_PAPER_SOURCE_') }
  raise 'material source reads require the original read-only token and complete renewable identity' unless actual == source_env
end
raise 'post-render material publication requires fresh separate paper and two-repository Core capabilities' unless
  material_core_mint['id'] == 'material_core_app' && material_publish['id'] == 'material_publish' &&
  material_mint['if'] == "${{ !cancelled() && steps.materials.outputs.ready == 'true' }}" &&
  material_core_mint['if'] == material_mint['if'] &&
  [material_mint, material_core_mint].all? { |step| step['uses'] == source_mint['uses'] && !step['continue-on-error'] } &&
  material_mint['with'] == token_inputs.merge('permission-contents' => 'write', 'permission-workflows' => 'write') &&
  material_core_mint['with'] == core_material_mint &&
  material_attention['name'] == 'Preserve a build or publication failure without restarting authoring' &&
  [material_publish, material_attention].all? { |step| step.dig('env', 'PUBLISHER_TOKEN') == '${{ steps.material_app.outputs.token }}' }
raise 'only explicit selected publication may request the bounded native readback wait' unless
  material_publish.dig('env', 'MATERIAL_RECOVERY_KEY') == "${{ inputs.material_key || '' }}" &&
  material_publish['run'].include?('if [ -n "$MATERIAL_RECOVERY_KEY" ]; then') &&
  material_publish['run'].include?('mode+=(--wait-for-readback)') &&
  material_publish['run'].include?('scripts/catalog-control hosted-materials publish') &&
  material_publish['run'].include?('"${mode[@]}"') && !material_publish['run'].include?('${{')
publish_preamble = material_publish['run'].split('scripts/catalog-control hosted-materials publish', 2).first
[['', []], [key, ['--wait-for-readback']], ['$(exit 7) with spaces', ['--wait-for-readback']]].each do |selected, expected|
  script = publish_preamble + "\nfor argument in \"${mode[@]}\"; do printf '%s\\0' \"$argument\"; done\n"
  output, status = Open3.capture2e({'MATERIAL_RECOVERY_KEY' => selected}, 'bash', '-c', script)
  raise 'selected publication changed default argv or evaluated the key' unless status.success? && output.split("\0") == expected
end
attention_gate = "${{ !cancelled() && steps.materials.outputs.ready == 'true' && (steps.material_build.outcome == 'failure' || (steps.material_publish.outcome == 'failure' && steps.material_publish.outputs.source_committed != 'true')) }}"
raise 'acknowledged source publication must retain its original pending readback instead of host-build attention' unless material_attention['if'] == attention_gate
# The exact expression above is pinned before these route examples; source_committed
# is emitted by Rust only after the checked source publication acknowledges its SHA.
[['success', 'success', '', false], ['failure', 'skipped', '', true],
 ['success', 'failure', '', true], ['success', 'failure', 'true', false],
 ['failure', 'failure', 'true', true]].each do |build, publication, committed, expected|
  actual = build == 'failure' || (publication == 'failure' && committed != 'true')
  raise 'build/pre-commit failures or committed readback waits changed attention routing' unless actual == expected
end
core_callers = {
  archives => core_env('archive_core_app', 'state', true),
  projection => core_env('core_app', 'publisher'),
  delivery => core_env('lean4human_app', 'state'),
  whole => core_env('whole_core_app', 'state', true),
  curation => core_env('curation_app', 'curation'),
  materials => core_env('reconcile_core_app', 'material'),
  material_publish => core_env('material_core_app', 'material'),
  material_attention => core_env('material_core_app', 'state').reject { |name, _| name == 'PUBLISHER_CORE_TOKEN' }
}
core_callers.each do |caller, expected|
  actual = caller.fetch('env').select { |key, _| key.start_with?('PUBLISHER_CORE_') }
  raise 'Core write credentials must retain their own exact mint, profile, renewal identity and no fallback' unless actual == expected
end
raise 'Core write credentials escaped their scoped native callers' unless
  publisher_steps.select { |step| step.fetch('env', {}).keys.any? { |key| key.start_with?('PUBLISHER_CORE_') } } == core_callers.keys
core_source_callers = {
  publisher_steps.fetch(stage_index) => stage_core_source_env,
  projection => core_source_env,
  delivery => core_source_env,
  whole => whole_core_source_env,
  materials => core_source_env,
  publisher_steps.find { |step| step['id'] == 'material_build' } => core_source_env,
  material_publish => core_source_env,
  material_attention => core_source_env
}
core_source_callers.each do |caller, expected|
  actual = caller.fetch('env').select { |key, _| key.start_with?('MATHESIS_CORE_SOURCE_') }
  raise 'Core source credentials must remain read-only, independent and empty in dry-run' unless actual == expected
end
raise 'Core source credentials escaped their native host callers' unless
  publisher_steps.select { |step| step.fetch('env', {}).keys.any? { |key| key.start_with?('MATHESIS_CORE_SOURCE_') } } == core_source_callers.keys
raise 'an unreviewed installation mint was added to the production caller' unless
  publisher_steps.select { |step| step.fetch('uses', '').include?('create-github-app-token') }.map { |step| step['id'] } ==
    %w[archive_core_app paper_source_app core_source_app app app_no_issues core_app lean4human_app whole_app whole_core_app curation_app reconcile_app reconcile_core_app material_app material_core_app]
publisher_steps.drop(readback_index + 1).each do |step|
  token = step.fetch('env', {}).fetch('PUBLISHER_TOKEN', '')
  raise 'upfront App token reused after public readback' if token.match?(/steps\.app(?:_no_issues)?\./)
  core_token = step.fetch('env', {}).fetch('PUBLISHER_CORE_TOKEN', '')
  raise 'upfront Core publisher token reused after public readback' if core_token.match?(/steps\.core_app\./)
end
receipt_upload=publisher_steps.find { |step|step['name']=='Keep the checked inventory and publication receipts' }
archive_receipts=%w[mathesis-accepted-archives.json mathesis-accepted-archives.summary.json mathesis-publisher/archive-publications-original.json mathesis-publisher/archive-publications-original-summary.json mathesis-publisher/archive-publications.json mathesis-publisher/archive-publications-summary.json]
raise 'original and revalidated archive outcomes must survive failure in the existing receipt artifact' unless
  receipt_upload['if']=='always()' && archive_receipts.all? { |path|receipt_upload.dig('with','path').lines.map(&:strip).include?("${{ runner.temp }}/#{path}") }
check_job = workflow.fetch('jobs').fetch('prepared-lean-check')
check_steps = check_job.fetch('steps')
check_mints = check_steps.select { |step| step.fetch('uses', '').include?('create-github-app-token') }
check_caller = check_steps.last
raise 'prepared Lean check must follow publication, stay opt-in and use one state-only token' unless
  check_job['needs'] == 'publish' &&
  check_job['if'] == "${{ !cancelled() && !inputs.probe_only && !inputs.dry_run && !inputs.material_key && vars.MATHESIS_PREPARED_LEAN_CHECK != 'disabled' && github.ref == format('refs/heads/{0}', github.event.repository.default_branch) }}" &&
  check_mints.map { |step| step['id'] } == ['check_core_app'] && check_mints.first['with'] == core_state_mint &&
  check_steps.select { |step| step['uses'].to_s.start_with?('actions/checkout') }.all? { |step| step.dig('with', 'persist-credentials') == false } &&
  check_caller.fetch('env') == core_env('check_core_app', 'state') &&
  check_caller['run'].include?('scripts/catalog-control paper-pipeline check-prepared --workspace "$RUNNER_TEMP/lean-workspace"') &&
  check_steps.none? { |step| step.fetch('env', {}).keys.any? { |key| key.start_with?('CMA_', 'PUBLISHER_TOKEN', 'MATHESIS_PAPER_SOURCE_') } }
engineering = YAML.load_file('.github/workflows/paper-engineering.yml')
engineering_triggers = engineering['on'] || engineering[true]
raise 'engineering must be explicitly selected and serialized' unless
  engineering_triggers.keys == ['workflow_dispatch'] &&
  engineering_triggers.dig('workflow_dispatch', 'inputs', 'action', 'options') == %w[prepare propose complete status] &&
  engineering['permissions'] == {'contents' => 'read'} &&
  engineering['concurrency'] == {'group'=>'mathesis-paper-engineering-${{ inputs.repository_id }}', 'cancel-in-progress'=>false}
engineering_job = engineering.fetch('jobs').fetch('engineering')
raise 'engineering must run on the catalog default branch' unless
  engineering_job['if'] == "github.ref == format('refs/heads/{0}', github.event.repository.default_branch)"
engineering_steps = engineering_job.fetch('steps')
engineering_mints = engineering_steps.select { |step| step.fetch('uses', '').include?('create-github-app-token') }
raise 'engineering requires selected owner and state-only installation mints' unless
  engineering_mints.map { |step| step['id'] } == %w[paper_app state_app] &&
  engineering_mints.first['with'] == token_inputs.merge('repositories'=>'${{ steps.pin.outputs.paper }}',
    'permission-administration'=>'write', 'permission-actions'=>'read', 'permission-contents'=>'write',
    'permission-pull-requests'=>'write', 'permission-workflows'=>'write') &&
  engineering_mints.last['with'] == core_state_mint
engineering_caller = engineering_steps.last
raise 'engineering must scope the native command to one work, repository and edition' unless
  engineering_caller['run'].include?('scripts/catalog-control paper-engineering "$ACTION" --work "$WORK"') &&
  engineering_caller['run'].include?('--repository-id "$REPOSITORY_ID" --version "$VERSION" --apply') &&
  engineering_steps.none? { |step| step.fetch('env', {}).keys.any? { |key| key.start_with?('CMA_') } }
workflows = [workflow, engineering, YAML.load_file('.github/workflows/native-controls.yml'), YAML.load_file('controls/collection-pages.yml')]
steps = workflows.flat_map { |w| w['jobs'].values.flat_map { |job| job.fetch('steps', []) } }
steps.each do |step|
  if step['uses']
    raise "action is not pinned: #{step['uses']}" unless step['uses'].match?(/@[0-9a-f]{40}$/)
  end
  next unless step['run']
  Tempfile.create(['mathesis-workflow-', '.sh'], ENV['TMPDIR']) do |file|
    file.write(step['run'])
    file.flush
    output, status = Open3.capture2e('bash', '-n', file.path)
    raise "#{step['name']}: #{output}" unless status.success?
  end
end
Dir['scripts/*.sh'].each do |script|
  output, status = Open3.capture2e('bash', '-n', script)
  raise "#{script}: #{output}" unless status.success?
end
puts 'Workflow YAML, triggers, permissions, fresh downstream App routing, action pins and every shell block/script passed.'
