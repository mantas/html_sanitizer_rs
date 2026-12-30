# frozen_string_literal: true

# Shrinks an input whose parse and serialize roundtrip differs between Nokogiri and
# the extension to a small one that still differs.
#
#   bundle exec ruby -Ilib script/minimize_roundtrip.rb FILE...

require 'loofah'
require 'zammad_html_sanitizer_rs'

POLICY = %i[
  tags_remove_content tags_quote_content tags_allowlist attributes_allowlist_all css_background_functions
  classes_allowlist attributes_2_css allowed_api_paths remove_empty_nodes remove_empty_last_nodes
].to_h { |key| [key, []] }.merge(
  attributes_allowlist: {}, css_properties_allowlist: {}, css_values_blocklist: {}, linkable_url_schemes: %w[http]
).freeze

SANITIZER = ZammadHtmlSanitizerRs::Sanitizer.new(POLICY)

def differs?(html)
  expected = begin
    Loofah.html5_fragment(html).to_html
  rescue ArgumentError
    return false
  end
  actual = SANITIZER.stage('roundtrip', html, nil, false, false, '')

  !actual.is_a?(Symbol) && actual != expected
end

def minimize(html)
  chunk = html.size / 2
  while chunk >= 1
    position = 0
    while position < html.size
      candidate = html[0, position] + html[(position + chunk)..].to_s
      if candidate != html && differs?(candidate)
        html = candidate
      else
        position += chunk
      end
    end
    chunk /= 2
  end
  html
end

ARGV.each do |file|
  html = File.read(file)
  next puts("#{file}: no difference") if !differs?(html)

  small = minimize(html)
  puts file
  puts "  input:    #{small.inspect}"
  puts "  nokogiri: #{Loofah.html5_fragment(small).to_html.inspect}"
  puts "  native:   #{SANITIZER.stage('roundtrip', small, nil, false, false, '').inspect}"
end
