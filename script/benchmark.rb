# frozen_string_literal: true

# Times Zammad's sanitizer with and without the extension on a corpus. Run with the
# Rails runner of a Zammad checkout that has the native integration:
#
#   bundle exec rails runner script/benchmark.rb CORPUS_DIR

abort 'zammad_html_sanitizer_rs is not available in this checkout' if !HtmlSanitizer::Native::AVAILABLE

corpus = Dir[File.join(ARGV.fetch(0), '*.html')].map { |file| [File.basename(file), File.read(file)] }

# Best of a few runs, each long enough to be measurable.
def measure
  Array.new(5) do
    runs  = 0
    start = Process.clock_gettime(Process::CLOCK_MONOTONIC)
    loop do
      yield
      runs += 1
      elapsed = Process.clock_gettime(Process::CLOCK_MONOTONIC) - start
      break elapsed / runs if elapsed > 0.02
    end
  end.min
end

def with_native(enabled)
  HtmlSanitizer::Native.enabled = enabled
  yield
ensure
  HtmlSanitizer::Native.enabled = true
end

STEPS = {
  'strict'           => ->(html) { HtmlSanitizer::Strict.new.sanitize(html, external: true, timeout: false) },
  'cleanup'          => ->(html) { HtmlSanitizer::Cleanup.new.sanitize(html, timeout: false) },
  'html2html_strict' => ->(html) { html.html2html_strict },
}.freeze

rows = corpus.map do |name, html|
  times = STEPS.flat_map do |_, step|
    [false, true].map do |native|
      with_native(native) { measure { step.call(html) } }
    rescue ArgumentError
      Float::NAN
    end
  end

  declined = with_native(true) { HtmlSanitizer::Native.strict(html, external: true, no_images: false, web_app_url_prefix: 'http://x/#').nil? }

  [name, html.bytesize, declined, *times]
end

def line(label, size, values)
  cells = values.each_slice(2).map do |ruby, native|
    format('%9.2f %9.2f %6.1fx', ruby * 1000, native * 1000, ruby / native)
  end

  format('%-12s %8d  %s', label, size, cells.join('  '))
end

puts format('%-12s %8s  %s', 'input', 'bytes', STEPS.keys.map { |name| format('%-27s', "#{name}: ruby, native ms") }.join('  '))
rows.sort_by { |row| -row[1] }.first(10).each do |name, size, declined, *times|
  puts line(declined ? "#{name}*" : name, size, times)
end

processed = rows.reject { |row| row[2] }
puts line("TOTAL (#{processed.size})", processed.sum { |row| row[1] }, processed.map { |row| row[3..] }.transpose.map(&:sum))

small = processed.select { |row| row[1] < 2000 }
puts line("< 2 kB (#{small.size})", small.sum { |row| row[1] }, small.map { |row| row[3..] }.transpose.map(&:sum))
puts "* declined by the extension: #{rows.count { |row| row[2] }} of #{rows.size} inputs" if rows.any? { |row| row[2] }
