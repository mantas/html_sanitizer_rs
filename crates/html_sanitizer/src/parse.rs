//! HTML fragment parsing into the arena DOM.
//!
//! The tree has to come out exactly as Nokogiri's HTML5 parser (Gumbo) builds it,
//! so everything known to be built differently is reported as a reason to fall
//! back to the Ruby implementation instead of being approximated.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use html5ever::interface::tree_builder::{
    ElemName, ElementFlags, NodeOrText, QuirksMode, TreeSink,
};
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{BufferQueue, Tokenizer, TokenizerOpts};
use html5ever::tree_builder::{TreeBuilder, TreeBuilderOpts};
use html5ever::{Attribute, LocalName, Namespace, QualName, TokenizerResult, ns};

use crate::Fallback;
use crate::dom::{Attr, Dom, Kind, NodeId};
use crate::start_tags::{Outcome, StartTags};

/// The limits of Nokogiri's HTML5 parser, which raises beyond them. The Ruby
/// implementation deals with that on its own, so anything near them is declined.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_tree_depth: usize,
    pub max_attributes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_tree_depth: 400,
            max_attributes: 400,
        }
    }
}

impl Limits {
    fn depth(&self, irregular: bool) -> usize {
        if irregular {
            // With foster parenting or the adoption agency algorithm involved, the parser's
            // stack of open elements can be up to four times deeper than the resulting tree.
            (self.max_tree_depth / 4).saturating_sub(5)
        } else {
            self.max_tree_depth.saturating_sub(10)
        }
    }

    /// Duplicate attributes count for Nokogiri's limit, but are gone by the time the
    /// tree is built, hence the distance to it.
    fn attributes(&self) -> usize {
        self.max_attributes / 2
    }
}

/// Elements for which Nokogiri's parser builds another tree than html5ever: its `select`
/// follows an older revision of the standard, and it does not count `main` and `isindex`
/// among the special elements, which changes how misnested tags around them are closed.
const PARSED_DIFFERENTLY: [&str; 3] = ["select", "main", "isindex"];

const CHUNK_SIZE: usize = 2048;

#[derive(Debug)]
struct ElementName {
    ns: Namespace,
    local: LocalName,
}

impl ElemName for ElementName {
    fn ns(&self) -> &Namespace {
        &self.ns
    }

    fn local_name(&self) -> &LocalName {
        &self.local
    }
}

#[derive(Default)]
struct Stats {
    fallback: Option<Fallback>,
    irregular: bool,
}

struct Sink {
    dom: RefCell<Dom>,
    document: NodeId,
    /// Namespace per node created by this parse, indexed by `id - base`.
    namespaces: RefCell<Vec<Namespace>>,
    base: usize,
    /// Depth per node created by this parse, indexed by `id - base`. It is not kept up
    /// to date when nodes move, and only serves to stop early on a hopelessly deep tree.
    depths: RefCell<Vec<usize>>,
    max_tree_depth: usize,
    max_attributes: usize,
    stats: RefCell<Stats>,
    /// Set together with the first fallback, for the loop that feeds the parser.
    declined: Rc<Cell<bool>>,
}

impl Sink {
    fn remember_namespace(&self, id: NodeId, namespace: Namespace) {
        let mut namespaces = self.namespaces.borrow_mut();
        let index = id - self.base;
        if namespaces.len() <= index {
            namespaces.resize(index + 1, ns!(html));
        }
        namespaces[index] = namespace;
    }

    fn fall_back(&self, reason: Fallback) {
        self.stats.borrow_mut().fallback.get_or_insert(reason);
        self.declined.set(true);
    }

    fn remember_depth(&self, parent: NodeId, child: NodeId) {
        let mut depths = self.depths.borrow_mut();
        let depth = parent
            .checked_sub(self.base)
            .and_then(|index| depths.get(index))
            .copied()
            .unwrap_or(0)
            + 1;
        let Some(index) = child.checked_sub(self.base) else {
            return;
        };
        if depths.len() <= index {
            depths.resize(index + 1, 0);
        }
        depths[index] = depth;
        drop(depths);

        // The synthetic `html` element counts as a level here.
        if depth > self.max_tree_depth + 1 {
            self.fall_back(Fallback::TooDeep);
        }
    }

    fn append_text(&self, parent: NodeId, text: &str) {
        let mut dom = self.dom.borrow_mut();
        if let Some(last) = dom.last_child(parent)
            && dom.is_text(last)
        {
            dom.nodes[last].text.push_str(text);
            return;
        }
        let node = dom.new_text(text.to_owned());
        dom.append(parent, node);
    }
}

impl TreeSink for Sink {
    type Handle = NodeId;
    type Output = (Dom, Option<Fallback>, bool);
    type ElemName<'a> = ElementName;

