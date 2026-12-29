//! Serialization as Nokogiri does it for HTML5 documents (`html_standard_serialize`).

use crate::dom::{Dom, Kind, NodeId};

const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "basefont", "bgsound", "br", "col", "embed", "frame", "hr", "img", "input",
    "keygen", "link", "meta", "param", "source", "track", "wbr",
];

const UNESCAPED_TEXT_ELEMENTS: &[&str] = &[
    "style",
    "script",
    "xmp",
    "iframe",
    "noembed",
    "noframes",
    "plaintext",
];

/// `fragment.to_html`: the serialized children of a fragment or element.
pub fn serialize_children(dom: &Dom, id: NodeId) -> String {
    let mut out = String::new();
    write_children(dom, id, &mut out);
    out
}

/// `node.to_s`: the serialized node itself.
pub fn serialize_node(dom: &Dom, id: NodeId) -> String {
    let mut out = String::new();
    write_node(dom, id, &mut out);
    out
}

fn write_children(dom: &Dom, id: NodeId, out: &mut String) {
    let mut cur = dom.first_child(id);
    while let Some(child) = cur {
        write_node(dom, child, out);
        cur = dom.next(child);
    }
}

fn write_node(dom: &Dom, id: NodeId, out: &mut String) {
    let node = &dom.nodes[id];
    match node.kind {
        Kind::Fragment => write_children(dom, id, out),
        Kind::Element => {
            out.push('<');
            out.push_str(&node.name);
            for attr in &node.attrs {
                out.push(' ');
                out.push_str(&attr.name);
                out.push_str("=\"");
                escape(&attr.value, true, out);
                out.push('"');
            }
            out.push('>');
            if !VOID_ELEMENTS.contains(&&*node.name) {
                write_children(dom, id, out);
                out.push_str("</");
                out.push_str(&node.name);
                out.push('>');
            }
        }
        Kind::Text => {
            let raw = node.parent.is_some_and(|parent| {
                let parent = &dom.nodes[parent];
                parent.kind == Kind::Element && UNESCAPED_TEXT_ELEMENTS.contains(&&*parent.name)
            });
            if raw {
                out.push_str(&node.text);
            } else {
                escape(&node.text, false, out);
            }
        }
        Kind::Comment => {
            out.push_str("<!--");
            out.push_str(&node.text);
            out.push_str("-->");
        }
    }
}

fn escape(text: &str, attribute: bool, out: &mut String) {
    let mut start = 0;
    for (index, ch) in text.char_indices() {
        let replacement = match ch {
            '&' => "&amp;",
            '\u{A0}' => "&nbsp;",
            '"' if attribute => "&quot;",
            '<' => "&lt;",
            '>' => "&gt;",
            _ => continue,
        };
        out.push_str(&text[start..index]);
        out.push_str(replacement);
        start = index + ch.len_utf8();
    }
    out.push_str(&text[start..]);
}
