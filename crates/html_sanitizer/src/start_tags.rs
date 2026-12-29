//! The start tags on their way from the tokenizer to the tree builder.
//!
//! html5ever's tokenizer drops every repeated attribute of a tag. Nokogiri's parser keeps
//! some on a tag with many attributes (see [`crate::repeated`]), so these are read from
//! the source of the tag once more and handed on to the tree builder.

use std::cell::{Cell, RefCell};

use html5ever::Attribute;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{
    BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
};

use crate::repeated;

/// Elements the tree builder compares the attributes of, which Nokogiri's parser does
/// in another way once a name is there twice.
const FORMATTING: [&str; 14] = [
    "a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt", "u",
];

/// A tag starts where the last token ended, or shortly after it.
const MAX_TAG_STARTS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// A tag has to be read from the input, which takes feeding that character by character.
    NeedsSource,
    /// Which attributes Nokogiri's parser keeps of a tag cannot be told.
    Unknown,
}

pub(crate) struct StartTags<'a, S> {
    pub tree_builder: S,
    /// The input, if it is fed character by character.
    input: Option<&'a str>,
    /// Where in the input the character being fed starts.
    pub position: Cell<usize>,
    /// Where the character started that the last token other than an error came with.
    last_token: Cell<Option<usize>>,
    pub outcome: Cell<Option<Outcome>>,
}

impl<'a, S> StartTags<'a, S> {
    pub fn new(tree_builder: S, input: Option<&'a str>) -> Self {
        Self {
            tree_builder,
            input,
            position: Cell::new(0),
            last_token: Cell::new(None),
            outcome: Cell::new(None),
        }
    }

    fn with_repeated_attributes(&self, tag: Tag) -> Tag {
        let Some(input) = self.input else {
            self.outcome.set(Some(Outcome::NeedsSource));
            return tag;
        };

        match self.attributes(input, &tag) {
            Some(attrs) => Tag { attrs, ..tag },
            None => {
                self.outcome.set(Some(Outcome::Unknown));
                tag
            }
        }
    }

    /// The attributes Nokogiri's parser keeps of the tag that ends at the current position.
    fn attributes(&self, input: &str, tag: &Tag) -> Option<Vec<Attribute>> {
        let all = attribute_sources(self.source(input, tag)?)
            .into_iter()
            .map(single_attribute)
            .collect::<Option<Vec<_>>>()?;

        let mut first: Vec<&Attribute> = Vec::new();
        for attribute in &all {
            if !first.iter().any(|known| known.name == attribute.name) {
                first.push(attribute);
            }
        }
        if !first.into_iter().eq(&tag.attrs) {
            return None;
        }

        let names: Vec<&[u8]> = all
            .iter()
            .map(|attribute| attribute.name.local.as_bytes())
            .collect();
        let kept = repeated::kept(&names)?;
        let attributes: Vec<Attribute> = all
            .into_iter()
            .zip(kept)
            .filter_map(|(attribute, kept)| kept.then_some(attribute))
            .collect();

        if attributes != tag.attrs && FORMATTING.contains(&&*tag.name) {
            return None;
        }

        Some(attributes)
    }

    fn source<'i>(&self, input: &'i str, tag: &Tag) -> Option<&'i str> {
        let end = self.position.get();
        let bytes = input.as_bytes();
        if bytes.get(end) != Some(&b'>') {
            return None;
        }

        (self.last_token.get().unwrap_or(0)..end)
            .filter(|&start| bytes[start] == b'<' && bytes[start + 1].is_ascii_alphabetic())
            .take(MAX_TAG_STARTS)
            .map(|start| &input[start..=end])
            .find(|source| {
                single_tag(source).is_some_and(|found| {
                    found.name == tag.name
                        && found.self_closing == tag.self_closing
                        && found.attrs == tag.attrs
                })
            })
    }
}

impl<S: TokenSink> TokenSink for StartTags<'_, S> {
    type Handle = S::Handle;

    fn process_token(&self, token: Token, line_number: u64) -> TokenSinkResult<S::Handle> {
        let token = match token {
            Token::TagToken(tag)
                if tag.kind == TagKind::StartTag
                    && tag.had_duplicate_attributes
                    && tag.attrs.len() >= repeated::LOOKUP_MIN_SIZE =>
            {
                Token::TagToken(self.with_repeated_attributes(tag))
            }
            token => token,
        };
        if !matches!(token, Token::ParseError(_)) {
            self.last_token.set(Some(self.position.get()));
        }

        self.tree_builder.process_token(token, line_number)
    }

    fn end(&self) {
        self.tree_builder.end();
    }

    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        self.tree_builder
            .adjusted_current_node_present_but_not_in_html_namespace()
    }
}

