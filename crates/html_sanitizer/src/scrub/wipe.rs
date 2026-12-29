//! `HtmlSanitizer::Scrubber::Wipe`: tag, attribute, class and style allowlists, and
//! the removal of unsafe and remote sources.

use std::sync::LazyLock;

use regex::Regex;

use super::{Run, bottom_up};
use crate::Stop;
use crate::dom::{Dom, NodeId};
use crate::text::{
    self, cgi_unescape, delete, downcase, is_blank, remove_delimited, remove_spaces, split, strip,
};

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("valid pattern")
}

/// Ruby's `\s`, which is ASCII only.
const S: &str = r"[ \t\r\n\x0C\x0B]";

// Ruby matches `ss` case-insensitively against a sharp s as well.
static CSS_RESOURCE: LazyLock<Regex> = LazyLock::new(|| {
    regex(&format!(
        r"(?i)(?:url|src|image|image-set|cro(?:ss|ß|ẞ)-fade|element|expre(?:ss|ß|ẞ)ion){S}*\\?\(|@import"
    ))
});
static CSS_ARGUMENT: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(?s)\\.|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[()]"#));
static CSS_REMOTE_URL: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(?i)[\x00-\x20('",](?:https?:|ftp:|//)"#));
static CSS_COMMENT: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(?s)\\.|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|/\*.*?\*/"#));
static CSS_FUNCTION: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"([^ \t\r\n\x0C\x0B:,()/*+"']*)\("#));
static CSS_ESCAPE: LazyLock<Regex> =
    LazyLock::new(|| regex(&format!(r"(?s)\\([0-9a-fA-F]{{1,6}}){S}?|\\(.)")));
static UNSAFE_PROTOCOL: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)(?:javascript|livescript|vbscript):"));
static UNSAFE_LINK_PROTOCOL: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)(?:javascript|livescript|vbscript|data):"));
static DOT_SEGMENT: LazyLock<Regex> = LazyLock::new(|| regex(r"(?:^|/)\.\.?(?:/|$)"));
static API_PATH: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)^/?api/"));

const CSS_SYNTAX: [char; 5] = ['\\', '"', '\'', '(', ')'];

#[derive(Default)]
pub struct Wipe {
    pub remote_content_removed: bool,
}

impl Wipe {
    /// One pass over the fragment.
    pub fn scrub(&mut self, run: &mut Run<'_>, dom: &mut Dom, root: NodeId) -> Result<(), Stop> {
        bottom_up(run, dom, root, &mut |run, dom, node| {
            self.scrub_node(run, dom, node)
        })
    }

    fn scrub_node(&mut self, run: &mut Run<'_>, dom: &mut Dom, node: NodeId) -> Result<(), Stop> {
        if clear_tags_allowlist(run, dom, node) {
            return Ok(());
        }
        if self.remove_unsafe_src(run, dom, node)? {
            return Ok(());
        }
        if self.remove_unsafe_srcset(run, dom, node)? {
            return Ok(());
        }

        clear_css_classes(run, dom, node);
        move_attrs_to_css(run, dom, node);
        self.clear_style(run, dom, node);
        remove_invalid_links(run, dom, node)?;
        remove_attributes_not_in_allowlist(run, dom, node);
        Ok(())
    }

    fn clear_style(&mut self, run: &mut Run<'_>, dom: &mut Dom, node: NodeId) {
        let Some(style) = dom.attr(node, "style") else {
            return;
        };

        let pairs_source = delete(&downcase(style), &['\t', '\n', '\r']);
        let mut kept = String::new();
        for pair in split(&pairs_source, ';') {
            if self.clear_style_pair_valid(run, dom.name(node), pair) {
                kept.push_str(pair);
                kept.push(';');
            }
        }

        if is_blank(&kept) {
            dom.remove_attr(node, "style");
        } else {
            dom.set_attr(node, "style", kept);
        }
    }

