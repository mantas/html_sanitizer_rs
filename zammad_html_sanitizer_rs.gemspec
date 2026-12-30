# frozen_string_literal: true

require_relative 'lib/zammad_html_sanitizer_rs/version'

Gem::Specification.new do |spec|
  spec.name    = 'zammad_html_sanitizer_rs'
  spec.version = ZammadHtmlSanitizerRs::VERSION
  spec.authors = ['Mantas Masalskis']

  spec.summary     = "Zammad's HTML sanitizer passes as a Rust extension."
  spec.description = <<~DESCRIPTION
    The strict and cleanup passes of Zammad's HTML sanitizer, ported to Rust.
    The policy stays with the application, which hands it over as data, and
    keeps its Ruby implementation for the input this gem declines.
  DESCRIPTION
  spec.homepage = 'https://github.com/mantas/zammad_html_sanitizer_rs'
  spec.license  = 'AGPL-3.0-only'

  spec.required_ruby_version = '>= 3.4'

  spec.files = Dir[
    'lib/**/*.rb',
    'ext/**/*.{rb,rs,toml}',
    'crates/html_sanitizer/src/**/*.{rs,txt}',
    'crates/html_sanitizer/Cargo.toml',
    'Cargo.toml',
    'Cargo.lock',
    'docs/*.md',
    'CHANGELOG.md',
    'LICENSE',
    'NOTICE',
    'README.md'
  ]
  spec.require_paths = ['lib']
  spec.extensions    = ['ext/zammad_html_sanitizer_rs/extconf.rb']

  spec.add_dependency 'rb_sys', '~> 0.9'

  spec.metadata['source_code_uri']       = spec.homepage
  spec.metadata['changelog_uri']         = "#{spec.homepage}/blob/HEAD/CHANGELOG.md"
  spec.metadata['bug_tracker_uri']       = "#{spec.homepage}/issues"
  spec.metadata['rubygems_mfa_required'] = 'true'
end