#[derive(Default)]
struct Tokens {
    tags: RefCell<Vec<Tag>>,
    other: Cell<bool>,
}

impl TokenSink for Tokens {
    type Handle = ();

    fn process_token(&self, token: Token, _line_number: u64) -> TokenSinkResult<()> {
        match token {
            Token::TagToken(tag) => self.tags.borrow_mut().push(tag),
            Token::ParseError(_) | Token::EOFToken => {}
            _ => self.other.set(true),
        }

        TokenSinkResult::Continue
    }
}

/// The start tag that `html` consists of.
fn single_tag(html: &str) -> Option<Tag> {
    let tokenizer = Tokenizer::new(
        Tokens::default(),
        TokenizerOpts {
            discard_bom: false,
            ..TokenizerOpts::default()
        },
    );
    let queue = BufferQueue::default();
    queue.push_back(StrTendril::from_slice(html));
    let _ = tokenizer.feed(&queue);
    tokenizer.end();

    let tokens = tokenizer.sink;
    let mut tags = tokens.tags.into_inner();
    let tag = tags.pop()?;

    (tags.is_empty() && !tokens.other.get() && tag.kind == TagKind::StartTag).then_some(tag)
}

fn single_attribute(source: &str) -> Option<Attribute> {
    let mut attributes = single_tag(&format!("<x {source}>"))?.attrs;
    let attribute = attributes.pop()?;

    attributes.is_empty().then_some(attribute)
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | b'\x0C' | b'\r' | b' ')
}

/// The source of each attribute of a start tag, repeated ones included, following the
/// states of the tokenizer as far as it takes to tell where an attribute ends.
fn attribute_sources(tag: &str) -> Vec<&str> {
    let bytes = tag.as_bytes();
    let at = |index: usize| bytes.get(index).copied();
    let mut sources = Vec::new();

    let mut index = 1;
    while at(index).is_some_and(|byte| !is_space(byte) && byte != b'/' && byte != b'>') {
        index += 1;
    }

    loop {
        while at(index).is_some_and(|byte| is_space(byte) || byte == b'/') {
            index += 1;
        }
        if at(index).is_none_or(|byte| byte == b'>') {
            return sources;
        }

        // Whatever comes first belongs to the name, an equals sign too.
        let start = index;
        index += 1;
        while at(index).is_some_and(|byte| !is_space(byte) && !matches!(byte, b'/' | b'>' | b'=')) {
            index += 1;
        }

        let mut value = index;
        while at(value).is_some_and(is_space) {
            value += 1;
        }
        if at(value) == Some(b'=') {
            value += 1;
            while at(value).is_some_and(is_space) {
                value += 1;
            }
            match at(value) {
                Some(quote @ (b'"' | b'\'')) => {
                    value += 1;
                    while at(value).is_some_and(|byte| byte != quote) {
                        value += 1;
                    }
                    value += 1;
                }
                Some(b'>') | None => {}
                Some(_) => {
                    while at(value).is_some_and(|byte| !is_space(byte) && byte != b'>') {
                        value += 1;
                    }
                }
            }
            index = value;
        }

        sources.push(&tag[start..index.min(tag.len())]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_a_tag_into_its_attributes() {
        assert_eq!(
            attribute_sources("<p a b=1 c = '2 >' d=\"3\"e=4/ f/ =g=5 h=>"),
            vec![
                "a",
                "b=1",
                "c = '2 >'",
                "d=\"3\"",
                "e=4/",
                "f",
                "=g=5",
                "h="
            ]
        );
        assert_eq!(attribute_sources("<p>"), Vec::<&str>::new());
        assert_eq!(attribute_sources("<p/a/>"), vec!["a"]);
    }

    #[test]
    fn reads_a_single_attribute() {
        let attribute = single_attribute("A-Name='&amp;x'").unwrap();

        assert_eq!(&*attribute.name.local, "a-name");
        assert_eq!(&*attribute.value, "&x");
    }
}
