# frozen_string_literal: true

require 'timeout'
require 'html_sanitizer_rs'

RSpec.configure do |config|
  config.disable_monkey_patching!
  config.order = :random
end