    fn finish(self) -> Self::Output {
        let stats = self.stats.into_inner();
        (self.dom.into_inner(), stats.fallback, stats.irregular)
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> NodeId {
        self.document
    }

    fn elem_name<'a>(&'a self, target: &'a NodeId) -> ElementName {
        let namespaces = self.namespaces.borrow();
        ElementName {
            ns: namespaces
                .get(*target - self.base)
                .cloned()
                .unwrap_or(ns!(html)),
            local: self.dom.borrow().nodes[*target].name.clone(),
        }
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> NodeId {
        if name.ns != ns!(html) {
            self.fall_back(Fallback::ForeignContent);
        } else if flags.template || &*name.local == "template" {
            self.fall_back(Fallback::Template);
        } else if PARSED_DIFFERENTLY.contains(&&*name.local) {
            self.fall_back(Fallback::UnsupportedElement);
        }
        if attrs.len() > self.max_attributes {
            self.fall_back(Fallback::TooManyAttributes);
        }

        let attrs = attrs
            .into_iter()
            .map(|a| Attr {
                name: a.name.local,
                value: String::from(&*a.value),
            })
            .collect();
        let id = self.dom.borrow_mut().new_element(name.local, attrs);
        self.remember_namespace(id, name.ns);
        id
    }

    fn create_comment(&self, text: StrTendril) -> NodeId {
        self.dom.borrow_mut().new_comment(String::from(&*text))
    }

    fn create_pi(&self, _target: StrTendril, data: StrTendril) -> NodeId {
        self.dom.borrow_mut().new_comment(String::from(&*data))
    }

    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        match child {
            NodeOrText::AppendNode(node) => {
                self.dom.borrow_mut().append(*parent, node);
                self.remember_depth(*parent, node);
            }
            NodeOrText::AppendText(text) => self.append_text(*parent, &text),
        }
    }

    fn append_based_on_parent_node(
        &self,
        element: &NodeId,
        prev_element: &NodeId,
        child: NodeOrText<NodeId>,
    ) {
        let has_parent = self.dom.borrow().parent(*element).is_some();
        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.stats.borrow_mut().irregular = true;
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(
        &self,
        _name: StrTendril,
        _public_id: StrTendril,
        _system_id: StrTendril,
    ) {
    }

    fn get_template_contents(&self, target: &NodeId) -> NodeId {
        *target
    }

    fn same_node(&self, x: &NodeId, y: &NodeId) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &NodeId, new_node: NodeOrText<NodeId>) {
        self.stats.borrow_mut().irregular = true;
        let mut dom = self.dom.borrow_mut();
        match new_node {
            NodeOrText::AppendNode(node) => dom.insert_before(*sibling, node),
            NodeOrText::AppendText(text) => {
                if let Some(prev) = dom.prev(*sibling)
                    && dom.is_text(prev)
                {
                    dom.nodes[prev].text.push_str(&text);
                    return;
                }
                let node = dom.new_text(String::from(&*text));
                dom.insert_before(*sibling, node);
            }
        }
    }

    fn add_attrs_if_missing(&self, target: &NodeId, attrs: Vec<Attribute>) {
        let mut dom = self.dom.borrow_mut();
        for attr in attrs {
            if dom.attr(*target, &attr.name.local).is_none() {
                dom.nodes[*target].attrs.push(Attr {
                    name: attr.name.local,
                    value: String::from(&*attr.value),
                });
            }
        }
    }

    fn remove_from_parent(&self, target: &NodeId) {
        self.stats.borrow_mut().irregular = true;
        self.dom.borrow_mut().unlink(*target);
    }

    fn reparent_children(&self, node: &NodeId, new_parent: &NodeId) {
        self.stats.borrow_mut().irregular = true;
        let mut dom = self.dom.borrow_mut();
        for child in dom.children(*node) {
            dom.append(*new_parent, child);
        }
    }
}

/// The element a fragment is parsed "in context" of.
pub struct Context<'a> {
    pub name: &'a str,
    /// Whether the context element is, or is inside of, a `form` element.
    pub in_form: bool,
}

impl Context<'_> {
    /// What `Loofah.html5_fragment` uses, and equivalent to a fragment node as context.
    pub const BODY: Context<'static> = Context {
        name: "body",
        in_form: false,
    };
}

/// Parses `html` as a fragment and returns the fragment node holding the result.
pub fn parse_fragment(
    dom: &mut Dom,
    html: &str,
    context: &Context<'_>,
    limits: &Limits,
) -> Result<NodeId, Fallback> {
    // Nokogiri drops a leading byte order mark before parsing.
    let html = html.strip_prefix('\u{FEFF}').unwrap_or(html);

    let nodes = dom.nodes.len();
    match parse(dom, html, context, limits, false)? {
        Some(root) => Ok(root),
        None => {
            dom.nodes.truncate(nodes);
            parse(dom, html, context, limits, true)?.ok_or(Fallback::ParserState)
        }
    }
}

