//! `HtmlSanitizer::Scrubber::Link`: turns URLs in text into links and prepares
//! existing links.

use super::{Flow, Run, replace_with_html, top_down};
use crate::Stop;
use crate::dom::{Dom, Kind, NodeId};
use crate::serialize::serialize_children;
use crate::text::{
    cgi_unescape, delete, downcase, html_decode, is_blank, is_present, remove_delimited,
    remove_spaces, strip,
};
use html5ever::LocalName;

pub struct Link<'a> {
    pub external: bool,
    pub web_app_url_prefix: &'a str,
}

impl Link<'_> {
    pub fn scrub(&self, run: &mut Run<'_>, dom: &mut Dom, root: NodeId) -> Result<(), Stop> {
        top_down(run, dom, root, &mut |run, dom, node| {
            self.scrub_node(run, dom, node)
        })
    }

    fn scrub_node(&self, run: &mut Run<'_>, dom: &mut Dom, node: NodeId) -> Result<Flow, Stop> {
        if let Some(urls) = node_urls(run, dom, node) {
            if urls.is_empty() {
                return Ok(Flow::Continue);
            }

            let content = dom.nodes[node].text.clone();
            add_link(dom, &content, urls, node)?;
        }

        if self.href_cleanup(run, dom, node)? == Some(true) {
            return Ok(Flow::Continue);
        }

        if ensure_href_present(run, dom, node)? {
            return Ok(Flow::Stop);
        }

        update_node_title(run, dom, node)?;
        Ok(Flow::Continue)
    }

    /// `nil` without a `href`, `true` if the link is left alone, `false` once it is prepared.
    fn href_cleanup(
        &self,
        run: &mut Run<'_>,
        dom: &mut Dom,
        node: NodeId,
    ) -> Result<Option<bool>, Stop> {
        let Some(original) = dom.attr(node, "href").map(str::to_owned) else {
            return Ok(None);
        };

        let mut href = cleanup_target(run, &original)?;
        let mut href_without_spaces = remove_spaces(&href);

        if self.href_retry_protocol(&href_without_spaces) {
            href = format!("http://{original}");
            dom.set_attr(node, "href", href.clone());
            href_without_spaces = remove_spaces(&href);
        }

        if !href_starts_with_protocol(run, &href_without_spaces)? {
            return Ok(Some(true));
        }

        self.href_set_values(dom, node, href);
        Ok(Some(false))
    }

    fn href_retry_protocol(&self, href_without_spaces: &str) -> bool {
        if !self.external || is_blank(href_without_spaces) {
            return false;
        }

        let lower = downcase(href_without_spaces);
        if lower.starts_with("mailto:") || lower.starts_with("tel:") || lower.starts_with("//") {
            return false;
        }

        !starts_with_short_protocol(&lower)
    }

    fn href_set_values(&self, dom: &mut Dom, node: NodeId, value: String) {
        let web_app_url = downcase(&value).starts_with(self.web_app_url_prefix);

        dom.set_attr(node, "href", value);
        dom.set_attr(node, "rel", "nofollow noreferrer noopener".to_owned());

        // do not "target=_blank" WebApp URLs (e.g. mentions)
        if !web_app_url {
            dom.set_attr(node, "target", "_blank".to_owned());
        }
    }
}

/// `string.match?(%r{^.{1,6}://.+?})` for a string without line breaks.
fn starts_with_short_protocol(string: &str) -> bool {
    let chars: Vec<char> = string.chars().take(10).collect();
    (1..=6).any(|length| {
        chars.len() > length + 3
            && chars[length] == ':'
            && chars[length + 1] == '/'
            && chars[length + 2] == '/'
            && !chars[..length].contains(&'\n')
            && chars[length + 3] != '\n'
    })
}

fn href_starts_with_protocol(run: &mut Run<'_>, href_without_spaces: &str) -> Result<bool, Stop> {
    let unescaped = run.utf8_encode(cgi_unescape(href_without_spaces))?;
    let normalized = downcase(&remove_spaces(&unescaped));
    Ok(["http", "ftp", "//"]
        .iter()
        .any(|prefix| normalized.starts_with(prefix)))
}

/// The URLs in a text node, or `None` if the node is not to be searched at all.
fn node_urls(run: &Run<'_>, dom: &Dom, node: NodeId) -> Option<Vec<String>> {
    if dom.kind(node) != Kind::Text {
        return None;
    }

    let content = &dom.nodes[node].text;
    if is_blank(content) || !content.contains(':') || dom.has_ancestor_named(node, &["a", "pre"]) {
        return None;
    }

    let urls = run
        .config
        .linkable_url
        .find_iter(content)
        .map(|found| {
            // the regexp captures trailing dots/commas
            let url = found.as_str();
            url.strip_suffix([',', '.']).unwrap_or(url)
        })
        // the regexp also matches a bare scheme, e.g., 'tel:'
        .filter(|url| !bare_scheme(url))
        .map(str::to_owned)
        .collect();

    Some(urls)
}

/// `url.match?(/^[^:]+:$/)` for a string without line breaks.
fn bare_scheme(url: &str) -> bool {
    match url.strip_suffix(':') {
        Some(scheme) => !scheme.is_empty() && !scheme.contains(':'),
        None => false,
    }
}

