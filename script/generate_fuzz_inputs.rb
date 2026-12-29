# frozen_string_literal: true

# Generates inputs for script/differential.rb: random HTML built from a vocabulary of the
# tags, attributes, URLs and CSS the sanitizer has rules for, and mutations of seed files.
#
#   ruby script/generate_fuzz_inputs.rb OUTPUT_DIR COUNT SEED [SEED_DIR...]

require 'fileutils'

output, count, seed, *seed_dirs = ARGV
random = Random.new(seed.to_i)
FileUtils.mkdir_p(output)

seeds = seed_dirs.flat_map { |dir| Dir[File.join(dir, '*.html')].sort }.map { |file| File.read(file) }.select { |html| html.bytesize < 20_000 }

TAGS = %w[
  a abbr address article aside b bdi bdo big blockquote body br button caption center cite code col colgroup dd del
  details dfn dir div dl dt em fieldset figcaption figure font footer form h1 h2 h3 h4 h5 h6 head header hr html i
  iframe img input ins kbd label legend li link main map mark meta nav noscript object ol optgroup option p pre q s
  samp script section small span strike strong style sub summary sup table tbody td text textarea tfoot th thead
  time title tr tt u ul var wbr xml custom-tag o:p abc
].freeze

ATTRIBUTES = %w[
  href src srcset style class id title alt width height align bgcolor border cellpadding cellspacing colspan rowspan
  target rel name type value lang dir data-x onclick background cid face size color valign nowrap start
].freeze

URLS = [
  'http://example.com', 'https://example.com/path?a=1&b=2#frag', 'HTTP://EXAMPLE.COM:80/', 'www.example.com', 'example.com/x',
  'mailto:someone@example.com', 'javascript:alert(1)', 'jav&#x09;ascript:alert(1)', 'JaVaScRiPt:alert(1)', 'data:image/png;base64,AAAA',
  'cid:image001@example', '/api/v1/ticket_attachment/1/2/3', '/api/v1/attachments/1', '/api/v1/signout', 'api/v1/users', '#anchor', '//example.com/x.png',
  'tel:+4930123456', 'ftp://ftp.example.com/a.txt', 'file:/etc/passwd', 'https://ex%61mple.com/%E4%F6%FC', 'https://example.com/?no={ticket.number}',
  'http://zammad.example.com/#ticket/zoom/1', 'https://exämple.com/ü', 'vbscript:x', 'http://[::1]:3000/', 'http://user:pass@example.com/', 'http://@example.com/',
  ' https://example.com ', "https://exam\nple.com", 'https://example.com/a b', 'x-custom:abc', 'https://example.com/../api/v1/x', '/./api/v1/attachments/../users',
  'https://example.com/?disposition=inline', '/api/v1/ticket_attachment/1/2/3?disposition=inline&x=1', 'ws://example.com', 'ldap://example.com', '%6Aavascript:alert(1)',
  'https://example.com/a.png 1x, https://example.com/b.png 2x', '/a.png 100w,/b.png 200w', 'mailto:', 'http:', 'https:/x', 'h', ''
].freeze

STYLES = [
  'color:red', 'color: white', 'COLOR:RED;', 'font-size:12px;font-family:Arial, "Helvetica Neue"', 'background:url(http://example.com/x.png)',
  'background-image: url("cid:1")', 'background:u\\72l(/api/v1/signout)', 'background: rgb(1,2,3)', 'width:100%;height:20px', 'display:none',
  'position:absolute;top:0', 'background:linear-gradient(red, blue)', 'background-image:image-set("a.png" 1x)', 'background: cross-fade(url(a.png), url(b.png))',
  'background:expreßion(alert(1))', 'width:expression(alert(1))', 'margin:0 /* x */ auto', 'color:red;;;', ';', ':', 'a:b:c', 'color', 'font:12px/1.5 serif',
  "color:\u00A0red", 'border:1px solid #ccc;padding:0', 'text-align:center', 'background:url( "data:image/png;base64,AAAA" )', 'background:URL(//example.com/a)',
  'list-style-image:url(javascript:alert(1))', 'content:"\\0041"', 'background:image(ltr "a.png")', 'max-width:100%;vertical-align:top', 'white-space:pre'
].freeze

