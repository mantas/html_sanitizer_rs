# zammad_html_sanitizer_rs

The strict and cleanup passes of [Zammad](https://github.com/zammad/zammad)'s
HTML sanitizer, for Ruby, with the work in Rust.

zammad_html_sanitizer_rs is a companion to Zammad's `HtmlSanitizer::Strict`
and `HtmlSanitizer::Cleanup`, not a sanitizer of its own design. It gives
the same output as the Ruby code, byte for byte, with one exception for
[repeated attributes](#repeated-attributes), and it declines the input for
which it cannot promise that, so that the application runs its Ruby
implementation for it. The allowlists stay with the application, which
hands them over as data.

## Status

Experimental: zammad_html_sanitizer_rs is at 1.0.0.alpha, a pre-release.

A version of this gem matches one state of Zammad's sanitizer. It was
compared with Zammad's `develop` branch at `004720d8d3` (2026-12-29),
running Nokogiri 1.19.8 and Loofah 2.25.3. A change to the Ruby scrubbers,
or to the way Nokogiri parses HTML, needs the same change here.

Zammad itself does not use the gem. The integration the comparison ran with
is described in [docs/development.md](docs/development.md).

## Why

The two passes are 13 and 18 times faster than the Ruby code:

| Step                      |    Ruby | zammad_html_sanitizer_rs | Factor |
| ------------------------- | ------: | -----------------------: | -----: |
| `HtmlSanitizer::Strict`   | 1100 ms |                    87 ms |  12.7x |
| `HtmlSanitizer::Cleanup`  |  626 ms |                    34 ms |  18.4x |
| `String#html2html_strict` | 1702 ms |                   213 ms |   8.0x |

Measured with [`script/benchmark.rb`](https://github.com/mantas/zammad_html_sanitizer_rs/blob/HEAD/script/benchmark.rb)
on 48 HTML mails of Zammad's test fixtures (530 kB) with Ruby 4.0.10 on
macOS x86_64. `html2html_strict` runs both passes and then regular
expressions in Ruby, which now make up most of its time.

## Installation

```ruby
gem 'zammad_html_sanitizer_rs', '1.0.0.alpha'
```

Requirements: Ruby 3.4 or later.

A release comes with precompiled gems for Linux (x86_64 and aarch64, glibc
and musl) and macOS (x86_64 and arm64), for Ruby 3.4 and 4.0, which need
nothing else. If you develop on one platform and deploy to another, add the
deployment platform to the lockfile so Bundler picks its precompiled gem:
`bundle lock --add-platform x86_64-linux`.

On any other platform or Ruby version the gem compiles from source when it
is installed, which needs a Rust toolchain, 1.85 or later.

## Usage

A `Sanitizer` is created from the policy and can be kept and shared:

```ruby
require 'zammad_html_sanitizer_rs'

sanitizer = ZammadHtmlSanitizerRs::Sanitizer.new(
  tags_remove_content:      %w[script style],
  tags_quote_content:       [],
  tags_allowlist:           %w[a b i p div span text br img],
  attributes_allowlist_all: %w[class title],
  attributes_allowlist:     { 'a' => %w[href rel target], 'img' => %w[src], 'span' => %w[style] },
  css_properties_allowlist: { 'span' => %w[color] },
  css_values_blocklist:     { 'span' => ['color:white'] },
  css_background_functions: %w[rgb],
  classes_allowlist:        %w[kept],
  attributes_2_css:         %w[width height],
  allowed_api_paths:        %w[api/v1/attachments/],
  linkable_url_schemes:     %w[http https],
  remove_empty_nodes:       %w[p div span],
  remove_empty_last_nodes:  %w[b i]
)
```

Every key is required. In Zammad the values come from the
`html_sanitizer_*` settings of the Rails configuration and from constants
of the scrubbers.

Two things stay in Ruby, and the extension calls them on the object it is
given as `hooks`. It asks once per distinct value in a run:

```ruby
class Hooks
  # Bytes that are not valid UTF-8 after URL decoding.
  def utf8_encode(string) = string.dup.force_encoding('utf-8').scrub('?')

  # The URLs of links and attributes after cleaning, which Zammad passes through `URI`.
  def sanitize_attachment_disposition(url) = url
end
```

The strict pass returns the HTML and whether remote content was removed:

```ruby
external           = false   # the HTML comes from outside, e.g. a mail
no_images          = false   # remove every `img` element
web_app_url_prefix = 'http://zammad.example.com/#'
timeout            = 20.0    # seconds, or nil
max_tree_depth     = Nokogiri::Gumbo::DEFAULT_MAX_TREE_DEPTH
max_attributes     = Nokogiri::Gumbo::DEFAULT_MAX_ATTRIBUTES

sanitizer.strict('<p onclick="x()" class="kept other">a<script>x()</script><u>b</u></p>',
                 Hooks.new, external, no_images, web_app_url_prefix, timeout,
                 max_tree_depth, max_attributes)
# => ["<p class=\"kept\">ab</p>", false]

sanitizer.strict('<img src="https://example.com/a.png">', Hooks.new, external, no_images,
                 web_app_url_prefix, timeout, max_tree_depth, max_attributes)
# => ["", true]
```

The cleanup pass returns the HTML:

```ruby
sanitizer.cleanup("<div><span>a</span>  b\n\n\n c<p></p></div>", Hooks.new, timeout,
                  max_tree_depth, max_attributes)
# => "<div>a b\n\nc</div>"
```

Both raise `Timeout::Error` once the timeout has passed, and whatever a
hook raises.

### Declined input

Instead of a result, both passes return a Symbol when they decline, and the
application then runs its Ruby implementation:

```ruby
result = sanitizer.strict(html, hooks, external, no_images, web_app_url_prefix, timeout,
                          max_tree_depth, max_attributes)
result = ruby_implementation(html) if result.is_a?(Symbol)
```

| Symbol                 | Input                                                                    |
| ---------------------- | ------------------------------------------------------------------------ |
| `:invalid_encoding`    | a string not tagged as UTF-8, or not valid UTF-8                         |
| `:foreign_content`     | SVG or MathML                                                            |
| `:template`            | `template` elements                                                      |
| `:unsupported_element` | `select`, `main`, `isindex`: the two parsers build different trees       |
| `:too_deep`            | close to Nokogiri's tree depth limit, which the Ruby code handles itself |
| `:too_many_attributes` | close to Nokogiri's attribute limit                                        |
| `:parser_state`        | a tree the port does not expect                                          |

Declining costs one parse of the input, about 2 ms for a mail of 24 kB.

### Repeated attributes

Of several attributes with the same name the HTML standard keeps the first
and drops the others, and so does the extension. Nokogiri up to 1.20.0 keeps
a part of them on an element with 16 attributes and more, which is
[fixed](https://github.com/sparklemotion/nokogiri/pull/3524) but not
released yet. For such an element the output differs from the Ruby code's:

```ruby
many = (1..16).map { |i| "a#{i}" }.join(' ')
html = "<p #{many} a-long-name=1 a-long-name=2>"

Loofah.html5_fragment(html).to_html
# => <p a1="" … a16="" a-long-name="1" a-long-name="2"></p>

sanitizer.stage('roundtrip', html, hooks, false, false, '')
# => <p a1="" … a16="" a-long-name="1"></p>
```

### The URL pattern

Zammad finds URLs in text with a regular expression that Ruby generates
(`URI::RFC2396_PARSER.make_regexp`). The extension carries a translation of
it, and `ZammadHtmlSanitizerRs::LINKABLE_URL_RUBY_SOURCE` holds the source it was
translated from, which is the one of `uri` 1.1.4. Compare it before using
the extension, since another version of the `uri` gem may generate another
expression (1.1.2 does):

```ruby
URI::RFC2396_PARSER.make_regexp(%w[SCHEME]).source == ZammadHtmlSanitizerRs::LINKABLE_URL_RUBY_SOURCE
```

## Good to know

- The extension holds the global VM lock while it runs. Other threads wait,
  as they do during a Nokogiri parse.
- The timeout is checked inside the extension. A `Timeout.timeout` block
  around the call cannot interrupt it.
- `Sanitizer#stage(name, html, hooks, external, no_images, web_app_url_prefix)`
  runs a single step. It exists to compare a step with its Ruby
  counterpart.

## Development

[docs/development.md](docs/development.md) covers the layout, building,
the comparison with the Ruby implementation and releasing.

## License

AGPL-3.0-only, like Zammad. See [`LICENSE`](LICENSE) and
[`NOTICE`](NOTICE).