/// `None` if a start tag has to be read from the input, which takes `by_character`.
fn parse(
    dom: &mut Dom,
    html: &str,
    context: &Context<'_>,
    limits: &Limits,
    by_character: bool,
) -> Result<Option<NodeId>, Fallback> {
    let mut owned = std::mem::take(dom);
    let document = owned.new_fragment();
    let context_element = owned.new_element(LocalName::from(context.name), Vec::new());
    let form_element = context
        .in_form
        .then(|| owned.new_element(LocalName::from("form"), Vec::new()));
    let base = document;

    let declined = Rc::new(Cell::new(false));
    let sink = Sink {
        dom: RefCell::new(owned),
        document,
        namespaces: RefCell::new(Vec::new()),
        base,
        depths: RefCell::new(Vec::new()),
        max_tree_depth: limits.max_tree_depth,
        max_attributes: limits.attributes(),
        stats: RefCell::new(Stats::default()),
        declined: Rc::clone(&declined),
    };

    let tree_builder = TreeBuilder::new_for_fragment(
        sink,
        context_element,
        form_element,
        TreeBuilderOpts {
            scripting_enabled: false,
            quirks_mode: QuirksMode::NoQuirks,
            ..TreeBuilderOpts::default()
        },
    );
    let options = TokenizerOpts {
        // html5ever drops a byte order mark at the start of every chunk it resumes with,
        // which includes the text after a script element. The leading one is removed above.
        discard_bom: false,
        initial_state: Some(tree_builder.tokenizer_state_for_context_elem(false)),
        ..TokenizerOpts::default()
    };
    let tokenizer = Tokenizer::new(
        StartTags::new(tree_builder, by_character.then_some(html)),
        options,
    );

    let queue = BufferQueue::default();
    let feed = |piece: &str| {
        queue.push_back(StrTendril::from_slice(piece));
        // It returns early at the end of a script and at an encoding declaration.
        while !matches!(tokenizer.feed(&queue), TokenizerResult::Done) {}
    };
    let stopped = || declined.get() || tokenizer.sink.outcome.get().is_some();

    if by_character {
        for (position, character) in html.char_indices() {
            if stopped() {
                break;
            }
            tokenizer.sink.position.set(position);
            feed(&html[position..position + character.len_utf8()]);
        }
    } else {
        // Fed in pieces, so that parsing ends soon after the sink declined the input:
        // deeply nested markup is slow to parse, and declined all the same.
        let mut rest = html;
        while !rest.is_empty() && !stopped() {
            let mut end = rest.len().min(CHUNK_SIZE);
            while !rest.is_char_boundary(end) {
                end += 1;
            }
            let (chunk, tail) = rest.split_at(end);
            feed(chunk);
            rest = tail;
        }
    }
    tokenizer.end();

    let outcome = tokenizer.sink.outcome.get();
    let (parsed, fallback, irregular) = tokenizer.sink.tree_builder.sink.finish();
    *dom = parsed;

    if let Some(reason) = fallback {
        return Err(reason);
    }
    match outcome {
        Some(Outcome::NeedsSource) => return Ok(None),
        Some(Outcome::Unknown) => return Err(Fallback::TooManyAttributes),
        None => {}
    }

    // The parser hangs everything below a synthetic `html` element; it becomes the fragment.
    let root = dom.first_child(document).ok_or(Fallback::ParserState)?;
    dom.unlink(root);
    let node = &mut dom.nodes[root];
    node.kind = Kind::Fragment;
    node.name = LocalName::from("#document-fragment");
    node.attrs.clear();

    if depth_exceeds(dom, root, limits.depth(irregular)) {
        return Err(Fallback::TooDeep);
    }

    Ok(Some(root))
}

/// Whether any element sits deeper than `limit` levels below `root`.
fn depth_exceeds(dom: &Dom, root: NodeId, limit: usize) -> bool {
    let mut depth = 0usize;
    let mut cur = dom.first_child(root);
    let mut current_depth = 1usize;
    while let Some(node) = cur {
        if dom.kind(node) == Kind::Element {
            depth = depth.max(current_depth);
            if depth > limit {
                return true;
            }
        }
        if let Some(child) = dom.first_child(node) {
            cur = Some(child);
            current_depth += 1;
            continue;
        }
        let mut up = node;
        loop {
            if let Some(next) = dom.next(up) {
                cur = Some(next);
                break;
            }
            match dom.parent(up) {
                Some(parent) if parent != root => {
                    up = parent;
                    current_depth -= 1;
                }
                _ => {
                    cur = None;
                    break;
                }
            }
        }
    }
    false
}
