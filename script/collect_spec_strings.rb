# frozen_string_literal: true

# Collects the string literals of Zammad's sanitizer specs as inputs for
# script/differential.rb:
#
#   ruby script/collect_spec_strings.rb ZAMMAD_DIR OUTPUT_DIR

require 'ripper'
require 'fileutils'
require 'digest'

zammad, output = ARGV
FileUtils.mkdir_p(output)

files = Dir[File.join(zammad, 'spec/lib/html_sanitizer{_spec.rb,/**/*_spec.rb}')] +
        [File.join(zammad, 'spec/lib/core_ext/string_spec.rb'), File.join(zammad, 'spec/lib/scrub_html_spec.rb')]

def strings(sexp, found = [])
  return found if !sexp.is_a?(Array)

  if sexp[0] == :string_literal || sexp[0] == :xstring_literal
    content = sexp.flatten.each_cons(2).filter_map { |type, value| value if type == :@tstring_content }.join
    found << content
  end
  sexp.each { |child| strings(child, found) }
  found
end

count = 0
files.select { |file| File.exist?(file) }.each do |file|
  strings(Ripper.sexp(File.read(file))).each do |string|
    # The specs hold their HTML as escaped literals; undo the common escapes.
    string = string.gsub('\\n', "\n").gsub('\\"', '"').gsub("\\'", "'").gsub('\\t', "\t")
    next if string.size < 3 || !string.valid_encoding?
    next if !string.match?(%r{[<>&]|://|www\.|@})

    File.write(File.join(output, "#{Digest::SHA1.hexdigest(string)[0, 12]}.html"), string)
    count += 1
  end
end
puts "#{count} strings from #{files.size} files"