    fn clear_style_pair_valid(&mut self, run: &Run<'_>, node_name: &str, pair: &str) -> bool {
        let prop = split(pair, ':');
        let Some(property) = prop.first().copied() else {
            return false;
        };
        if is_blank(property) {
            return false;
        }

        let uncommented = css_remove_comments(pair);

        // An escaped `/*` does not open a comment, so comments go before the escapes are resolved.
        // Escapes may produce uppercase letters again, e.g. `\57 hite`.
        let declaration = downcase(&css_unescape(&uncommented));

        // Every resource needs a `(` or `@import`, and an escaped `(` stays escaped.
        let function_syntax = declaration.contains(['(', '@']);

        if function_syntax {
            let resources = css_resource_arguments(&declaration);
            if !resources.is_empty() {
                if resources.iter().any(|argument| css_remote_url(argument)) {
                    self.remote_content_removed = true;
                }
                return false;
            }
        }

        // A comment spanning a `;` would join kept declarations with parts of others that were checked on their own.
        if uncommented.contains("/*") || uncommented.contains("*/") {
            return false;
        }

        let property = strip(property);
        let allowed = run
            .config
            .css_properties_allowlist
            .get(node_name)
            .is_some_and(|properties| properties.contains(property));
        if !allowed {
            return false;
        }

        if function_syntax && property == "background" {
            let known = CSS_FUNCTION
                .captures_iter(&declaration)
                .all(|captures| run.config.css_background_functions.contains(&captures[1]));
            if !known {
                return false;
            }
        }

        let blocked = run
            .config
            .css_values_blocklist
            .get(node_name)
            .is_some_and(|values| {
                let compact = remove_spaces(&declaration);
                values.contains(strip(&compact))
            });

        !blocked
    }

    fn remove_unsafe_src(
        &mut self,
        run: &mut Run<'_>,
        dom: &mut Dom,
        node: NodeId,
    ) -> Result<bool, Stop> {
        let Some(src) = dom.attr(node, "src") else {
            return Ok(false);
        };

        let src = cleanup_target_bytes(run, cgi_unescape(src))?;
        let remote = remote_url(&src);
        if !unsafe_protocol(&src) && !remote && !unsafe_api_path(run, &src) {
            return Ok(false);
        }

        dom.unlink(node);
        if remote {
            self.remote_content_removed = true;
        }
        Ok(true)
    }

    fn remove_unsafe_srcset(
        &mut self,
        run: &mut Run<'_>,
        dom: &mut Dom,
        node: NodeId,
    ) -> Result<bool, Stop> {
        let Some(srcset) = dom.attr(node, "srcset") else {
            return Ok(false);
        };

        let candidates = parse_srcset_candidates(srcset);
        let mut remote_removed = false;
        let mut safe: Vec<&SrcsetCandidate> = Vec::with_capacity(candidates.len());
        for candidate in &candidates {
            let url = cleanup_target_bytes(run, cgi_unescape(&candidate.url))?;
            if unsafe_protocol(&url) || unsafe_api_path(run, &url) {
                continue;
            }
            if remote_url(&url) {
                remote_removed = true;
                continue;
            }
            safe.push(candidate);
        }

        if safe.len() == candidates.len() {
            return Ok(false);
        }

        if remote_removed {
            self.remote_content_removed = true;
        }

        if safe.is_empty() {
            dom.remove_attr(node, "srcset");

            if dom.attr(node, "src").is_none() {
                dom.unlink(node);
                return Ok(true);
            }
        } else {
            let value = safe
                .iter()
                .map(|candidate| {
                    let mut parts = vec![candidate.url.as_str()];
                    parts.extend(candidate.descriptors.iter().map(String::as_str));
                    parts.join(" ")
                })
                .collect::<Vec<_>>()
                .join(", ");
            dom.set_attr(node, "srcset", value);
        }

        Ok(false)
    }
}

fn clear_tags_allowlist(run: &Run<'_>, dom: &mut Dom, node: NodeId) -> bool {
    if run.config.tags_allowlist.contains(dom.name(node)) {
        return false;
    }

    for child in dom.children(node) {
        dom.insert_before(node, child);
    }
    dom.unlink(node);
    true
}

fn clear_css_classes(run: &Run<'_>, dom: &mut Dom, node: NodeId) {
    let Some(class) = dom.attr(node, "class") else {
        return;
    };

    let cleaned = delete(class, &['\t', '\n', '\r']);
    let kept: Vec<&str> = text::split_whitespace(&cleaned)
        .filter(|name| run.config.classes_allowlist.contains(strip(name)))
        .collect();

    if kept.is_empty() {
        dom.remove_attr(node, "class");
    } else {
        let value = kept.join(" ");
        dom.set_attr(node, "class", value);
    }
}

fn move_attrs_to_css(run: &Run<'_>, dom: &mut Dom, node: NodeId) {
    for key in &run.config.attributes_2_css {
        let Some(value) = dom.attr(node, key).map(str::to_owned) else {
            continue;
        };

        dom.remove_attr(node, key);
        if is_blank(&value) || node_has_css(dom, node, key) {
            continue;
        }

        node_set_style(dom, node, key, value);
    }
}

fn node_has_css(dom: &Dom, node: NodeId, key: &str) -> bool {
    let Some(style) = dom.attr(node, "style") else {
        return false;
    };
    if is_blank(style) {
        return false;
    }

    split(style, ';').iter().any(|declaration| {
        split(declaration, ':')
            .first()
            .is_some_and(|property| strip(property) == key)
    })
}

