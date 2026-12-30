# Development

This repository holds two things:

- **`crates/html_sanitizer`**, a port to Rust of the strict and cleanup
  passes of Zammad's HTML sanitizer, built on `html5ever` and `regex`. It
  has no Ruby dependency and its own tests.
- **`zammad_html_sanitizer_rs`**, a Ruby gem exposing the crate through a
  `magnus` extension in `ext/zammad_html_sanitizer_rs`.

## Building and testing

Requirements: Rust 1.85+, Ruby 3.4+, `bundle install`.

```sh
cargo test                                  # the Rust crate; needs no Ruby
bundle exec rake compile                    # build the extension into lib/zammad_html_sanitizer_rs/
bundle exec rspec                           # the gem's specs against the extension
bundle exec rake                            # both of the above
gem build zammad_html_sanitizer_rs.gemspec  # package; installs compile from source via rb_sys
```

`cargo test` and `cargo build` cover `crates/html_sanitizer` only, the
workspace's default member. `cargo clippy -p zammad_html_sanitizer_rs` checks
the extension and needs a Ruby that `rb-sys` can find. The extension itself
links only through `rake compile`.

## Layout

```
Cargo.toml                     Cargo workspace: crates/html_sanitizer and ext/zammad_html_sanitizer_rs
crates/html_sanitizer/         the pure-Rust crate (library, tests)
ext/zammad_html_sanitizer_rs/  the magnus extension (Cargo.toml, extconf.rb, src/lib.rs)
lib/                           version, extension loader, compiled extension
spec/                          the gem's specs
script/                        comparison and benchmark tools
docs/                          this file
.github/workflows/             CI, and the release build of the precompiled gems
```

## How the port stays the same as the Ruby code

- **The Ruby implementation is the reference.** The crate reproduces what
  Nokogiri's HTML5 parser (Gumbo), Loofah and Zammad's scrubbers do,
  including their quirks: the order in which Loofah walks the tree, text
  nodes that libxml2 leaves unmerged, Zammad's own `String#strip`, the case
  folding and the character classes of Ruby's regular expressions.
- **Decline instead of guess.** Where `html5ever` builds another tree than
  Gumbo, or where Nokogiri raises and the Ruby code rescues, the crate
  returns a `Fallback` and does nothing. The README lists the reasons.
- **Repeated attributes follow the standard.** The first of several
  attributes with the same name is kept, as `html5ever` does it. Nokogiri up
  to 1.20.0 keeps a part of the others on an element with 16 attributes and
  more, which its development branch has fixed. This is the one place where
  the output differs from the Ruby code's on purpose: `differential.rb`
  leaves a check out if the Ruby side parsed such an element, and
  `compare_repeated_attributes.rb` takes the repeated attributes out of what
  Nokogiri parsed. Both can go once the fix is released.
- **The policy is data.** Allowlists, CSS rules, URL schemes and API paths
  come from the application when a `Sanitizer` is created.
- **Ruby-only behaviour stays in Ruby.** Two hooks are called back and
  memoized per run: `utf8_encode` and `sanitize_attachment_disposition`.
- **The URL pattern is generated.** `script/generate_linkable_url_pattern.rb`
  translates the regular expression of Ruby's `uri` gem (1.1.4 at the
  moment) for the `regex` crate and stores both next to the crate's sources.
  Run it with the `uri` version of the application the release is meant for. The extension exposes
  the Ruby source as `LINKABLE_URL_RUBY_SOURCE` for the application to
  compare.

## The integration in Zammad

Zammad does not ship an integration. The comparison ran with one of about
80 lines, a module `HtmlSanitizer::Native` in `lib/html_sanitizer/native.rb`
that

- requires the gem, and counts it as available only if the URL pattern
  matches the one of the running Ruby,
- builds the policy from the `html_sanitizer_*` settings of the Rails
  configuration and the constants of the scrubbers, and keeps one
  `Sanitizer` per policy,
- provides the hooks through `HtmlSanitizer::Scrubber::Base` and
  `TextEncoding.utf8_encode`,
- passes Nokogiri's limits (`Nokogiri::Gumbo::DEFAULT_MAX_TREE_DEPTH` and
  `DEFAULT_MAX_ATTRIBUTES`), and
- returns `nil` when the extension declines, so that
  `HtmlSanitizer::Strict` and `HtmlSanitizer::Cleanup` go on with their
  Ruby code.

The scripts below use `HtmlSanitizer::Native.sanitizer`, `.limits`,
`.enabled` and `Native::Hooks` of that module.

