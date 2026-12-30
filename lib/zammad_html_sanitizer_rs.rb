# frozen_string_literal: true

require_relative 'zammad_html_sanitizer_rs/version'

# A precompiled gem carries one build of the extension per Ruby version.
begin
  RUBY_VERSION =~ /(\d+\.\d+)/
  require_relative "zammad_html_sanitizer_rs/#{Regexp.last_match(1)}/zammad_html_sanitizer_rs"
rescue LoadError
  require_relative 'zammad_html_sanitizer_rs/zammad_html_sanitizer_rs'
end
