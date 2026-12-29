//! `HtmlSanitizer::Scrubber::RemoveLastEmptyNode`: removes empty nodes and collapses
//! an element that only wraps another one.

use super::{Run, bottom_up, replace_with_html};
use crate::Stop;
use crate::dom::{Dom, NodeId};
use crate::serialize::{serialize_children, serialize_node};
use crate::text::is_blank;

pub fn scrub(run: &mut Run<'_>, dom: &mut Dom, root: NodeId) -> Result<(), Stop> {
    bottom_up(run, dom, root, &mut scrub_node)
}

fn scrub_node(run: &mut Run<'_>, dom: &mut Dom, node: NodeId) -> Result<(), Stop> {
    if dom.has_children(node) {
        return scrub_children(run, dom, node);
    }

    let config = run.config;
    let name = dom.name(node);
    if !config.remove_empty_nodes.contains(name) && !config.remove_empty_last_nodes.contains(name) {
        return Ok(());
    }
    if !is_blank(&dom.content(node)) || dom.has_attrs(node) {
        return Ok(());
    }

    dom.unlink(node);
    Ok(())
}

fn scrub_children(run: &Run<'_>, dom: &mut Dom, node: NodeId) -> Result<(), Stop> {
    if !dom.has_one_child(node) {
        return Ok(());
    }
    let Some(child) = dom.first_child(node) else {
        return Ok(());
    };

    let same_name = dom.name(node) == dom.name(child);

    if same_name && dom.has_attrs(node) && !dom.has_attrs(child) {
        // The child takes over the attributes and the place of its parent.
        let attrs = dom.nodes[node].attrs.clone();
        for attr in attrs {
            dom.set_attr(child, &attr.name, attr.value);
        }
        let html = serialize_node(dom, child);
        replace_with_html(dom, node, &html, &run.limits)
    } else if (dom.name(node) == "span" || same_name) && !dom.has_attrs(node) {
        let html = serialize_children(dom, node);
        replace_with_html(dom, node, &html, &run.limits)
    } else {
        Ok(())
    }
}
