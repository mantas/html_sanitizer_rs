# frozen_string_literal: true

# Compares the extension with Zammad's Ruby sanitizer, input by input. Run with the
# Rails runner of a Zammad checkout that has the native integration:
#
#   bundle exec rails runner script/differential.rb CORPUS_DIR [CORPUS_DIR...]
#
# Nokogiri keeps a part of the repeated attributes of an element with 16 and more,
# the extension the first only. A check is left out if the Ruby side parsed such an
# element on its way.
#
# Environment:
#   STAGES=1    also compare the single steps (helps to locate a difference)
#   VERBOSE=1   print every difference in full
#   LIMIT=n     stop after n differing inputs

require 'json'

$stdout.sync = true

abort 'zammad_html_sanitizer_rs is not available in this checkout' if !HtmlSanitizer::Native::AVAILABLE

inputs = ARGV.flat_map { |dir| Dir[File.join(dir, '*.html')].sort }.map { |file| [file, File.read(file)] }
inputs = inputs.uniq { |_, html| html }

sanitizer = HtmlSanitizer::Native.sanitizer
hooks     = HtmlSanitizer::Native::Hooks
limits    = HtmlSanitizer::Native.limits
prefix    = "#{Setting.get('http_type')}://#{Setting.get('fqdn')}/#".downcase

# Without a deadline a run that never settles would hang the comparison.
native_timeout = 20.0

def reference
  HtmlSanitizer::Native.enabled = false
  yield
rescue => e
  "RAISED #{e.class}: #{e.message}"
ensure
  HtmlSanitizer::Native.enabled = true
end

def extension
  yield
rescue => e
  "RAISED #{e.class}: #{e.message}"
end

def scrubbed(html, *scrubbers)
  ScrubHtml.new(html, scrubbers).scrub!.to_html
end

checks = {
  'strict'          => lambda { |html|
    [reference { s = HtmlSanitizer::Strict.new; [s.sanitize(html, timeout: false), s.remote_content_removed] },
     extension { sanitizer.strict(html, hooks.new, false, false, prefix, native_timeout, *limits) }]
  },
  'strict external' => lambda { |html|
    [reference { s = HtmlSanitizer::Strict.new; [s.sanitize(html, external: true, timeout: false), s.remote_content_removed] },
     extension { sanitizer.strict(html, hooks.new, true, false, prefix, native_timeout, *limits) }]
  },
  'strict no_images' => lambda { |html|
    [reference { s = HtmlSanitizer::Strict.new(no_images: true); [s.sanitize(html, timeout: false), s.remote_content_removed] },
     extension { sanitizer.strict(html, hooks.new, false, true, prefix, native_timeout, *limits) }]
  },
  'cleanup'         => lambda { |html|
    [reference { HtmlSanitizer::Cleanup.new.sanitize(html, timeout: false) },
     extension { sanitizer.cleanup(html, hooks.new, native_timeout, *limits) }]
  },
}

if ENV['STAGES']
  stage = ->(name, html, external = false) { extension { sanitizer.stage(name, html, hooks.new, external, false, prefix) } }

  checks = {
    'roundtrip'              => ->(html) { [reference { Loofah.html5_fragment(html).to_html }, stage.call('roundtrip', html)] },
    'tag_remove'             => lambda { |html|
      [reference { scrubbed(html, HtmlSanitizer::Scrubber::TagRemove.new, HtmlSanitizer::Scrubber::QuoteContent.new) }, stage.call('tag_remove', html)]
    },
    'wipe'                   => ->(html) { [reference { scrubbed(html, HtmlSanitizer::Scrubber::Wipe.new) }, stage.call('wipe', html)] },
    'link'                   => lambda { |html|
      [reference { scrubbed(html, HtmlSanitizer::Scrubber::Link.new(web_app_url_prefix: prefix, external: false)) }, stage.call('link', html)]
    },
    'link external'          => lambda { |html|
      [reference { scrubbed(html, HtmlSanitizer::Scrubber::Link.new(web_app_url_prefix: prefix, external: true)) }, stage.call('link', html, true)]
    },
    'remove_last_empty_node' => lambda { |html|
      [reference { scrubbed(html, HtmlSanitizer::Scrubber::RemoveLastEmptyNode.new) }, stage.call('remove_last_empty_node', html)]
    },
    'cleanup_scrub'          => ->(html) { [reference { scrubbed(html, HtmlSanitizer::Scrubber::Cleanup.new) }, stage.call('cleanup_scrub', html)] },
    'clean_string'           => ->(html) { [reference { HtmlSanitizer::Cleanup.new.send(:clean_string, html) }, stage.call('clean_string', html)] },
  }.merge(checks)
end

module RepeatedAttributes
  class << self
    attr_accessor :kept
  end

  def html5_fragment(...)
    super.tap do |fragment|
      RepeatedAttributes.kept ||= fragment.xpath('.//*').any? do |node|
        names = node.attribute_nodes.map(&:name)
        names.uniq.size != names.size
      end
    end
  end
end
Loofah.singleton_class.prepend(RepeatedAttributes)

def first_difference(expected, actual)
  expected = expected.inspect if !expected.is_a?(String)
  actual   = actual.inspect if !actual.is_a?(String)
  index    = (0...[expected.size, actual.size].max).find { |i| expected[i] != actual[i] } || 0
  from     = [index - 60, 0].max

  "at #{index}:\n      ruby:   #{expected[from, 160].inspect}\n      native: #{actual[from, 160].inspect}"
end

counts    = Hash.new(0)
fallbacks = Hash.new(0)
differing = 0
left_out  = Hash.new(0)
limit     = ENV['LIMIT']&.to_i

inputs.each do |file, html|
  failed = false
  warn file if ENV['TRACE']

  checks.each do |name, check|
    warn "  #{name}" if ENV['TRACE']
    RepeatedAttributes.kept = false
    expected, actual = check.call(html)
    next left_out[name] += 1 if RepeatedAttributes.kept

    if actual.is_a?(Symbol)
      fallbacks[[name, actual]] += 1
      next
    end

    counts[[name, expected == actual]] += 1
    next if expected == actual

    failed = true
    puts "DIFF #{name}: #{file} (#{html.bytesize} bytes)"
    puts "      #{first_difference(expected, actual)}"
    puts "      input: #{html.inspect}" if ENV['VERBOSE'] || html.bytesize < 300
  end

  differing += 1 if failed
  break if limit && differing >= limit
end

puts
checks.each_key do |name|
  declined = fallbacks.select { |(check, _), _| check == name }.map { |(_, reason), count| "#{reason} #{count}" }.join(', ')
  puts format('%-24s same %5d  different %5d  left out %5d  declined: %s', name, counts[[name, true]], counts[[name, false]], left_out[name], declined.presence || '-')
end
puts "#{inputs.size} inputs, #{differing} with differences"
exit(differing.zero? ? 0 : 1)
