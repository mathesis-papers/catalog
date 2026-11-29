#!/usr/bin/env ruby
# Fallback when actionlint is unavailable: parse YAML, validate controls and bash -n each run block.
require 'yaml'
require 'tempfile'
require 'open3'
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
puts 'Workflow YAML, triggers, permissions, action pins and every shell block/script passed.'
