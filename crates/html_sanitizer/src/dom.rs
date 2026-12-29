//! A small arena DOM with the handful of operations the scrubbers need.
//!
//! Nodes are never freed: a removed node is only unlinked, like a Nokogiri node
//! that a Ruby object still points to, so traversals may keep visiting it.

use html5ever::LocalName;

pub type NodeId = usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Fragment,
    Element,
    Text,
    Comment,
}

#[derive(Clone, Debug)]
pub struct Attr {
    pub name: LocalName,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    /// The name Nokogiri reports: the tag name, `text`, `comment` or `#document-fragment`.
    pub name: LocalName,
    /// Content of a text or comment node.
    pub text: String,
    pub attrs: Vec<Attr>,
    pub parent: Option<NodeId>,
    pub prev: Option<NodeId>,
    pub next: Option<NodeId>,
    pub first_child: Option<NodeId>,
    pub last_child: Option<NodeId>,
}

#[derive(Default)]
pub struct Dom {
    pub nodes: Vec<Node>,
}

impl Dom {
    pub fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    fn push(&mut self, kind: Kind, name: LocalName, text: String, attrs: Vec<Attr>) -> NodeId {
        self.nodes.push(Node {
            kind,
            name,
            text,
            attrs,
            parent: None,
            prev: None,
            next: None,
            first_child: None,
            last_child: None,
        });
        self.nodes.len() - 1
    }

    pub fn new_fragment(&mut self) -> NodeId {
        self.push(
            Kind::Fragment,
            LocalName::from("#document-fragment"),
            String::new(),
            Vec::new(),
        )
    }

    pub fn new_element(&mut self, name: LocalName, attrs: Vec<Attr>) -> NodeId {
        self.push(Kind::Element, name, String::new(), attrs)
    }

    pub fn new_text(&mut self, text: String) -> NodeId {
        self.push(Kind::Text, LocalName::from("text"), text, Vec::new())
    }

    pub fn new_comment(&mut self, text: String) -> NodeId {
        self.push(Kind::Comment, LocalName::from("comment"), text, Vec::new())
    }

    pub fn kind(&self, id: NodeId) -> Kind {
        self.nodes[id].kind
    }

    pub fn name(&self, id: NodeId) -> &str {
        &self.nodes[id].name
    }

    pub fn is_text(&self, id: NodeId) -> bool {
        self.nodes[id].kind == Kind::Text
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }

