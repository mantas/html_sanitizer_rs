# frozen_string_literal: true

RSpec.describe HtmlSanitizerRs::Sanitizer do
  subject(:sanitizer) { described_class.new(policy) }

  let(:policy) do
    {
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
      remove_empty_last_nodes:  %w[b i],
    }
  end

  let(:hooks) do
    Class.new do
      def utf8_encode(string) = string.dup.force_encoding('utf-8').scrub('?')
      def sanitize_attachment_disposition(url) = url.sub('disposition=inline', 'disposition=attachment')
    end.new
  end

  def strict(html, external: false, no_images: false, timeout: nil)
    sanitizer.strict(html, hooks, external, no_images, 'http://zammad.example.com/#', timeout, 400, 400)
  end

  describe '#strict' do
    it 'removes what the policy does not list' do
      expect(strict('<p onclick="x()" class="kept other">a<script>x()</script><u>b</u></p>'))
        .to eq(['<p class="kept">ab</p>', false])
    end

    it 'reports removed remote content' do
      expect(strict('<img src="https://example.com/a.png">')).to eq(['', true])
    end

    it 'links URLs in text' do
      expect(strict('<p>see https://example.com/a</p>').first)
        .to eq('<p>see <a href="https://example.com/a" rel="nofollow noreferrer noopener" target="_blank">https://example.com/a</a></p>')
    end

    it 'passes URLs through the hooks' do
      expect(strict('<a href="https://example.com/1?disposition=inline">a</a>').first)
        .to include('href="https://example.com/1?disposition=attachment"')
    end

    it 'raises what a hook raises' do
      def hooks.sanitize_attachment_disposition(_url) = raise(IOError, 'hook failed')

      expect { strict('<a href="https://example.com">a</a>') }.to raise_error(IOError, 'hook failed')
    end

    it 'declines input it cannot process like Nokogiri', :aggregate_failures do
      expect(strict('<svg></svg>')).to eq(:foreign_content)
      expect(strict('<template>a</template>')).to eq(:template)
      expect(strict('<select><option>a</select>')).to eq(:unsupported_element)
      expect(strict('<div>' * 500)).to eq(:too_deep)
      expect(strict("<p #{(1..300).map { |i| "a#{i}" }.join(' ')}>")).to eq(:too_many_attributes)
      expect(strict("caf\xE9")).to eq(:invalid_encoding)
      expect(strict('café'.encode('iso-8859-1'))).to eq(:invalid_encoding)
    end

    it 'raises once the timeout has passed' do
      expect { strict('<p>a</p>' * 10_000, timeout: 0.0) }.to raise_error(Timeout::Error)
    end
  end

  describe '#cleanup' do
    it 'removes empty nodes and normalizes whitespace' do
      expect(sanitizer.cleanup("<div><span>a</span>  b\n\n\n c<p></p></div>", hooks, nil, 400, 400)).to eq("<div>a b\n\nc</div>")
    end
  end

  describe '#stage' do
    it 'keeps the repeated attributes Nokogiri keeps on an element with many' do
      many = (1..16).map { |i| "a#{i}" }

      expect(sanitizer.stage('roundtrip', "<p #{many.join(' ')} href=1 href=2 a-long-name=1 a-long-name=2>", hooks, false, false, ''))
        .to eq(%(<p #{many.map { |name| %(#{name}="") }.join(' ')} href="1" a-long-name="1" a-long-name="2"></p>))
    end
  end

  describe '.new' do
    it 'requires the whole policy' do
      expect { described_class.new(policy.except(:tags_allowlist)) }.to raise_error(KeyError)
    end
  end
end
