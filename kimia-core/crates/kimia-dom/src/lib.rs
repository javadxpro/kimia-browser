//! KIMIA DOM tree construction.
//!
//! Turns the token stream of `kimia-html` into a document tree using a
//! simplified insertion-mode machine (before-html, before-head, in-head,
//! after-head, in-body, after-body) following the WHATWG tree
//! construction rules. Implemented behavior:
//!
//!  - implied `<html>`/`<head>`/`<body>` elements are created like the
//!    spec (even for empty input);
//!  - head elements (`title`, `meta`, `script`, …) land in `<head>`
//!    when they appear before body content;
//!  - `<p>` is closed by block-level start tags; `<li>` closes an open
//!    `<li>`, `<dt>`/`<dd>` close each other, headings close an open
//!    heading or `<p>`; a nested `<a>`/`<button>` closes the previous;
//!  - void elements never open; raw-text contents arrive as text from
//!    the tokenizer; `</br>` becomes `<br>` and a stray `</p>` inserts
//!    an empty `<p>` and closes it, as the spec requires;
//!  - misnested end tags close everything up to the matching open
//!    element (implied end tags); unmatched end tags are ignored.
//!
//! Deliberate subset gaps: the adoption-agency algorithm and
//! active-formatting reconstruction (misnested formatting elements are
//! closed early instead of being cloned/reparented), table
//! foster-parenting, `<template>` contents model, and foreign content
//! (SVG/MathML integration points). See kimia-core/README.md.

use kimia_html::{Token, Tokenizer};

/// Index of a node in the document arena.
pub type NodeId = usize;

#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    Document,
    Doctype { name: Option<String> },
    Element {
        name: String,
        attributes: Vec<(String, String)>,
    },
    Text(String),
    Comment(String),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub kind: NodeKind,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
}

/// A parsed document tree in a flat arena.
#[derive(Debug, Clone)]
pub struct Document {
    nodes: Vec<Node>,
    pub root: NodeId,
}

impl Document {
    /// Parses a whole HTML document string into a tree.
    pub fn parse(html: &str) -> Document {
        let mut builder = Builder::new();
        for token in Tokenizer::tokenize(html) {
            if matches!(token, Token::Eof) {
                break;
            }
            builder.process(token);
        }
        builder.finish();
        Document {
            nodes: builder.nodes,
            root: builder.root,
        }
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }

    /// The `<html>` element, if present.
    pub fn document_element(&self) -> Option<NodeId> {
        self.nodes[self.root]
            .children
            .iter()
            .copied()
            .find(|&id| matches!(self.nodes[id].kind, NodeKind::Element { .. }))
    }

    /// Element tag name for an element node.
    pub fn element_name(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id].kind {
            NodeKind::Element { name, .. } => Some(name),
            _ => None,
        }
    }

    /// Attribute value by (lowercased) name.
    pub fn get_attribute(&self, id: NodeId, name: &str) -> Option<&str> {
        match &self.nodes[id].kind {
            NodeKind::Element { attributes, .. } => attributes
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str()),
            _ => None,
        }
    }

    /// All node ids in document (pre-order) order, including the root.
    fn preorder(&self) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut stack = vec![self.root];
        while let Some(id) = stack.pop() {
            out.push(id);
            for &child in self.nodes[id].children.iter().rev() {
                stack.push(child);
            }
        }
        out
    }

    /// All elements with the given tag name, in document order.
    pub fn elements_named(&self, name: &str) -> Vec<NodeId> {
        self.preorder()
            .into_iter()
            .filter(|&id| self.element_name(id) == Some(name))
            .collect()
    }

    /// First element whose `id` attribute equals `id_value`.
    pub fn get_element_by_id(&self, id_value: &str) -> Option<NodeId> {
        self.preorder()
            .into_iter()
            .find(|&id| self.get_attribute(id, "id") == Some(id_value))
    }

    /// Concatenated text of a subtree (comments excluded, like the
    /// DOM `textContent` getter).
    pub fn text_content(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.collect_text(id, &mut out);
        out
    }

    fn collect_text(&self, id: NodeId, out: &mut String) {
        match &self.nodes[id].kind {
            NodeKind::Text(text) => out.push_str(text),
            NodeKind::Comment(_) => {}
            _ => {
                for &child in &self.nodes[id].children {
                    self.collect_text(child, out);
                }
            }
        }
    }

    /// Text of the first `<title>` element, if any.
    pub fn title(&self) -> Option<String> {
        self.elements_named("title")
            .first()
            .map(|&id| self.text_content(id))
    }

    /// `href` values of all `<a>` elements, in document order.
    pub fn links(&self) -> Vec<String> {
        self.elements_named("a")
            .iter()
            .filter_map(|&id| self.get_attribute(id, "href").map(|s| s.to_string()))
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    BeforeHtml,
    BeforeHead,
    InHead,
    AfterHead,
    InBody,
    AfterBody,
}

