//! A port of Zammad's `HtmlSanitizer::Strict` and `HtmlSanitizer::Cleanup`.
//!
//! The Ruby implementation stays the reference: this crate reproduces its output
//! byte for byte, and gives up with a [`Fallback`] wherever it cannot guarantee
//! that, so that the caller runs the Ruby implementation instead.

pub mod config;
pub mod dom;
pub mod parse;
pub mod pipeline;
mod repeated;
pub mod scrub;
pub mod serialize;
mod start_tags;
pub mod text;

pub use config::Config;
pub use config::Policy;
pub use parse::Limits;
pub use pipeline::{StrictOptions, StrictResult, cleanup, stage, strict};

/// Why the input has to be processed by the Ruby implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// SVG or MathML content, which Nokogiri stores with namespaces.
    ForeignContent,
    /// `template` elements keep their content in a separate fragment.
    Template,
    /// An element the two HTML parsers build different trees for.
    UnsupportedElement,
    /// Close to Nokogiri's limit of attributes per element.
    TooManyAttributes,
    /// Close to Nokogiri's tree depth limit, which the Ruby implementation handles on its own.
    TooDeep,
    /// The parser left the tree in a state this crate does not expect.
    ParserState,
}

impl Fallback {
    pub fn as_str(self) -> &'static str {
        match self {
            Fallback::ForeignContent => "foreign_content",
            Fallback::Template => "template",
            Fallback::UnsupportedElement => "unsupported_element",
            Fallback::TooManyAttributes => "too_many_attributes",
            Fallback::TooDeep => "too_deep",
            Fallback::ParserState => "parser_state",
        }
    }
}

/// Why processing ended without a result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Fallback(Fallback),
    /// The deadline passed.
    Timeout,
    /// A [`Host`] call failed; the host knows the details.
    Host,
}

impl From<Fallback> for Stop {
    fn from(reason: Fallback) -> Self {
        Stop::Fallback(reason)
    }
}

/// The parts of the sanitizer that stay with the application.
pub trait Host {
    /// `TextEncoding.utf8_encode(bytes, fallback: :read_as_sanitized_binary)` for bytes
    /// that are not valid UTF-8. `None` reports a failure.
    fn utf8_encode(&mut self, bytes: &[u8]) -> Option<String>;

    /// `HtmlSanitizer::Scrubber::Base#sanitize_attachment_disposition` for an ASCII URL.
    /// `None` reports a failure.
    fn attachment_disposition(&mut self, url: &str) -> Option<String>;
}
