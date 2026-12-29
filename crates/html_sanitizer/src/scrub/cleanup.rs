//! `HtmlSanitizer::Scrubber::Cleanup`: normalizes whitespace in text nodes.

use super::{Flow, Run, top_down};
use crate::Stop;
use crate::dom::{Dom, Kind, NodeId};
use crate::text::{is_space, strip};

pub fn scrub(run: &mut Run<'_>, dom: &mut Dom, root: NodeId) -> Result<(), Stop> {
    top_down(run, dom, root, &mut |_run, dom, node| {
        scrub_node(dom, node);
        Ok(Flow::Continue)
    })
}

fn scrub_node(dom: &mut Dom, node: NodeId) {
    if dom.kind(node) != Kind::Text {
        return;
    }
    if dom
        .parent(node)
        .is_some_and(|parent| matches!(dom.name(parent), "pre" | "code"))
    {
        return;
    }

    let content = remove_space_if_needed(&dom.nodes[node].text);
    let content = strip_if_needed_previous(dom, node, content);
    let content = strip_if_needed_next(dom, node, content);
    dom.nodes[node].text = content;
}

fn space_or_nl(string: &str) -> bool {
    string == " " || string == "\n"
}

fn div_or_p(dom: &Dom, node: NodeId) -> bool {
    matches!(dom.name(node), "div" | "p")
}

/// Multiple line breaks become two, all other whitespace a single space.
fn remove_space_if_needed(content: &str) -> String {
    if space_or_nl(content) {
        return content.to_owned();
    }

    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(start) = rest.find(is_space) {
        out.push_str(&rest[..start]);
        let run_length = rest[start..]
            .find(|c| !is_space(c))
            .unwrap_or(rest.len() - start);
        let spaces = &rest[start..start + run_length];
        out.push_str(if spaces.contains("\n\n") { "\n\n" } else { " " });
        rest = &rest[start + run_length..];
    }
    out.push_str(rest);
    out
}

fn strip_if_needed_previous(dom: &Dom, node: NodeId, content: String) -> String {
    match dom.prev(node) {
        Some(previous) if div_or_p(dom, previous) => strip(&content).to_owned(),
        _ => content,
    }
}

fn strip_if_needed_next(dom: &Dom, node: NodeId, content: String) -> String {
    let Some(parent) = dom.parent(node) else {
        return content;
    };
    if dom.prev(node).is_some() {
        return content;
    }
    if dom
        .next(node)
        .is_some_and(|next| !matches!(dom.name(next), "div" | "p" | "br"))
    {
        return content;
    }
    if !div_or_p(dom, parent) || space_or_nl(&content) {
        return content;
    }

    strip(&content).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapses_whitespace() {
        assert_eq!(
            remove_space_if_needed("a \t b\n\n\nc\u{A0}\nd"),
            "a b\n\nc d"
        );
        assert_eq!(remove_space_if_needed(" "), " ");
        assert_eq!(remove_space_if_needed("\n"), "\n");
        assert_eq!(remove_space_if_needed("\n "), " ");
        assert_eq!(remove_space_if_needed(""), "");
    }
}