## Comparing with the Ruby implementation

The scripts run with the Rails runner of a Zammad checkout that has the
integration and this gem in its bundle:

```sh
# inputs: HTML of the mail fixtures, string literals of the specs, generated ones
bundle exec rails runner script/collect_corpus.rb tmp/corpus
ruby script/collect_spec_strings.rb ZAMMAD_DIR tmp/spec_strings
ruby script/generate_fuzz_inputs.rb tmp/fuzz/1 3000 1 tmp/corpus tmp/spec_strings

# every input through both implementations; STAGES=1 compares the single steps too
STAGES=1 bundle exec rails runner script/differential.rb tmp/corpus tmp/spec_strings tmp/fuzz/1

# the parsers alone, on every pair of HTML elements, and on tags with many attributes
bundle exec ruby -Ilib script/compare_tag_pairs.rb
bundle exec ruby -Ilib script/compare_repeated_attributes.rb 50000 1
bundle exec ruby -Ilib script/minimize_roundtrip.rb FILE   # shrinks a differing input

bundle exec rails runner script/benchmark.rb tmp/corpus
```

`differential.rb` reads `VERBOSE=1` (print every difference in full),
`LIMIT=n` (stop after n differing inputs) and `TRACE=1` as well. The two
parser scripts need Nokogiri, so they run from a bundle that has it, such
as Zammad's, with this repository's `lib` on the load path.

Results of 2026-12-29, on macOS x86_64 with Ruby 4.0.10, Nokogiri 1.19.8,
Loofah 2.25.3 and Zammad's `develop` branch at `004720d8d3`:

- 49 HTML mails of the fixtures, 748 strings of the sanitizer specs and
  17 986 generated inputs: no difference in `strict` (three sets of
  options) and `cleanup`. The extension declined about 7 % of the generated
  inputs and one of the mails (nested too deeply).
- 294 270 combinations of element pairs: no difference in parsing and
  serializing.
- 150 000 start tags with 10 to 60 attributes, repeated ones among them: no
  difference in parsing and serializing, once the repeated attributes that
  Nokogiri keeps are taken out. Of 7 000 more, about half went through
  `strict` and `cleanup` without a difference, and the other half was left
  out for such attributes.
- Zammad's sanitizer specs pass with the extension in use.

## Releasing

The `Release` workflow (`.github/workflows/release.yml`) builds the source
gem and one precompiled gem per platform, each carrying a build of the
extension for every Ruby version in the workflow's `RUBY_VERSIONS`. The
precompiled gems are cross-compiled in the `rb-sys-dock` containers.

1. Run the comparison above against the Zammad version the release is
   meant for, and name that version in `README.md` and `CHANGELOG.md`.
2. Set the version in `lib/zammad_html_sanitizer_rs/version.rb` and update
   `CHANGELOG.md`.
3. Tag the commit `vX.Y.Z` and push the tag. The workflow checks the tag
   against the version, builds the gems and pushes them to RubyGems.org,
   precompiled ones first.

Starting the workflow by hand builds the gems and keeps them as artifacts
without publishing anything.

One-time setup, since publishing uses
[trusted publishing](https://guides.rubygems.org/trusted-publishing/) and
no stored API key:

- On RubyGems.org, add a trusted publisher for the repository
  `mantas/zammad_html_sanitizer_rs`, the workflow `release.yml` and the
  environment `rubygems`. Before the first release the gem does not exist
  yet, so it is a pending trusted publisher on the account's page.
- In the repository settings, create the environment `rubygems`.
- For the first release only, set the repository variable
  `RUBYGEMS_OWNER_ID` to the account ID shown on the pending trusted
  publishers page.

When a new Ruby version comes out, update `rb_sys` to a version that can
cross-compile for it, add it to `RUBY_VERSIONS` and to the matrix in
`ci.yml`, and release. Until then that Ruby installs the source gem.

To try a precompiled build locally (needs Docker):

```sh
bundle exec rb-sys-dock --platform x86_64-linux --ruby-versions 3.4 --build
```

The gem lands in `pkg/`.

## Open points

- The Unicode tables of Ruby (Onigmo) and Rust have to agree for
  whitespace, word characters and lowercasing. The comparison covers that,
  the construction does not.
- `main` is declined although it is a common element in web pages (rare in
  mails). Processing it needs `html5ever` to treat it the way Gumbo does.
- The other scrubbers still run in Ruby: inline images, image sizes,
  signature detection, and the regular expressions of
  `String#html2html_strict`.
- The extension holds the global VM lock for a whole run.
