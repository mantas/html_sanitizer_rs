# frozen_string_literal: true

require 'bundler/gem_tasks'
require 'rb_sys/extensiontask'
require 'rspec/core/rake_task'

GEMSPEC = Gem::Specification.load('zammad_html_sanitizer_rs.gemspec')

RbSys::ExtensionTask.new('zammad_html_sanitizer_rs', GEMSPEC) do |ext|
  ext.lib_dir = 'lib/zammad_html_sanitizer_rs'
end

# rake-compiler only watches ext/zammad_html_sanitizer_rs; the crate the
# extension is built on lives in crates/html_sanitizer, so its sources have to
# trigger a rebuild as well.
crate_sources = FileList['crates/html_sanitizer/src/**/*', 'crates/html_sanitizer/Cargo.toml', 'Cargo.lock']
Rake::Task.tasks.each do |task|
  task.enhance(crate_sources) if task.is_a?(Rake::FileTask) && task.name.match?(%r{zammad_html_sanitizer_rs\.(bundle|so|dll)\z})
end

RSpec::Core::RakeTask.new(:spec)

task default: %i[compile spec]