fn node_set_style(dom: &mut Dom, node: NodeId, key: &str, mut value: String) {
    let mut style = match dom.attr(node, "style") {
        Some(style) if !is_blank(style) => format!("{style};"),
        _ => String::new(),
    };

    let lower = value.to_ascii_lowercase();
    if !(value.contains('%') || lower.contains("px") || lower.contains("em")) {
        value.push_str("px");
    }

    style.push_str(key);
    style.push(':');
    style.push_str(&value);
    dom.set_attr(node, "style", style);
}

fn remove_invalid_links(run: &mut Run<'_>, dom: &mut Dom, node: NodeId) -> Result<(), Stop> {
    for name in ["href", "style"] {
        let Some(value) = dom.attr(node, name) else {
            continue;
        };

        let target = cleanup_target(run, value.to_owned())?;
        if UNSAFE_LINK_PROTOCOL.is_match(&target) {
            dom.remove_attr(node, name);
        }
    }
    Ok(())
}

fn remove_attributes_not_in_allowlist(run: &Run<'_>, dom: &mut Dom, node: NodeId) {
    if !dom.has_attrs(node) {
        return;
    }

    let config = run.config;
    let for_tag = config.attributes_allowlist.get(dom.name(node));
    dom.nodes[node].attrs.retain(|attr| {
        let name = downcase(&attr.name);
        config.attributes_allowlist_all.contains(&name)
            || for_tag.is_some_and(|names| names.contains(&name))
    });
}

fn css_remove_comments(pair: &str) -> std::borrow::Cow<'_, str> {
    if !pair.contains("/*") {
        return pair.into();
    }

    CSS_COMMENT.replace_all(pair, |captures: &regex::Captures<'_>| {
        let matched = &captures[0];
        if matched.starts_with("/*") {
            String::new()
        } else {
            matched.to_owned()
        }
    })
}

/// Resolves CSS escapes as the browser does, so e.g. `u\72l(` is recognised as `url(`.
/// An escaped quote, parenthesis or backslash is plain text for the browser, so it stays escaped.
fn css_unescape(string: &str) -> std::borrow::Cow<'_, str> {
    if !string.contains('\\') {
        return string.into();
    }

    CSS_ESCAPE.replace_all(string, |captures: &regex::Captures<'_>| {
        let char = match captures.get(1) {
            Some(hex) => css_codepoint(u32::from_str_radix(hex.as_str(), 16).unwrap_or(0)),
            None => captures[2].chars().next().unwrap_or('\u{FFFD}'),
        };

        if CSS_SYNTAX.contains(&char) {
            format!("\\{char}")
        } else {
            char.to_string()
        }
    })
}

fn css_codepoint(codepoint: u32) -> char {
    if codepoint == 0 {
        return '\u{FFFD}';
    }
    char::from_u32(codepoint).unwrap_or('\u{FFFD}')
}

fn css_resource_arguments(value: &str) -> Vec<&str> {
    let mut arguments = Vec::new();
    let mut pos = 0;

    while let Some(found) = CSS_RESOURCE.find_at(value, pos) {
        if found.as_str().starts_with('@') {
            arguments.push(&value[found.end()..]);
            break;
        }

        let start = found.end() - 1;
        pos = css_skip_argument(value, found.end());
        arguments.push(&value[start..pos]);
    }

    arguments
}

/// Advances to the parenthesis closing the current function, or to the end on unbalanced input.
fn css_skip_argument(value: &str, mut pos: usize) -> usize {
    let mut depth = 1usize;

    while depth > 0 {
        let Some(found) = CSS_ARGUMENT.find_at(value, pos) else {
            return value.len();
        };
        pos = found.end();
        match found.as_str() {
            "(" => depth += 1,
            ")" => depth -= 1,
            _ => {}
        }
    }

    pos
}

/// Like `remote_url`, but for a resource argument: the URL parser reads `\` as `/` and drops tabs and newlines.
fn css_remote_url(argument: &str) -> bool {
    let normalized = delete(&argument.replace("\\\\", "/"), &['\t', '\n', '\r']);
    CSS_REMOTE_URL.is_match(&normalized)
}

fn unsafe_protocol(string: &str) -> bool {
    UNSAFE_PROTOCOL.is_match(string)
}

fn remote_url(string: &str) -> bool {
    let normalized = downcase(string).replace('\\', "/");
    ["http:", "https:", "ftp:", "//"]
        .iter()
        .any(|prefix| normalized.starts_with(prefix))
}