    pub fn prev(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].prev
    }

    pub fn next(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].next
    }

    pub fn first_child(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].first_child
    }

    pub fn last_child(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].last_child
    }

    /// A snapshot of the children, as `Nokogiri::XML::Node#children` returns one.
    pub fn children(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut cur = self.nodes[id].first_child;
        while let Some(c) = cur {
            out.push(c);
            cur = self.nodes[c].next;
        }
        out
    }

    pub fn has_children(&self, id: NodeId) -> bool {
        self.nodes[id].first_child.is_some()
    }

    pub fn has_one_child(&self, id: NodeId) -> bool {
        let node = &self.nodes[id];
        node.first_child.is_some() && node.first_child == node.last_child
    }

    pub fn unlink(&mut self, id: NodeId) {
        let (parent, prev, next) = {
            let n = &self.nodes[id];
            (n.parent, n.prev, n.next)
        };
        if let Some(p) = prev {
            self.nodes[p].next = next;
        } else if let Some(par) = parent {
            self.nodes[par].first_child = next;
        }
        if let Some(n) = next {
            self.nodes[n].prev = prev;
        } else if let Some(par) = parent {
            self.nodes[par].last_child = prev;
        }
        let n = &mut self.nodes[id];
        n.parent = None;
        n.prev = None;
        n.next = None;
    }

    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        self.unlink(child);
        let last = self.nodes[parent].last_child;
        self.nodes[child].parent = Some(parent);
        self.nodes[child].prev = last;
        match last {
            Some(l) => self.nodes[l].next = Some(child),
            None => self.nodes[parent].first_child = Some(child),
        }
        self.nodes[parent].last_child = Some(child);
    }

    /// Inserts `new` as the previous sibling of `sibling`. Text nodes are not merged,
    /// which is what libxml2 2.13 does for sibling insertion.
    pub fn insert_before(&mut self, sibling: NodeId, new: NodeId) {
        self.unlink(new);
        let parent = self.nodes[sibling].parent;
        let prev = self.nodes[sibling].prev;
        self.nodes[new].parent = parent;
        self.nodes[new].prev = prev;
        self.nodes[new].next = Some(sibling);
        self.nodes[sibling].prev = Some(new);
        match prev {
            Some(p) => self.nodes[p].next = Some(new),
            None => {
                if let Some(par) = parent {
                    self.nodes[par].first_child = Some(new);
                }
            }
        }
    }

    pub fn insert_after(&mut self, sibling: NodeId, new: NodeId) {
        self.unlink(new);
        let parent = self.nodes[sibling].parent;
        let next = self.nodes[sibling].next;
        self.nodes[new].parent = parent;
        self.nodes[new].next = next;
        self.nodes[new].prev = Some(sibling);
        self.nodes[sibling].next = Some(new);
        match next {
            Some(n) => self.nodes[n].prev = Some(new),
            None => {
                if let Some(par) = parent {
                    self.nodes[par].last_child = Some(new);
                }
            }
        }
    }

    /// `node[name]`: only elements carry attributes.
    pub fn attr(&self, id: NodeId, name: &str) -> Option<&str> {
        self.nodes[id]
            .attrs
            .iter()
            .find(|a| &*a.name == name)
            .map(|a| a.value.as_str())
    }

    /// `node[name] = value`: replaces in place or appends; ignored on anything but an element.
    pub fn set_attr(&mut self, id: NodeId, name: &str, value: String) {
        let node = &mut self.nodes[id];
        if node.kind != Kind::Element {
            return;
        }
        match node.attrs.iter_mut().find(|a| &*a.name == name) {
            Some(attr) => attr.value = value,
            None => node.attrs.push(Attr {
                name: LocalName::from(name),
                value,
            }),
        }
    }

    pub fn remove_attr(&mut self, id: NodeId, name: &str) {
        let attrs = &mut self.nodes[id].attrs;
        if let Some(pos) = attrs.iter().position(|a| &*a.name == name) {
            attrs.remove(pos);
        }
    }

    pub fn has_attrs(&self, id: NodeId) -> bool {
        !self.nodes[id].attrs.is_empty()
    }

    /// `node.content`: the text of the node and all its descendants, comments left out.
    pub fn content(&self, id: NodeId) -> String {
        let node = &self.nodes[id];
        match node.kind {
            Kind::Text | Kind::Comment => node.text.clone(),
            Kind::Element | Kind::Fragment => {
                let mut out = String::new();
                self.collect_text(id, &mut out);
                out
            }
        }
    }

    fn collect_text(&self, id: NodeId, out: &mut String) {
        let mut cur = self.nodes[id].first_child;
        while let Some(c) = cur {
            let node = &self.nodes[c];
            match node.kind {
                Kind::Text => out.push_str(&node.text),
                Kind::Element | Kind::Fragment => self.collect_text(c, out),
                Kind::Comment => {}
            }
            cur = node.next;
        }
    }

    pub fn has_ancestor_named(&self, id: NodeId, names: &[&str]) -> bool {
        let mut cur = self.nodes[id].parent;
        while let Some(p) = cur {
            if names.contains(&&*self.nodes[p].name) {
                return true;
            }
            cur = self.nodes[p].parent;
        }
        false
    }

    /// True if the node or one of its ancestors is an element with the given name.
    pub fn self_or_ancestor_named(&self, id: NodeId, name: &str) -> bool {
        let mut cur = Some(id);
        while let Some(n) = cur {
            let node = &self.nodes[n];
            if node.kind == Kind::Element && &*node.name == name {
                return true;
            }
            cur = node.parent;
        }
        false
    }
}
