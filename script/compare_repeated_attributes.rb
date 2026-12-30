# frozen_string_literal: true

# Compares the parse and serialize roundtrip of Nokogiri and the extension for start
# tags with many attributes, some of them repeated. Nokogiri keeps a part of the
# repeated ones from 16 attributes on. The extension keeps the first only, as the
# HTML standard has it, so the others are taken out of what Nokogiri parsed.
#
#   bundle exec ruby -Ilib script/compare_repeated_attributes.rb [COUNT] [SEED]
#
# With OUTPUT=dir the inputs are written there as well, for script/differential.rb.

require 'fileutils'
require 'loofah'
require 'zammad_html_sanitizer_rs'

COUNT = Integer(ARGV.fetch(0, 20_000))
SEED  = Integer(ARGV.fetch(1, 1))

POLICY = %i[
  tags_remove_content tags_quote_content tags_allowlist attributes_allowlist_all css_background_functions
  classes_allowlist attributes_2_css allowed_api_paths remove_empty_nodes remove_empty_last_nodes
].to_h { |key| [key, []] }.merge(
  attributes_allowlist: {}, css_properties_allowlist: {}, css_values_blocklist: {}, linkable_url_schemes: %w[http]
).freeze

KNOWN_NAMES = %w[
  href src style class title width height datetime hreflang colwidth sortable reversed translate cellpadding
  cellspacing data-signature data-signature-id data-signature-placeholder data-mention-user-id data-target-id
  onmouseover formaction background xlink:href
].freeze
NAME_CHARACTERS = [*'a'..'z', *'0'..'9', '-', '_', ':', 'A', 'Z', 'é', 'ß', '=', '"', "'", '<'].freeze
VALUES          = ['', '1', 'a b', '&amp;', '&lt', 'x/', '>', '"', "'", 'é', '=', 'a=b', "\n", '/'].freeze
BEFORE          = ['', 'text ', '&am', '</>', '<<', '<!-- c -->', '<b>', "a\r\n", '< ', '</p>', '<3'].freeze
ELEMENTS        = %w[p div span td b a img table input custom-x].freeze

random = Random.new(SEED)

random_name = lambda do
  next KNOWN_NAMES.sample(random: random) if random.rand < 0.2

  length = [1, 3, 6, 7, 7, 8, 8, 8, 8, 9, 9, 10, 12, 15, 16, 17, 24, 40].sample(random: random)
  name   = Array.new(length) { NAME_CHARACTERS[random.rand < 0.9 ? random.rand(38) : random.rand(NAME_CHARACTERS.size)] }.join
  name.sub(%r{\A[="'<]}, 'a')
end

attribute = lambda do |name|
  value = VALUES.sample(random: random)

  case random.rand(6)
  when 0 then name
  when 1 then value.match?(%r{[\s>"'=`<]}) || value.empty? ? %(#{name}="#{value.delete('"')}") : "#{name}=#{value}"
  when 2 then %(#{name}='#{value.delete("'")}')
  when 3 then %(#{name} = "#{value.delete('"')}")
  else        %(#{name}="#{value.delete('"')}")
  end
end

tag = lambda do
  names = Array.new(random.rand(10..44)) { random_name.call }.uniq
  list  = []
  names.each do |name|
    list << name
    # Repeated right away, later, and more than once.
    list << list.sample(random: random) while random.rand < 0.12
  end
  list << names.sample(random: random) while random.rand < 0.5

  separator = -> { [' ', ' ', ' ', "\n", '  ', ' / ', "\t"].sample(random: random) }
  element   = ELEMENTS.sample(random: random)
  source    = "<#{element}#{separator.call}#{list.map { |name| attribute.call(name) + separator.call }.join}#{'/' if random.rand < 0.1}>"

  element == 'td' ? "<table><tr>#{source}x</table>" : "#{source}x"
end

def without_repeated_attributes(fragment)
  fragment.traverse do |node|
    next if !node.element?

    names = []
    node.attribute_nodes.each { |attribute| names.include?(attribute.name) ? attribute.unlink : names << attribute.name }
  end

  fragment
end

sanitizer = ZammadHtmlSanitizerRs::Sanitizer.new(POLICY)

same      = 0
declined  = Hash.new(0)
different = []

output = ENV['OUTPUT']
FileUtils.mkdir_p(output) if output

COUNT.times do |index|
  html   = "#{BEFORE.sample(random: random)}#{tag.call}#{tag.call if random.rand < 0.3}"
  File.write(File.join(output, format('%06d.html', index)), html) if output
  actual = sanitizer.stage('roundtrip', html, nil, false, false, '')

  if actual.is_a?(Symbol)
    declined[actual] += 1
    next
  end

  expected = without_repeated_attributes(Loofah.html5_fragment(html)).to_html
  next same += 1 if actual == expected

  different << [html, expected, actual]
end

puts "same #{same}, declined #{declined}, different #{different.size}"
different.first(5).each do |html, expected, actual|
  puts "  input:    #{html.inspect}"
  puts "  nokogiri: #{expected.inspect}"
  puts "  native:   #{actual.inspect}"
end
exit(different.empty? ? 0 : 1)
