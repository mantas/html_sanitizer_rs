# frozen_string_literal: true

# Collects the HTML strings Zammad hands to String#html2html_strict while it
# parses its mail fixtures. Run with the Rails runner of a Zammad checkout:
#
#   bundle exec rails runner /path/to/script/collect_corpus.rb /path/to/output_dir

require 'json'

output_dir = ARGV.fetch(0)
inputs     = []

recorder = Module.new do
  define_method(:html2html_strict) do
    inputs << dup
    super()
  end
end
String.prepend(recorder)

files = Rails.root.glob('test/data/mail/*.box') + Rails.root.glob('spec/fixtures/files/**/*.{box,eml}')
files.sort.each do |file|
  Channel::EmailParser.new.parse(File.binread(file))
rescue => e
  warn "#{file}: #{e.class}: #{e.message.lines.first}"
end

unique = inputs.uniq
unique.each_with_index do |html, index|
  File.binwrite(File.join(output_dir, format('%04d.html', index)), html)
end

sizes = unique.map(&:bytesize).sort
warn "#{files.size} files, #{inputs.size} calls, #{unique.size} unique, " \
     "median #{sizes[sizes.size / 2]} bytes, max #{sizes.last} bytes, total #{sizes.sum} bytes"