const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
    "source", "track", "wbr",
];

/// Start tags that close an open `<p>` element (WHATWG "in body"
/// closes-a-p-element list, subset).
const P_CLOSERS: &[&str] = &[
    "address", "article", "aside", "blockquote", "details", "div", "dl", "fieldset",
    "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header",
    "hgroup", "hr", "main", "menu", "nav", "ol", "p", "pre", "section", "table", "ul",
];

const HEADINGS: &[&str] = &["h1", "h2", "h3", "h4", "h5", "h6"];

/// Elements that belong in `<head>` when seen before body content.
const HEAD_ELEMENTS: &[&str] = &[
    "base", "link", "meta", "title", "style", "script", "noscript", "template",
];

fn is_whitespace_only(text: &str) -> bool {
    text.chars()
        .all(|c| matches!(c, '\t' | '\n' | '\x0C' | '\r' | ' '))
}

struct Builder {
    nodes: Vec<Node>,
    root: NodeId,
    stack: Vec<NodeId>,
    html: Option<NodeId>,
    head: Option<NodeId>,
    body: Option<NodeId>,
    mode: Mode,
}

impl Builder {
    fn new() -> Self {
        Builder {
            nodes: vec![Node {
                kind: NodeKind::Document,
                parent: None,
                children: Vec::new(),
            }],
            root: 0,
            stack: Vec::new(),
            html: None,
            head: None,
            body: None,
            mode: Mode::BeforeHtml,
        }
    }

    fn append_node(&mut self, parent: NodeId, kind: NodeKind) -> NodeId {
        let id = self.nodes.len();
        self.nodes.push(Node {
            kind,
            parent: Some(parent),
            children: Vec::new(),
        });
        self.nodes[parent].children.push(id);
        id
    }

    fn append_element(
        &mut self,
        parent: NodeId,
        name: &str,
        attributes: Vec<(String, String)>,
    ) -> NodeId {
        self.append_node(
            parent,
            NodeKind::Element {
                name: name.to_string(),
                attributes,
            },
        )
    }

    fn append_text_to(&mut self, parent: NodeId, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(&last) = self.nodes[parent].children.last() {
            if let NodeKind::Text(existing) = &mut self.nodes[last].kind {
                existing.push_str(text);
                return;
            }
        }
        self.append_node(parent, NodeKind::Text(text.to_string()));
    }

