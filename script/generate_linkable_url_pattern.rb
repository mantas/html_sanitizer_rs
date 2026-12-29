# frozen_string_literal: true

# Derives the pattern of the `regex` crate from Ruby's
# `URI::RFC2396_PARSER.make_regexp`, and stores both next to the crate sources:
#
#   ruby script/generate_linkable_url_pattern.rb
#
# The Ruby source is kept so that an application can tell whether its `uri`
# gem still builds the regular expression the pattern was derived from.

require 'uri'

target = File.expand_path('../crates/html_sanitizer/src', __dir__)
source = URI::RFC2396_PARSER.make_regexp(%w[SCHEME]).source

pattern = source.gsub(%r{\(\?#[^)]*\)}, '').gsub(%r{\s+}, '')

prefix = '(?=(?i:SCHEME):)([a-zA-Z][\-+.a-zA-Z\d]*):'
raise 'unexpected scheme part' if !pattern.start_with?(prefix)

pattern = "({SCHEMES}):#{pattern.delete_prefix(prefix)}"

# The alternative before `(?!//)` matches whenever `//` is there, and nothing after
# it is mandatory, so the lookahead never decides a match.
raise 'unexpected lookahead' if pattern.scan('(?!//)').size != 1

pattern = pattern.sub('(?!//)', '')
raise 'lookaround left' if pattern.match?(%r{\(\?[=!<]})

# Ruby's \d and \h are ASCII only, unlike the crate's.
in_class = false
escaped  = false
result   = +''
pattern.each_char do |char|
  if escaped
    escaped = false
    result << case char
              when 'd' then in_class ? '0-9' : '[0-9]'
              when 'h' then in_class ? '0-9a-fA-F' : '[0-9a-fA-F]'
              else "\\#{char}"
              end
    next
  end

  case char
  when '\\' then escaped = true
  when '['
    in_class = true
    result << char
  when ']'
    in_class = false
    result << char
  else
    result << char
  end
end

File.write(File.join(target, 'linkable_url_ruby_source.txt'), source)
File.write(File.join(target, 'linkable_url_pattern.txt'), result)
puts result
