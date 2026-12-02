#!/usr/bin/env ruby
# Fallback when actionlint is unavailable: parse YAML, validate controls and bash -n each run block.
require 'yaml'
require 'tempfile'
require 'open3'
require 'json'
workflow = YAML.load_file('.github/workflows/publish.yml')
triggers = workflow['on'] || workflow[true] # YAML 1.1 treats "on" as a boolean.
raise 'hourly + manual triggers required' unless triggers['schedule'] == [{'cron' => '23 * * * *'}] && triggers.key?('workflow_dispatch')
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
# The live paper-source reader needs authenticated Metadata facts before stage,
# while dry-run/probe and the existing post-stage publication fences stay intact.
stage_index = publisher_steps.index { |step| step['id'] == 'stage' }
source_index = publisher_steps.index { |step| step['id'] == 'paper_source_app' }
test_index = publisher_steps.index { |step| step['name'] == 'Test native publisher, provider recovery and source curation' }
raise 'source token must follow trusted tests and immediately precede stage' unless
  test_index && source_index && source_index == test_index + 1 && stage_index == source_index + 1
source_mint = publisher_steps.fetch(source_index)
raise 'source token must be read-only, default-revoked and absent in dry-run' unless
  source_mint['uses'] == 'actions/create-github-app-token@fee1f7d63c2ff003460e3d139729b119787bc349' &&
  source_mint['if'] == '${{ !inputs.dry_run }}' && !source_mint['continue-on-error'] &&
  source_mint['with'] == token_inputs.merge('permission-contents' => 'read')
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
raise 'source credentials must be scoped to staging/apply and absent in dry-run' unless
  publisher_steps.fetch(stage_index).fetch('env') == stage_source_env &&
  publisher_steps.select { |step| step.fetch('env', {}).keys.any? { |key| key.start_with?('MATHESIS_PAPER_SOURCE_') } }.map { |step| step['id'] } == %w[stage projection lean4human_delivery whole_reconcile]
%w[app app_no_issues].each do |id|
  index = publisher_steps.index { |step| step['id'] == id }
  raise 'write token must remain after successful stage and absent in dry-run' unless index && index > stage_index &&
    publisher_steps[index]['if'].include?('!inputs.dry_run') && !publisher_steps[index]['if'].include?('always()')
end
projection = publisher_steps.find { |step| step['id'] == 'projection' }
renewal_env = {
  'PUBLISHER_APP_ID' => '${{ vars.MATHESIS_APP_ID }}',
  'PUBLISHER_APP_INSTALLATION_ID' => '${{ steps.app.outputs.installation-id || steps.app_no_issues.outputs.installation-id }}',
  'PUBLISHER_APP_PRIVATE_KEY' => '${{ secrets.MATHESIS_APP_PRIVATE_KEY }}'
}
raise 'projection must pass the existing App identity only to its Rust renewing client' unless
  projection['run'] == 'scripts/catalog-control publish apply --stage "$RUNNER_TEMP/mathesis-publisher"' &&
  projection.fetch('env') == renewal_env.merge(source_env).merge(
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
    step.fetch('env', {}).keys.any? { |key| key.start_with?('MATHESIS_PAPER_SOURCE_') }
}
whole_index = publisher_steps.index { |step| step['id'] == 'whole_app' }
whole_mint = publisher_steps.fetch(whole_index)
whole = publisher_steps.fetch(whole_index + 1)
whole_gate = "${{ !cancelled() && steps.stage.outcome == 'success' && !inputs.dry_run && vars.MATHESIS_MATERIALS_AUTOMATION == 'enabled' && vars.MATHESIS_WHOLE_PAPER_AUTOMATION == 'enabled' }}"
raise 'whole caller must follow ordinary publication and use a fresh scoped token' unless
  whole_index > readback_index && whole['id'] == 'whole_reconcile' &&
  whole_mint['if'] == whole_gate && whole_mint['uses'] == 'actions/create-github-app-token@fee1f7d63c2ff003460e3d139729b119787bc349' &&
  whole_mint['with'] == token_inputs.merge('permission-contents' => 'write', 'permission-pull-requests' => 'write') &&
  !whole_mint['continue-on-error'] && whole['if'] == "${{ !cancelled() && steps.stage.outcome == 'success' }}"