TEXTS = [
  'Hello', ' ', "\n", "\r\n", "\t", '  two  spaces  ', "\u00A0", "\u2003", "\u200B", "\uFEFF", "\u0000", '&amp;', '&nbsp;', '&lt;b&gt;', '&#x3C;', '&notanentity;', '&',
  '<', '>', '"', "'", 'Visit https://zammad.org today', 'see www.example.com.', 'mail someone@example.com', 'http://a.b/c http://a.b/c', 'ünïcödé ΑΣ İ ß ﬆ', '😀',
  '-- ', 'On Mon wrote:', '(https://example.com/x)', '[http://example.com]', 'http://example.com/a,b;c!', 'x: http://exämple.com/ü?q=ß', '<!-- comment -->',
  '<!--[if mso]>x<![endif]-->', '<![CDATA[x]]>', '<?xml version="1.0"?>', '<!DOCTYPE html>', '</p>', '</div>', '</b>', '</table>', '</a>', '<br/>', '</br>',
  'tel:+49 30 123', 'ftp://x.y/z', 'https://example.com/' + ('a' * 60), 'HTTPS://EXAMPLE.COM', 'h ttp://x', 'https://', 'file:///a/b'
].freeze

CLASSES = ['js-signatureMarker', 'yahoo_quoted', 'zammad-table', 'MsoNormal', 'a b', ' x  js-signatureMarker ', ''].freeze
VALUES  = ['1', '100', '100%', '50px', 'auto', '', ' ', '0', 'center', '#fff', '_blank', 'nofollow', 'x y', "a\tb", '"', '<>', '&amp;'].freeze

def attribute(random)
  name  = ATTRIBUTES.sample(random: random)
  value = case name
          when 'href', 'src', 'srcset', 'background', 'cid' then URLS.sample(random: random)
          when 'style' then Array.new(random.rand(1..3)) { STYLES.sample(random: random) }.join(%w[; ;\  \ ;\ ].sample(random: random))
          when 'class' then CLASSES.sample(random: random)
          else VALUES.sample(random: random)
          end
  name = name.upcase if random.rand(12).zero?

  case random.rand(10)
  when 0 then name
  when 1 then "#{name}=#{value.delete(" \n\t>\"'")}"
  when 2 then "#{name}='#{value.delete("'")}'"
  else %(#{name}="#{value.gsub('"', '&quot;')}")
  end
end

def element(random, depth)
  tag        = TAGS.sample(random: random)
  attributes = Array.new([random.rand(5) - 1, 0].max) { attribute(random) }.join(' ')
  open       = attributes.empty? ? "<#{tag}>" : "<#{tag} #{attributes}>"
  children   = depth > 5 ? TEXTS.sample(random: random) : Array.new(random.rand(4)) { node(random, depth + 1) }.join

  case random.rand(14)
  when 0 then "#{open}#{children}"
  when 1 then "#{children}</#{tag}>"
  else "#{open}#{children}</#{tag}>"
  end
end

def node(random, depth)
  random.rand(5) < 2 ? TEXTS.sample(random: random) : element(random, depth)
end

def mutate(html, random)
  html = html.dup
  random.rand(1..4).times do
    position = random.rand(html.size + 1)
    case random.rand(7)
    when 0 then html.insert(position, node(random, 3))
    when 1 then html.insert(position, TEXTS.sample(random: random))
    when 2 then html.slice!(position, random.rand(1..30))
    when 3 then html.insert(position, html[random.rand(html.size + 1), random.rand(1..80)].to_s)
    when 4 then html.insert(position, " #{attribute(random)} ")
    when 5 then html.insert(position, URLS.sample(random: random))
    when 6 then html.insert(position, %w[< > " ' = / & ; : \\ ( )].sample(random: random))
    end
  end
  html
end

count.to_i.times do |index|
  html = if seeds.any? && random.rand(3).zero?
           mutate(seeds.sample(random: random), random)
         else
           Array.new(random.rand(1..6)) { node(random, 0) }.join
         end

  File.write(File.join(output, format('%06d.html', index)), html.scrub)
end
