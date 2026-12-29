//! The scrubbers and what they share: traversal in Loofah's two directions and the
//! state of one sanitizer run.

use std::collections::HashMap;
use std::time::Instant;

use crate::dom::{Dom, Kind, NodeId};
use crate::parse::{Context, Limits, parse_fragment};
use crate::text;
use crate::{Config, Fallback, Host, Stop};

pub mod cleanup;
pub mod link;
pub mod remove_last_empty_node;
pub mod wipe;

/// What a scrubber answers for a node. Only a top-down traversal looks at it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Stop,
}

/// One call of the sanitizer.
pub struct Run<'a> {
    pub config: &'a Config,
    pub limits: Limits,
    host: &'a mut dyn Host,
    deadline: Option<Instant>,
    visited: u32,
    dispositions: HashMap<String, String>,
}

impl<'a> Run<'a> {
    pub fn new(
        config: &'a Config,
        host: &'a mut dyn Host,
        deadline: Option<Instant>,
        limits: Limits,
    ) -> Self {
        Self {
            config,
            limits,
            host,
            deadline,
            visited: 0,
            dispositions: HashMap::new(),
        }
    }

    pub fn check_deadline(&self) -> Result<(), Stop> {
        match self.deadline {
            Some(deadline) if Instant::now() >= deadline => Err(Stop::Timeout),
            _ => Ok(()),
        }
    }

    /// Called once per visited node; looks at the clock every now and then.
    fn tick(&mut self) -> Result<(), Stop> {
        self.visited = self.visited.wrapping_add(1);
        if self.visited % 512 == 0 {
            self.check_deadline()?;
        }
        Ok(())
    }

    /// `TextEncoding.utf8_encode(string, fallback: :read_as_sanitized_binary)`
    pub fn utf8_encode(&mut self, bytes: Vec<u8>) -> Result<String, Stop> {
        match String::from_utf8(bytes) {
            Ok(string) => Ok(string),
            Err(error) => self.host.utf8_encode(error.as_bytes()).ok_or(Stop::Host),
        }
    }

    /// `sanitize_attachment_disposition(url)`
    pub fn attachment_disposition(&mut self, url: String) -> Result<String, Stop> {
        // Ruby's URI parser refuses anything but ASCII, and the method then returns the URL as it is.
        if url.is_empty() || !url.is_ascii() {
            return Ok(url);
        }
        if let Some(known) = self.dispositions.get(&url) {
            return Ok(known.clone());
        }
        let result = self.host.attachment_disposition(&url).ok_or(Stop::Host)?;
        self.dispositions.insert(url, result.clone());
        Ok(result)
    }
}

/// `fragment.scrub!(scrubber)` for a scrubber of direction `:top_down`.
pub fn top_down<F>(
    run: &mut Run<'_>,
    dom: &mut Dom,
    root: NodeId,
    scrub: &mut F,
) -> Result<(), Stop>
where
    F: FnMut(&mut Run<'_>, &mut Dom, NodeId) -> Result<Flow, Stop>,
{
    for child in dom.children(root) {
        visit_top_down(run, dom, child, scrub)?;
    }
    Ok(())
}

fn visit_top_down<F>(
    run: &mut Run<'_>,
    dom: &mut Dom,
    node: NodeId,
    scrub: &mut F,
) -> Result<(), Stop>
where
    F: FnMut(&mut Run<'_>, &mut Dom, NodeId) -> Result<Flow, Stop>,
{
    run.tick()?;
    if scrub(run, dom, node)? == Flow::Stop {
        return Ok(());
    }
    for child in dom.children(node) {
        visit_top_down(run, dom, child, scrub)?;
    }
    Ok(())
}

/// `fragment.scrub!(scrubber)` for a scrubber of direction `:bottom_up`.
pub fn bottom_up<F>(
    run: &mut Run<'_>,
    dom: &mut Dom,
    root: NodeId,
    scrub: &mut F,
) -> Result<(), Stop>
where
    F: FnMut(&mut Run<'_>, &mut Dom, NodeId) -> Result<(), Stop>,
{
    for child in dom.children(root) {
        visit_bottom_up(run, dom, child, scrub)?;
    }
    Ok(())
}

fn visit_bottom_up<F>(
    run: &mut Run<'_>,
    dom: &mut Dom,
    node: NodeId,
    scrub: &mut F,
) -> Result<(), Stop>
where
    F: FnMut(&mut Run<'_>, &mut Dom, NodeId) -> Result<(), Stop>,
{
    for child in dom.children(node) {
        visit_bottom_up(run, dom, child, scrub)?;
    }
    run.tick()?;
    scrub(run, dom, node)
}

/// `node.replace(html)`: the markup is parsed in the context of the node's parent.
pub fn replace_with_html(
    dom: &mut Dom,
    node: NodeId,
    html: &str,
    limits: &Limits,
) -> Result<(), Stop> {
    // Nokogiri raises for a node without a parent; leave that to the Ruby implementation.
    let parent = dom.parent(node).ok_or(Fallback::ParserState)?;

    let fragment = if dom.kind(parent) == Kind::Fragment {
        parse_fragment(dom, html, &Context::BODY, limits)?
    } else {
        let name = dom.name(parent).to_owned();
        let in_form = dom.self_or_ancestor_named(parent, "form");
        parse_fragment(
            dom,
            html,
            &Context {
                name: &name,
                in_form,
            },
            limits,
        )?
    };

    for child in dom.children(fragment) {
        dom.insert_before(node, child);
    }
    dom.unlink(node);
    Ok(())
}

/// `HtmlSanitizer::Scrubber::TagRemove`
pub fn tag_remove(
    run: &mut Run<'_>,
    dom: &mut Dom,
    root: NodeId,
    matches: &dyn Fn(&Config, &str) -> bool,
) -> Result<(), Stop> {
    top_down(run, dom, root, &mut |run, dom, node| {
        if !matches(run.config, dom.name(node)) {
            return Ok(Flow::Continue);
        }
        dom.unlink(node);
        Ok(Flow::Stop)
    })
}

/// `HtmlSanitizer::Scrubber::QuoteContent`
pub fn quote_content(run: &mut Run<'_>, dom: &mut Dom, root: NodeId) -> Result<(), Stop> {
    if run.config.tags_quote_content.is_empty() {
        return Ok(());
    }
    top_down(run, dom, root, &mut |run, dom, node| {
        if !run.config.tags_quote_content.contains(dom.name(node)) {
            return Ok(Flow::Continue);
        }
        let decoded = text::html_decode(&dom.content(node));
        let replacement = dom.new_text(decoded);
        dom.insert_after(node, replacement);
        dom.unlink(node);
        Ok(Flow::Stop)
    })
}