fn unsafe_api_path(run: &Run<'_>, string: &str) -> bool {
    // A second unescape pass resolves percent-encoded dot-segments the caller's pass left over.
    let bytes = cgi_unescape(string);
    let unescaped = String::from_utf8_lossy(&bytes);

    // Browsers treat \ as a path separator in special-scheme URLs.
    let path = unescaped.replace('\\', "/");

    if DOT_SEGMENT.is_match(&path) {
        return true;
    }
    if !API_PATH.is_match(&path) {
        return false;
    }

    let stripped = path.strip_prefix('/').unwrap_or(&path);
    !run.config.allowed_api_paths.iter().any(|allowed| {
        stripped.starts_with(allowed.as_str())
            || stripped == allowed.strip_suffix('/').unwrap_or(allowed)
    })
}

fn cleanup_target_bytes(run: &mut Run<'_>, bytes: Vec<u8>) -> Result<String, Stop> {
    let string = run.utf8_encode(bytes)?;
    cleanup_target(run, string)
}

fn cleanup_target(run: &mut Run<'_>, string: String) -> Result<String, Stop> {
    let cleaned = remove_spaces(&string);
    let cleaned = cleaned.trim_matches(|c: char| c <= '\u{20}');
    let cleaned = delete(cleaned, &['\t', '\n', '\r', '\0']);
    let cleaned = remove_delimited(&cleaned, "/*", "*/");
    let cleaned = remove_delimited(&cleaned, "<!--", "-->");

    run.attachment_disposition(cleaned)
}

struct SrcsetCandidate {
    url: String,
    descriptors: Vec<String>,
}

/// Parses a srcset attribute per the HTML spec state machine.
fn parse_srcset_candidates(srcset: &str) -> Vec<SrcsetCandidate> {
    let chars: Vec<char> = srcset.chars().collect();
    let len = chars.len();
    let mut candidates = Vec::new();
    let mut pos = 0;

    loop {
        while pos < len && (chars[pos] == ',' || text::is_space(chars[pos])) {
            pos += 1;
        }
        if pos >= len {
            break;
        }

        let url_start = pos;
        while pos < len && !text::is_space(chars[pos]) {
            pos += 1;
        }
        let mut url: String = chars[url_start..pos].iter().collect();

        let mut descriptors = Vec::new();
        if url.ends_with(',') {
            // A URL token ending with a comma has no descriptors.
            url = url.trim_end_matches(',').to_owned();
        } else {
            while pos < len && text::is_space(chars[pos]) {
                pos += 1;
            }

            let mut token = String::new();
            while pos < len {
                let c = chars[pos];
                pos += 1;

                if c == ',' {
                    break;
                } else if text::is_space(c) {
                    if !is_blank(&token) {
                        descriptors.push(std::mem::take(&mut token));
                    }
                    token.clear();
                } else {
                    token.push(c);
                }
            }
            if !is_blank(&token) {
                descriptors.push(token);
            }
        }

        if !is_blank(&url) {
            candidates.push(SrcsetCandidate { url, descriptors });
        }
    }

    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_resource_arguments() {
        assert_eq!(
            css_resource_arguments("background:url(a(b)c) red"),
            vec!["(a(b)c)"]
        );
        assert_eq!(
            css_resource_arguments("x:url(')' q)r;@import 'a'"),
            vec!["(')' q)", " 'a'"]
        );
        assert_eq!(css_resource_arguments("x:url(abc"), vec!["(abc"]);
        assert_eq!(css_resource_arguments("x:expreßion(1)"), vec!["(1)"]);
        assert!(css_resource_arguments("color:rgb(1,2,3)").is_empty());
    }

    #[test]
    fn unescapes_css() {
        assert_eq!(css_unescape(r"u\72l(x)"), "url(x)");
        assert_eq!(css_unescape(r"u\72 l\28x"), r"url\(x");
        assert_eq!(css_unescape(r"a\0 b\110000 c\"), "a\u{FFFD}b\u{FFFD}c\\");
    }

    #[test]
    fn detects_remote_urls_in_arguments() {
        assert!(css_remote_url("(http://x)"));
        assert!(css_remote_url("( 'HTTPS://x')"));
        assert!(css_remote_url(r"(\\\\x)"));
        assert!(!css_remote_url("(cid:x)"));
    }

    #[test]
    fn parses_srcset() {
        let candidates = parse_srcset_candidates("a.png 1x, b.png  2x 3w ,c.png,, data:x,y 2x");
        let pairs: Vec<(String, Vec<String>)> = candidates
            .into_iter()
            .map(|c| (c.url, c.descriptors))
            .collect();
        assert_eq!(
            pairs,
            vec![
                ("a.png".to_owned(), vec!["1x".to_owned()]),
                ("b.png".to_owned(), vec!["2x".to_owned(), "3w".to_owned()]),
                ("c.png".to_owned(), vec![]),
                ("data:x,y".to_owned(), vec!["2x".to_owned()]),
            ]
        );
    }
}