whole_env = whole.fetch('env')
raise 'whole dry-run must have no provider/write/source secret capability' unless
  whole_env['PUBLISHER_TOKEN'] == '${{ steps.whole_app.outputs.token }}' &&
  whole_env['WHOLE_EFFECTS'] == "${{ !inputs.dry_run && vars.MATHESIS_MATERIALS_AUTOMATION == 'enabled' && vars.MATHESIS_WHOLE_PAPER_AUTOMATION == 'enabled' }}" &&
  whole_env['MATHESIS_PAPER_SOURCE_APP_ID'] == "${{ steps.whole_app.outputs.token && vars.MATHESIS_APP_ID || '' }}" &&
  whole_env['MATHESIS_PAPER_SOURCE_APP_INSTALLATION_ID'] == '${{ steps.whole_app.outputs.installation-id }}' &&
  whole_env['MATHESIS_PAPER_SOURCE_APP_PRIVATE_KEY'] == "${{ steps.whole_app.outputs.token && secrets.MATHESIS_APP_PRIVATE_KEY || '' }}" &&
  whole_env['CMA_TOKEN'] == "${{ steps.whole_app.outputs.token && secrets.MATHESIS_MATERIALS_CMA_TOKEN || '' }}" &&
  whole['run'].include?('scripts/catalog-control paper-pipeline reconcile') &&
  whole['run'].include?('if [ "$WHOLE_EFFECTS" = true ]; then') && whole['run'].include?('mode+=(--apply)')
production = JSON.parse(File.read('production.json'))
material_build = publisher_steps.find { |step| step['id'] == 'material_build' }.fetch('run')
raise 'native runtime must be prepared before the pinned renderer, with no container bootstrap' unless
  material_build.index('hosted-materials prepare-runtime') < material_build.index('docker run') &&
  material_build.include?('--env MATHESIS_LAYER_BIN --env MATHESIS_LAYER_NO_BUILD=1') &&
  material_build.include?('--env MATERIAL_TOOLCHAIN_IMAGE="$material_image"') &&
  material_build.include?('--mount "type=bind,src=$MATHESIS_LAYER_BIN,dst=$MATHESIS_LAYER_BIN,readonly"')
raise 'unaccepted whole-paper paid admission must remain disabled' unless
  production.fetch('whole_paper') == {'enabled' => false, 'new_admissions' => false, 'backend' => 'cma'}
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
  delivery_mint['with'] == token_inputs.merge('repositories' => 'production-state', 'permission-contents' => 'write') &&
  delivery.fetch('env')['PUBLISHER_TOKEN'] == '${{ steps.lean4human_app.outputs.token }}' &&
  source_env.all? { |key, value| delivery.fetch('env')[key] == value }
fresh_callers = {
  'curation_app' => ['Prepare the whole canonical queue and resume target operations',
                     {'permission-contents' => 'write', 'permission-pull-requests' => 'write'}],
  'reconcile_app' => ['Reconcile one exact-version material job', {'permission-contents' => 'write'}]
}
previous_caller_index = readback_index
fresh_callers.each do |id, (name, permissions)|
  mint_index = publisher_steps.index { |step| step['id'] == id }
  raise "#{id}: mint must follow the preceding long phase" unless mint_index && mint_index > previous_caller_index
  mint = publisher_steps.fetch(mint_index)
  caller = publisher_steps.fetch(mint_index + 1)
  raise "#{id}: fresh token must feed the immediate caller" unless caller['name'] == name &&
    caller.fetch('env')['PUBLISHER_TOKEN'] == "${{ steps.#{id}.outputs.token }}"
  raise "#{id}: mint must share the caller's dry-run and automation gates" unless mint['if'] == caller['if'] &&
    mint['if'].include?('!inputs.dry_run') && mint['if'].include?("vars.MATHESIS_MATERIALS_AUTOMATION == 'enabled'")
  raise "#{id}: App authority or revocation changed" unless
    mint['uses'] == 'actions/create-github-app-token@fee1f7d63c2ff003460e3d139729b119787bc349' &&
    mint['with'] == token_inputs.merge(permissions) && !mint['continue-on-error']
  previous_caller_index = mint_index + 1
end
publisher_steps.drop(readback_index + 1).each do |step|
  token = step.fetch('env', {}).fetch('PUBLISHER_TOKEN', '')
  raise 'upfront App token reused after public readback' if token.match?(/steps\.app(?:_no_issues)?\./)
end
workflows = [workflow, YAML.load_file('.github/workflows/native-controls.yml'), YAML.load_file('controls/collection-pages.yml')]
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