fn add_link(dom: &mut Dom, content: &str, mut urls: Vec<String>, node: NodeId) -> Result<(), Stop> {
    let mut content = content.to_owned();
    let mut node = node;

    loop {
        if urls.is_empty() {
            let text = dom.new_text(content);
            insert_after(dom, node, text)?;
            return Ok(());
        }

        let url = urls.remove(0);

        // `content !~ /^(.*)URL(.*)$/mx`: everything before and after the last occurrence.
        let Some(position) = content.rfind(&url) else {
            return Ok(());
        };
        let pre = content[..position].to_owned();
        let post = content[position + url.len()..].to_owned();

        let link = build_link(dom, &url);

        if dom.kind(node) != Kind::Text {
            let text = dom.new_text(pre);
            insert_after(dom, node, text)?;
            insert_after(dom, text, link)?;
        } else {
            dom.nodes[node].text = pre;
            insert_after(dom, node, link)?;
        }

        if is_blank(&post) {
            return Ok(());
        }

        content = post;
        node = link;
    }
}

/// `node.add_next_sibling(other)`, which Nokogiri refuses for a node without a parent.
fn insert_after(dom: &mut Dom, node: NodeId, new: NodeId) -> Result<(), Stop> {
    if dom.parent(node).is_none() {
        return Err(crate::Fallback::ParserState.into());
    }
    dom.insert_after(node, new);
    Ok(())
}

fn build_link(dom: &mut Dom, url: &str) -> NodeId {
    let href = if url.len() >= 3 && url.as_bytes()[..3].eq_ignore_ascii_case(b"www") {
        format!("http://{url}")
    } else {
        url.to_owned()
    };

    let link = dom.new_element(LocalName::from("a"), Vec::new());
    dom.set_attr(link, "href", href.clone());
    dom.set_attr(link, "rel", "nofollow noreferrer noopener".to_owned());
    dom.set_attr(link, "target", "_blank".to_owned());
    let text = dom.new_text(href);
    dom.append(link, text);
    link
}

fn ensure_href_present(run: &Run<'_>, dom: &mut Dom, node: NodeId) -> Result<bool, Stop> {
    if dom.kind(node) != Kind::Element
        || dom.name(node) != "a"
        || is_present(dom.attr(node, "href"))
    {
        return Ok(false);
    }

    let html = serialize_children(dom, node);
    replace_with_html(dom, node, &html, &run.limits)?;
    Ok(true)
}

fn update_node_title(run: &mut Run<'_>, dom: &mut Dom, node: NodeId) -> Result<(), Stop> {
    if dom.kind(node) != Kind::Element || dom.name(node) != "a" {
        return Ok(());
    }

    let href = dom.attr(node, "href").map(str::to_owned);
    if url_same(run, href.as_deref().unwrap_or(""), &dom.content(node))? {
        return Ok(());
    }
    if is_present(dom.attr(node, "title")) {
        return Ok(());
    }

    // `node['title'] = node['href']` stores an empty string for a missing href.
    dom.set_attr(node, "title", href.unwrap_or_default());
    Ok(())
}

fn url_same(run: &mut Run<'_>, url_new: &str, url_old: &str) -> Result<bool, Stop> {
    let url_new = url_same_build(run, url_new)?;
    let url_old = url_same_build(run, url_old)?;

    Ok(url_new == url_old
        || url_old == format!("http://{url_new}")
        || url_new == format!("http://{url_old}")
        || url_old == format!("https://{url_new}")
        || url_new == format!("https://{url_old}"))
}

fn url_same_build(run: &mut Run<'_>, input: &str) -> Result<String, Stop> {
    let unescaped = run.utf8_encode(cgi_unescape(input))?;
    let lower = downcase(&unescaped);
    let trimmed = lower.strip_suffix('/').unwrap_or(&lower);
    let compact = remove_spaces(trimmed);
    let decoded = html_decode(strip(&compact));

    Ok(decoded.replacen("/?", "?", 1))
}

fn cleanup_target(run: &mut Run<'_>, string: &str) -> Result<String, Stop> {
    let cleaned = delete(strip(string), &['\t', '\n', '\r', '\0']);
    let cleaned = remove_delimited(&cleaned, "/*", "*/");
    let cleaned = remove_delimited(&cleaned, "<!--", "-->");

    run.attachment_disposition(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_short_protocols() {
        assert!(starts_with_short_protocol("http://x"));
        assert!(starts_with_short_protocol("a://x"));
        assert!(starts_with_short_protocol("abcdef://x"));
        assert!(!starts_with_short_protocol("abcdefg://x"));
        assert!(!starts_with_short_protocol("http://"));
        assert!(!starts_with_short_protocol("://x"));
        assert!(!starts_with_short_protocol("example.com"));
    }

    #[test]
    fn detects_bare_schemes() {
        assert!(bare_scheme("tel:"));
        assert!(!bare_scheme("tel:1"));
        assert!(!bare_scheme("a:b:"));
        assert!(!bare_scheme(":"));
    }
}
