# Changelog

## 1.0.0.alpha (2026-12-30)

The first version, a pre-release: the strict and cleanup passes of Zammad's
HTML sanitizer in a Rust extension, compared with Zammad's `develop` branch
at `004720d8d3`, Nokogiri 1.19.8 and Loofah 2.25.3.

- `ZammadHtmlSanitizerRs::Sanitizer`, created from the application's policy, with
  `#strict` and `#cleanup`, and `#stage` for a single step.
- Input the extension cannot process with the same result as the Ruby code
  is declined with a Symbol naming the reason.
- Of repeated attributes the first is kept, as the HTML standard has it.
  Nokogiri up to 1.20.0 keeps more of them on an element with 16 attributes
  and more, so the output differs from the Ruby code's there.
- A timeout checked inside the extension, raising `Timeout::Error`.
- Precompiled gems for Linux (x86_64 and aarch64, glibc and musl) and macOS
  (x86_64 and arm64), for Ruby 3.4 and 4.0.
