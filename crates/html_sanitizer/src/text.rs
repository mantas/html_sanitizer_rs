//! String helpers that behave like the Ruby methods the scrubbers are written with.

/// `[[:space:]]` in a Ruby regular expression on a UTF-8 string.
pub fn is_space(c: char) -> bool {
    c.is_whitespace()
}

/// The whitespace `String#strip` and `String#split` (without arguments) know about.
pub fn is_ascii_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r')
}

/// `String#blank?`
pub fn is_blank(s: &str) -> bool {
    s.chars().all(is_space)
}

/// `Object#present?` for an optional string.
pub fn is_present(s: Option<&str>) -> bool {
    s.is_some_and(|s| !is_blank(s))
}

/// Zammad's `String#strip`, which replaces Ruby's: Unicode whitespace, zero width
/// spaces and byte order marks on both ends. Unlike Ruby's it keeps NUL.
pub fn strip(s: &str) -> &str {
    s.trim_matches(|c| is_space(c) || c == '\u{200B}' || c == '\u{FEFF}')
}

/// `string.gsub(/[[:space:]]/, '')`
pub fn remove_spaces(s: &str) -> String {
    s.chars().filter(|c| !is_space(*c)).collect()
}

/// `String#downcase`: full case mapping per character, without the final sigma rule.
pub fn downcase(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    s.chars().flat_map(char::to_lowercase).collect()
}

/// `String#split` without arguments.
pub fn split_whitespace(s: &str) -> impl Iterator<Item = &str> {
    s.split(is_ascii_space).filter(|part| !part.is_empty())
}

/// `String#split(separator)`: trailing empty strings are dropped.
pub fn split(s: &str, separator: char) -> Vec<&str> {
    let mut parts: Vec<&str> = s.split(separator).collect();
    while parts.last().is_some_and(|part| part.is_empty()) {
        parts.pop();
    }
    parts
}

/// `string.delete(chars)`
pub fn delete(s: &str, chars: &[char]) -> String {
    s.chars().filter(|c| !chars.contains(c)).collect()
}

/// `string.gsub(/OPEN.*?CLOSE/, '')` for a string without newlines.
pub fn remove_delimited(s: &str, open: &str, close: &str) -> String {
    if !s.contains(open) {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find(open) {
        let after_open = start + open.len();
        match rest[after_open..].find(close) {
            Some(end) => {
                out.push_str(&rest[..start]);
                rest = &rest[after_open + end + close.len()..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// `CGI.unescape`: `+` becomes a space and `%XX` the byte it stands for. The result
/// is not necessarily valid UTF-8.
pub fn cgi_unescape(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() && is_hex(bytes[i + 1]) && is_hex(bytes[i + 2]) => {
                out.push(hex_value(bytes[i + 1]) << 4 | hex_value(bytes[i + 2]));
                i += 3;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

fn is_hex(byte: u8) -> bool {
    byte.is_ascii_hexdigit()
}

fn hex_value(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        _ => byte - b'A' + 10,
    }
}

/// `HTML_DECODABLE` replacement of `HtmlSanitizer::Scrubber::Base#html_decode`.
pub fn html_decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    const DECODABLE: [(&str, &str); 5] = [
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&nbsp;", " "),
    ];
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    'outer: while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        for (entity, replacement) in DECODABLE {
            if rest.starts_with(entity) {
                out.push_str(replacement);
                rest = &rest[entity.len()..];
                continue 'outer;
            }
        }
        out.push('&');
        rest = &rest[1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_like_ruby() {
        assert_eq!(strip(" \0x\0 "), "\0x\0");
        assert_eq!(strip("\u{A0}\u{200B}x\u{FEFF}\u{2003}\n"), "x");
        assert_eq!(strip("\x0Bx\x0C"), "x");
        assert_eq!(strip("\u{2060}x"), "\u{2060}x");
    }

    #[test]
    fn splits_like_ruby() {
        assert_eq!(split("a;;b;;", ';'), vec!["a", "", "b"]);
        assert_eq!(split(";", ';'), Vec::<&str>::new());
        assert_eq!(split(":x", ':'), vec!["", "x"]);
        assert_eq!(split("x:", ':'), vec!["x"]);
        assert_eq!(split("", ':'), Vec::<&str>::new());
        assert_eq!(
            split_whitespace("a b\u{A0}c\0d  e").collect::<Vec<_>>(),
            vec!["a", "b\u{A0}c\0d", "e"]
        );
    }

    #[test]
    fn downcases_without_final_sigma() {
        assert_eq!(downcase("ΑΣ ΣΑ"), "ασ σα");
        assert_eq!(downcase("İ").chars().count(), 2);
    }

    #[test]
    fn unescapes_like_cgi() {
        assert_eq!(cgi_unescape("a+b%20c%2"), b"a b c%2");
        assert_eq!(cgi_unescape("%FF%zz%4"), b"\xFF%zz%4");
        assert_eq!(cgi_unescape("%41"), b"A");
    }

    #[test]
    fn removes_delimited_parts() {
        assert_eq!(remove_delimited("a/*x*/b/*y", "/*", "*/"), "ab/*y");
        assert_eq!(remove_delimited("a/*/b*/c", "/*", "*/"), "ac");
        assert_eq!(remove_delimited("<!-- x --><!--y-->z", "<!--", "-->"), "z");
    }

    #[test]
    fn decodes_entities_once() {
        assert_eq!(html_decode("&amp;lt;&nbsp;&quot;&foo;"), "&lt; \"&foo;");
    }
}