    fn element_name(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id].kind {
            NodeKind::Element { name, .. } => Some(name),
            _ => None,
        }
    }

    fn current(&self) -> NodeId {
        self.stack.last().copied().unwrap_or(self.root)
    }

    fn ensure_html(&mut self, attributes: Vec<(String, String)>) -> NodeId {
        if let Some(html) = self.html {
            return html;
        }
        let html = self.append_element(self.root, "html", attributes);
        self.html = Some(html);
        if !self.stack.contains(&html) {
            self.stack.push(html);
        }
        html
    }

    fn ensure_head(&mut self, attributes: Vec<(String, String)>) -> NodeId {
        let html = self.ensure_html(Vec::new());
        if let Some(head) = self.head {
            return head;
        }
        let head = self.append_element(html, "head", attributes);
        self.head = Some(head);
        head
    }

    fn ensure_body(&mut self, attributes: Vec<(String, String)>) -> NodeId {
        let html = self.ensure_html(Vec::new());
        if let Some(body) = self.body {
            return body;
        }
        let body = self.append_element(html, "body", attributes);
        self.body = Some(body);
        body
    }

    /// Creates (if needed) and opens the head element.
    fn open_head(&mut self) {
        let head = self.ensure_head(Vec::new());
        if !self.stack.contains(&head) {
            self.stack.push(head);
        }
        self.mode = Mode::InHead;
    }

    fn close_head(&mut self) {
        if let Some(head) = self.head {
            if let Some(pos) = self.stack.iter().position(|&id| id == head) {
                self.stack.truncate(pos);
            }
        }
        self.mode = Mode::AfterHead;
    }

    fn insert_element(
        &mut self,
        name: &str,
        attributes: Vec<(String, String)>,
        push: bool,
    ) -> NodeId {
        let parent = self.current();
        self.insert_into(parent, name, attributes, push)
    }

    fn insert_into(
        &mut self,
        parent: NodeId,
        name: &str,
        attributes: Vec<(String, String)>,
        push: bool,
    ) -> NodeId {
        let id = self.append_element(parent, name, attributes);
        if push {
            self.stack.push(id);
        }
        id
    }

    fn stack_contains_element(&self, name: &str) -> bool {
        self.stack
            .iter()
            .any(|&id| self.element_name(id) == Some(name))
    }

    /// Pops the stack up to and including the nearest open element
    /// with this name. Returns whether one was open.
    fn pop_through_element(&mut self, name: &str) -> bool {
        if let Some(pos) = self
            .stack
            .iter()
            .rposition(|&id| self.element_name(id) == Some(name))
        {
            self.stack.truncate(pos);
            true
        } else {
            false
        }
    }

    fn close_p(&mut self) {
        self.pop_through_element("p");
    }

    /// Closes an open list item: scans the stack from the top for one
    /// of `targets`, stopping at `boundaries`.
    fn close_list_item(&mut self, targets: &[&str], boundaries: &[&str]) {
        let mut found: Option<usize> = None;
        for (idx, &id) in self.stack.iter().enumerate().rev() {
            let name = self.element_name(id).unwrap_or("");
            if targets.contains(&name) {
                found = Some(idx);
                break;
            }
            if boundaries.contains(&name) {
                break;
            }
        }
        if let Some(pos) = found {
            self.stack.truncate(pos);
        }
    }

    fn finish(&mut self) {
        let html = self.ensure_html(Vec::new());
        if self.head.is_none() {
            let head = self.append_element(html, "head", Vec::new());
            self.head = Some(head);
        }
        if self.body.is_none() {
            let body = self.append_element(html, "body", Vec::new());
            self.body = Some(body);
        }
    }

    fn process(&mut self, token: Token) {
        // A token may be reconsumed across several modes
        // (before-html -> before-head -> in-head -> after-head ->
        // in-body); bound the chain generously.
        for _ in 0..8 {
            if !self.step(&token) {
                break;
            }
        }
    }

    /// One insertion-mode step. Returns true to reconsume the token.
    fn step(&mut self, token: &Token) -> bool {
        match self.mode {
            Mode::BeforeHtml => self.step_before_html(token),
            Mode::BeforeHead => self.step_before_head(token),
            Mode::InHead => self.step_in_head(token),
            Mode::AfterHead => self.step_after_head(token),
            Mode::InBody => self.step_in_body(token),
            Mode::AfterBody => self.step_after_body(token),
        }
    }

    fn step_before_html(&mut self, token: &Token) -> bool {
        match token {
            Token::Doctype { name } => {
                let seen = self.nodes[self.root]
                    .children
                    .iter()
                    .any(|&c| matches!(self.nodes[c].kind, NodeKind::Doctype { .. }));
                if !seen {
                    let name = name.clone();
                    self.append_node(self.root, NodeKind::Doctype { name });
                }
                false
            }
            Token::Comment(data) => {
                let data = data.clone();
                self.append_node(self.root, NodeKind::Comment(data));
                false
            }
            Token::Character(text) => {
                if is_whitespace_only(text) {
                    false
                } else {
                    self.ensure_html(Vec::new());
                    self.mode = Mode::BeforeHead;
                    true
                }
            }
            Token::StartTag { name, attributes, .. } if name == "html" => {
                self.ensure_html(attributes.clone());
                self.mode = Mode::BeforeHead;
                false
            }
            Token::StartTag { .. } => {
                self.ensure_html(Vec::new());
                self.mode = Mode::BeforeHead;
                true
            }
            Token::EndTag { name } if matches!(name.as_str(), "head" | "body" | "html" | "br") => {
                self.ensure_html(Vec::new());
                self.mode = Mode::BeforeHead;
                true
            }
            Token::EndTag { .. } | Token::Eof => false,
        }
    }

    fn step_before_head(&mut self, token: &Token) -> bool {
        match token {
            Token::Character(text) => {
                if is_whitespace_only(text) {
                    false
                } else {
                    self.open_head();
                    true
                }
            }
            Token::Comment(data) => {
                let html = self.ensure_html(Vec::new());
                let data = data.clone();
                self.append_node(html, NodeKind::Comment(data));
                false
            }
            Token::StartTag { name, attributes, .. } if name == "head" => {
                let head = self.ensure_head(attributes.clone());
                if !self.stack.contains(&head) {
                    self.stack.push(head);
                }
                self.mode = Mode::InHead;
                false
            }
            Token::StartTag { .. } => {
                self.open_head();
                true
            }
            Token::EndTag { name }
                if matches!(name.as_str(), "head" | "body" | "html" | "br") =>
            {
                self.open_head();
                true
            }
            Token::EndTag { .. } | Token::Doctype { .. } | Token::Eof => false,
        }
    }

    fn step_in_head(&mut self, token: &Token) -> bool {
        match token {
            Token::Character(text) => {
                let in_raw_element = self.stack.last().copied() != self.head;
                if in_raw_element {
                    let parent = self.current();
                    self.append_text_to(parent, text);
                    false
                } else if is_whitespace_only(text) {
                    let head = self.head.unwrap_or(self.root);
                    self.append_text_to(head, text);
                    false
                } else {
                    self.close_head();
                    true
                }
            }
            Token::Comment(data) => {
                let parent = self.current();
                let data = data.clone();
                self.append_node(parent, NodeKind::Comment(data));
                false
            }
            Token::StartTag { name, attributes, .. } => {
                if HEAD_ELEMENTS.contains(&name.as_str()) {
                    let push = !VOID_ELEMENTS.contains(&name.as_str());
                    self.insert_element(name, attributes.clone(), push);
                    false
                } else if name == "head" {
                    false
                } else {
                    self.close_head();
                    true
                }
            }
            Token::EndTag { name } => {
                if name == "head" {
                    self.close_head();
                    false
                } else if matches!(name.as_str(), "body" | "html" | "br") {
                    self.close_head();
                    true
                } else if HEAD_ELEMENTS.contains(&name.as_str()) {
                    self.pop_through_element(name);
                    false
                } else {
                    false
                }
            }
            Token::Doctype { .. } | Token::Eof => false,
        }
    }

    fn step_after_head(&mut self, token: &Token) -> bool {
        match token {
            Token::Character(text) => {
                if is_whitespace_only(text) {
                    false // dropped in this subset (spec cascades to body)
                } else {
                    let body = self.ensure_body(Vec::new());
                    if !self.stack.contains(&body) {
                        self.stack.push(body);
                    }
                    self.mode = Mode::InBody;
                    true
                }
            }
            Token::Comment(data) => {
                let html = self.ensure_html(Vec::new());
                let data = data.clone();
                self.append_node(html, NodeKind::Comment(data));
                false
            }
            Token::StartTag { name, attributes, .. } => {
                if name == "body" {
                    let body = self.ensure_body(attributes.clone());
                    if !self.stack.contains(&body) {
                        self.stack.push(body);
                    }
                    self.mode = Mode::InBody;
                    false
                } else if HEAD_ELEMENTS.contains(&name.as_str()) {
                    // Late head content: appended into the head element
                    // (the spec temporarily re-opens it; same subtree).
                    let head = self.ensure_head(Vec::new());
                    let push = !VOID_ELEMENTS.contains(&name.as_str());
                    self.insert_into(head, name, attributes.clone(), push);
                    false
                } else if name == "html" {
                    false
                } else {
                    let body = self.ensure_body(Vec::new());
                    if !self.stack.contains(&body) {
                        self.stack.push(body);
                    }
                    self.mode = Mode::InBody;
                    true
                }
            }
            Token::EndTag { name }
                if matches!(name.as_str(), "head" | "body" | "html" | "br") =>
            {
                let body = self.ensure_body(Vec::new());
                if !self.stack.contains(&body) {
                    self.stack.push(body);
                }
                self.mode = Mode::InBody;
                true
            }
            Token::EndTag { .. } | Token::Doctype { .. } | Token::Eof => false,
        }
    }

    fn step_in_body(&mut self, token: &Token) -> bool {
        match token {
            Token::Character(text) => {
                let parent = self.current();
                self.append_text_to(parent, text);
                false
            }
            Token::Comment(data) => {
                let parent = self.current();
                let data = data.clone();
                self.append_node(parent, NodeKind::Comment(data));
                false
            }
            Token::Doctype { .. } | Token::Eof => false,
            Token::StartTag { name, attributes, .. } => {
                self.in_body_start_tag(name, attributes.clone());
                false
            }
            Token::EndTag { name } => {
                self.in_body_end_tag(name);
                false
            }
        }
    }

    fn in_body_start_tag(&mut self, name: &str, attributes: Vec<(String, String)>) {
        if name == "html" || name == "body" {
            return;
        }
        if name == "form" && self.stack_contains_element("form") {
            return; // only one open form at a time
        }
        if HEADINGS.contains(&name) {
            self.close_p();
            if let Some(&top) = self.stack.last() {
                if HEADINGS.contains(&self.element_name(top).unwrap_or("")) {
                    self.stack.pop();
                }
            }
            self.insert_element(name, attributes, true);
            return;
        }
        if name == "li" {
            self.close_list_item(&["li"], &["ul", "ol", "html"]);
            self.close_p();
            self.insert_element(name, attributes, true);
            return;
        }
        if name == "dd" || name == "dt" {
            self.close_list_item(&["dd", "dt"], &["dl", "html"]);
            self.close_p();
            self.insert_element(name, attributes, true);
            return;
        }
        if name == "a" && self.stack_contains_element("a") {
            // Simplified adoption agency: close the previous <a>
            // instead of reconstructing formatting elements.
            self.pop_through_element("a");
        }
        if name == "button" && self.stack_contains_element("button") {
            self.pop_through_element("button");
        }
        if name == "option" {
            if let Some(&top) = self.stack.last() {
                if self.element_name(top) == Some("option") {
                    self.stack.pop();
                }
            }
        }
        if P_CLOSERS.contains(&name) {
            self.close_p();
        }
        let push = !VOID_ELEMENTS.contains(&name);
        self.insert_element(name, attributes, push);
    }

    fn in_body_end_tag(&mut self, name: &str) {
        match name {
            "body" | "html" => {
                self.mode = Mode::AfterBody;
            }
            "br" => {
                // `</br>` is treated as a `<br>` start tag.
                self.insert_element("br", Vec::new(), false);
            }
            "p" => {
                if self.stack_contains_element("p") {
                    self.close_p();
                } else {
                    // Spec quirk: insert an empty <p> and close it.
                    self.insert_element("p", Vec::new(), false);
                }
            }
            _ => {
                self.pop_through_element(name);
            }
        }
    }

    fn step_after_body(&mut self, token: &Token) -> bool {
        match token {
            Token::Comment(data) => {
                let html = self.ensure_html(Vec::new());
                let data = data.clone();
                self.append_node(html, NodeKind::Comment(data));
                false
            }
            Token::Character(text) => {
                if is_whitespace_only(text) {
                    if let Some(body) = self.body {
                        self.append_text_to(body, text);
                    }
                    false
                } else {
                    self.mode = Mode::InBody;
                    true
                }
            }
            Token::StartTag { .. } => {
                self.mode = Mode::InBody;
                true
            }
            Token::EndTag { .. } | Token::Doctype { .. } | Token::Eof => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(doc: &Document) -> NodeId {
        doc.elements_named("body").into_iter().next().unwrap()
    }

    fn child_elements(doc: &Document, parent: NodeId) -> Vec<String> {
        doc.node(parent)
            .children
            .iter()
            .filter_map(|&id| doc.element_name(id).map(|s| s.to_string()))
            .collect()
    }

    #[test]
    fn basic_document() {
        let doc = Document::parse("<p>Hello <b>world</b></p>");
        let html = doc.document_element().unwrap();
        assert_eq!(doc.element_name(html), Some("html"));
        assert_eq!(child_elements(&doc, html), vec!["head", "body"]);
        let body = body(&doc);
        assert_eq!(doc.text_content(body), "Hello world");
        let ps = doc.elements_named("p");
        assert_eq!(ps.len(), 1);
        assert_eq!(doc.text_content(ps[0]), "Hello world");
        assert_eq!(doc.elements_named("b").len(), 1);
    }

    #[test]
    fn implied_structure_from_bare_text() {
        let doc = Document::parse("Hello");
        assert_eq!(doc.text_content(body(&doc)), "Hello");
        // Even empty input yields html>head,body like the spec.
        let doc = Document::parse("");
        let html = doc.document_element().unwrap();
        assert_eq!(child_elements(&doc, html), vec!["head", "body"]);
    }

    #[test]
    fn html_attributes_kept() {
        let doc = Document::parse("<html lang=\\"en\\"><body>x</body></html>");
        let html = doc.document_element().unwrap();
        assert_eq!(doc.get_attribute(html, "lang"), Some("en"));
    }

    #[test]
    fn paragraph_autoclose() {
        let doc = Document::parse("<p>one<p>two");
        let ps = doc.elements_named("p");
        assert_eq!(ps.len(), 2);
        assert_eq!(doc.text_content(ps[0]), "one");
        assert_eq!(doc.text_content(ps[1]), "two");
        assert_eq!(doc.node(ps[0]).parent, doc.node(ps[1]).parent);

        let doc = Document::parse("<p>x<div>y</div>");
        assert_eq!(doc.elements_named("p").len(), 1);
        assert_eq!(doc.text_content(doc.elements_named("p")[0]), "x");
        assert_eq!(doc.text_content(doc.elements_named("div")[0]), "y");
        assert_eq!(
            doc.node(doc.elements_named("div")[0]).parent,
            doc.node(doc.elements_named("p")[0]).parent
        );
    }

    #[test]
    fn list_item_autoclose() {
        let doc = Document::parse("<ul><li>a<li>b<li>c</ul>");
        let ul = doc.elements_named("ul")[0];
        assert_eq!(child_elements(&doc, ul), vec!["li", "li", "li"]);
        assert_eq!(doc.text_content(ul), "abc");

        let doc = Document::parse("<dl><dt>t1<dd>d1<dt>t2<dd>d2</dl>");
        let dl = doc.elements_named("dl")[0];
        assert_eq!(child_elements(&doc, dl), vec!["dt", "dd", "dt", "dd"]);
    }

    #[test]
    fn void_elements_never_open() {
        let doc = Document::parse("<p>a<br>b<img src=\\"x\\">c</p>");
        let p = doc.elements_named("p")[0];
        let kinds: Vec<String> = doc
            .node(p)
            .children
            .iter()
            .map(|&id| match &doc.node(id).kind {
                NodeKind::Text(_) => "text".to_string(),
                other => format!("{:?}", other),
            })
            .collect();
        assert_eq!(kinds.len(), 5);
        assert_eq!(doc.text_content(p), "abc");
        let img = doc.elements_named("img")[0];
        assert_eq!(doc.get_attribute(img, "src"), Some("x"));
        assert!(doc.node(img).children.is_empty());
    }

    #[test]
    fn misnested_and_stray_end_tags() {
        let doc = Document::parse("<div><span>x</div>y");
        let div = doc.elements_named("div")[0];
        assert_eq!(doc.text_content(div), "x");
        assert_eq!(doc.text_content(body(&doc)), "xy");

        let doc = Document::parse("a</div>b");
        assert_eq!(doc.text_content(body(&doc)), "ab");

        // Spec quirks: </br> becomes <br>, stray </p> inserts an empty p.
        let doc = Document::parse("<p>a</br>b</p>");
        assert_eq!(doc.elements_named("br").len(), 1);
        let doc = Document::parse("x</p>");
        assert_eq!(doc.elements_named("p").len(), 1);
        assert_eq!(doc.text_content(doc.elements_named("p")[0]), "");
    }

    #[test]
    fn head_elements_and_title() {
        let doc = Document::parse("<title>T &amp; C</title><p>body text");
        assert_eq!(doc.title().as_deref(), Some("T & C"));
        let head = doc.elements_named("head")[0];
        assert_eq!(child_elements(&doc, head), vec!["title"]);
        assert_eq!(doc.text_content(body(&doc)), "body text");
    }

    #[test]
    fn script_content_is_raw_text() {
        let doc = Document::parse("<script>if (a<b) c(\\"</p>\\");</script><p>hi</p>");
        let script = doc.elements_named("script")[0];
        assert_eq!(doc.text_content(script), "if (a<b) c(\\"</p>\\");");
        // The "</p>" inside the script did not create or close anything.
        assert_eq!(doc.elements_named("p").len(), 1);
        assert_eq!(doc.text_content(doc.elements_named("p")[0]), "hi");
    }

    #[test]
    fn doctype_comment_and_queries() {
        let doc = Document::parse(
            "<!DOCTYPE html><!--note--><p id=\\"main\\">x \
             <a href=\\"https://example.com/1\\">one</a> \
             <a href=\\"/2\\">two</a></p>",
        );
        let root_children = &doc.node(doc.root).children;
        assert!(matches!(
            doc.node(root_children[0]).kind,
            NodeKind::Doctype { .. }
        ));
        assert!(matches!(
            doc.node(root_children[1]).kind,
            NodeKind::Comment(_)
        ));
        let p = doc.get_element_by_id("main").unwrap();
        assert_eq!(doc.element_name(p), Some("p"));
        assert_eq!(
            doc.links(),
            vec!["https://example.com/1".to_string(), "/2".to_string()]
        );
    }

    #[test]
    fn nested_anchor_closes_previous() {
        let doc = Document::parse("<a href=\\"/1\\">x<a href=\\"/2\\">y</a>");
        let anchors = doc.elements_named("a");
        assert_eq!(anchors.len(), 2);
        assert_eq!(doc.node(anchors[0]).parent, doc.node(anchors[1]).parent);
        assert_eq!(doc.text_content(anchors[0]), "x");
        assert_eq!(doc.text_content(anchors[1]), "y");
    }

    #[test]
    fn content_after_body_end_goes_to_body() {
        let doc = Document::parse("<body>x</body>y<comment>c</comment>");
        assert!(doc.text_content(body(&doc)).contains('y'));
    }
}
