# frozen_string_literal: true

# Compares the parse and serialize roundtrip of Nokogiri and the extension for every
# pair of HTML elements in a set of templates that exercise the tree builder's rules.
#
#   bundle exec ruby -Ilib script/compare_tag_pairs.rb

require 'loofah'
require 'zammad_html_sanitizer_rs'

TAGS = %w[
  a abbr acronym address applet area article aside audio b base basefont bdi bdo bgsound big blink blockquote body br
  button canvas caption center cite code col colgroup data datalist dd del details dfn dialog dir div dl dt em embed
  fieldset figcaption figure font footer form frame frameset h1 h2 h3 h4 h5 h6 head header hgroup hr html i iframe
  image img input ins isindex kbd keygen label legend li link listing main map mark marquee menu menuitem meta meter
  multicol nav nextid nobr noembed noframes noscript object ol optgroup option output p param picture plaintext pre
  progress q rb rp rt rtc ruby s samp script search section slot small source spacer span strike strong style sub
  summary sup table tbody td textarea tfoot th thead time title tr track tt u ul var video wbr xmp custom-x o:p
].freeze

TEMPLATES = [
  '<%<x>s><%<y>s>a</%<x>s>b</%<y>s>c',
  '<%<x>s>a<%<y>s>b<%<x>s>c<%<y>s>d',
  '<p><%<x>s><%<y>s>a<p>b',
  '<b><%<x>s>a<%<y>s>b</b>c</%<x>s>d',
  '<table><%<x>s><%<y>s>a</table>b',
  '<%<x>s><table><tr><%<y>s>a</table>b',
  '<li><%<x>s>a<li><%<y>s>b<dd>c<dt>d',
  '<%<x>s x=1 x=2 y>&amp;<%<y>s/>a</%<y>s></%<x>s>',
  "<%<x>s>\n\na</%<y>s>b<%<y>s>\nc",
  '<form><%<x>s><form><%<y>s></form>a',
  '<button><%<x>s><button><%<y>s>a',
  '<a><%<x>s><a><%<y>s><nobr><nobr>a',
  '<h1><%<x>s><h2><%<y>s>a</h3>b',
  '<option><%<x>s>a<option><%<y>s>b<optgroup>c',
  '<ruby><%<x>s>a<rt><%<y>s>b<rp>c',
].freeze

POLICY = %i[
  tags_remove_content tags_quote_content tags_allowlist attributes_allowlist_all css_background_functions
  classes_allowlist attributes_2_css allowed_api_paths remove_empty_nodes remove_empty_last_nodes
].to_h { |key| [key, []] }.merge(
  attributes_allowlist: {}, css_properties_allowlist: {}, css_values_blocklist: {}, linkable_url_schemes: %w[http]
).freeze

sanitizer = ZammadHtmlSanitizerRs::Sanitizer.new(POLICY)

same      = 0
declined  = Hash.new(0)
different = Hash.new { |hash, key| hash[key] = [] }

TEMPLATES.each do |template|
  TAGS.each do |x|
    TAGS.each do |y|
      html   = format(template, x: x, y: y)
      actual = sanitizer.stage('roundtrip', html, nil, false, false, '')

      if actual.is_a?(Symbol)
        declined[actual] += 1
        next
      end

      expected = Loofah.html5_fragment(html).to_html
      next same += 1 if actual == expected

      different[x] << [html, expected, actual]
      different[y] << [html, expected, actual]
    end
  end
end

puts "same #{same}, declined #{declined}, different #{different.values.sum(&:size) / 2}"
different.sort_by { |_, cases| -cases.size }.each do |tag, cases|
  puts format('%-12s %5d  e.g. %s', tag, cases.size, cases.first[0].inspect)
  puts "                    nokogiri: #{cases.first[1].inspect}"
  puts "                    native:   #{cases.first[2].inspect}"
end
