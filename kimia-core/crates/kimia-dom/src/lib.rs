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
//!    element (implied end tags); unmatched end tags are ignored;
//!  - tables follow the WHATWG table insertion modes (in table,
//!    in caption, in column group, in table body, in row, in cell):
//!    implied `<tbody>`/`<tr>` wrappers are generated, cells and rows
//!    auto-close, and stray content inside a table is foster-parented
//!    out before the table element;
//!  - `<template>` contents live in a DocumentFragment child and are
//!    parsed with simplified template insertion modes; `<select>`
//!    uses the in-select modes (with the in-table variant); a
//!    `<frameset>` replaces an empty body and switches to
//!    in-frameset; an `<image>` start tag becomes `<img>`;
//!  - foreign content (SVG/MathML): adjusted tag/attribute names,
//!    self-closing honored, HTML integration points, and the
//!    breakout start-tag list that closes foreign elements.
//!
//! Deliberate subset gaps: the adoption-agency algorithm and
//! active-formatting reconstruction (misnested formatting elements are
//! closed early instead of being cloned/reparented), exact
//! template-insertion-mode stack fidelity, and some foreign-content
//! integration-point subtleties. See kimia-core/README.md.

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
    /// Contents of a `<template>` element (its sole child).
    DocumentFragment,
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
        self.collect_text(id, &mut out, true);
        out
    }

    fn collect_text(&self, id: NodeId, out: &mut String, is_root: bool) {
        match &self.nodes[id].kind {
            NodeKind::Text(text) => out.push_str(text),
            NodeKind::Comment(_) => {}
            // Non-rendered subtrees never contribute visible text
            // to an ancestor's text — unless the queried node is
            // the script/style element itself.
            NodeKind::Element { name, .. }
                if !is_root && matches!(name.as_str(), "script" | "style" | "template") => {}
            _ => {
                for &child in &self.nodes[id].children {
                    self.collect_text(child, out, false);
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
    InTable,
    InCaption,
    InColumnGroup,
    InTableBody,
    InRow,
    InCell,
    InSelect,
    InSelectInTable,
    InFrameset,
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

/// Formatting elements tracked by the active-formatting list.
const FORMATTING_ELEMENTS: &[&str] = &[
    "a", "b", "big", "code", "em", "font", "i", "nobr", "s", "small", "strike", "strong", "tt",
    "u",
];

/// Elements that push a scope marker onto the active-formatting list.
const MARKER_ELEMENTS: &[&str] = &[
    "applet", "caption", "marquee", "object", "table", "td", "th", "template",
];

/// Start tags that do not trigger formatting reconstruction before
/// insertion (block-level closers and table/select/head machinery).
const NO_RECONSTRUCT_ELEMENTS: &[&str] = &[
    "address", "article", "aside", "blockquote", "details", "div", "dl", "fieldset",
    "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header",
    "hgroup", "hr", "main", "menu", "nav", "ol", "p", "pre", "section", "table", "ul", "li",
    "dd", "dt", "select", "option", "optgroup", "template", "script", "style", "title",
    "textarea", "plaintext", "xmp", "iframe", "noembed", "noframes", "html", "body", "head",
    "base", "link", "meta", "noscript", "frameset", "frame", "caption", "col", "colgroup",
    "tbody", "thead", "tfoot", "tr", "td", "th", "applet", "marquee", "object",
];

/// The WHATWG "special" element category (used by the adoption
/// agency algorithm's furthest-block search).
const SPECIAL_ELEMENTS: &[&str] = &[
    "address", "applet", "area", "article", "aside", "base", "basefont", "bgsound",
    "blockquote", "body", "br", "button", "caption", "center", "col", "colgroup", "dd",
    "details", "dir", "div", "dl", "dt", "embed", "fieldset", "figcaption", "figure",
    "footer", "form", "frame", "frameset", "h1", "h2", "h3", "h4", "h5", "h6", "head",
    "header", "hgroup", "hr", "html", "iframe", "img", "input", "li", "link", "listing",
    "main", "marquee", "menu", "meta", "nav", "noembed", "noframes", "noscript", "object",
    "ol", "p", "param", "plaintext", "pre", "script", "section", "select", "source", "style",
    "summary", "table", "tbody", "td", "template", "textarea", "tfoot", "th", "thead", "title",
    "tr", "track", "ul", "wbr", "xmp", "mi", "mo", "mn", "ms", "mtext", "annotation-xml",
    "foreignObject", "desc",
];

#[derive(Debug, Clone, Copy)]
enum AfeEntry {
    Marker,
    El(NodeId),
}

fn is_whitespace_only(text: &str) -> bool {
    text.chars()
        .all(|c| matches!(c, '\t' | '\n' | '\x0C' | '\r' | ' '))
}


#[derive(Debug, Clone, Copy, PartialEq)]
enum ForeignKind {
    Svg,
    Math,
}

/// Start tags that break out of foreign content (WHATWG "in foreign
/// content" breakout list).
const FOREIGN_BREAKOUT: &[&str] = &[
    "b", "big", "blockquote", "body", "br", "center", "code", "dd", "div", "dl", "dt", "em",
    "embed", "h1", "h2", "h3", "h4", "h5", "h6", "head", "hr", "i", "img", "li", "listing",
    "menu", "meta", "nobr", "ol", "p", "pre", "ruby", "s", "small", "span", "strong", "strike",
    "sub", "sup", "table", "tt", "u", "ul", "var",
];

/// SVG element tag-name adjustments (lowercase token -> proper name).
const SVG_TAG_ADJUSTMENTS: &[(&str, &str)] = &[
    ("altglyph", "altGlyph"),
    ("altglyphdef", "altGlyphDef"),
    ("altglyphitem", "altGlyphItem"),
    ("animatecolor", "animateColor"),
    ("animatemotion", "animateMotion"),
    ("animatetransform", "animateTransform"),
    ("clippath", "clipPath"),
    ("feblend", "feBlend"),
    ("fecolormatrix", "feColorMatrix"),
    ("fecomponenttransfer", "feComponentTransfer"),
    ("fecomposite", "feComposite"),
    ("feconvolvematrix", "feConvolveMatrix"),
    ("fediffuselighting", "feDiffuseLighting"),
    ("fedisplacementmap", "feDisplacementMap"),
    ("fedistantlight", "feDistantLight"),
    ("fedropshadow", "feDropShadow"),
    ("feflood", "feFlood"),
    ("fefunca", "feFuncA"),
    ("fefuncb", "feFuncB"),
    ("fefuncg", "feFuncG"),
    ("fefuncr", "feFuncR"),
    ("fegaussianblur", "feGaussianBlur"),
    ("feimage", "feImage"),
    ("femerge", "feMerge"),
    ("femergenode", "feMergeNode"),
    ("femorphology", "feMorphology"),
    ("feoffset", "feOffset"),
    ("fepointlight", "fePointLight"),
    ("fespecularlighting", "feSpecularLighting"),
    ("fespotlight", "feSpotLight"),
    ("fetile", "feTile"),
    ("feturbulence", "feTurbulence"),
    ("foreignobject", "foreignObject"),
    ("glyphref", "glyphRef"),
    ("lineargradient", "linearGradient"),
    ("radialgradient", "radialGradient"),
    ("textpath", "textPath"),
];

/// SVG attribute-name adjustments.
const SVG_ATTR_ADJUSTMENTS: &[(&str, &str)] = &[
    ("attributename", "attributeName"),
    ("attributetype", "attributeType"),
    ("basefrequency", "baseFrequency"),
    ("baseprofile", "baseProfile"),
    ("calcmode", "calcMode"),
    ("clippathunits", "clipPathUnits"),
    ("contentscripttype", "contentScriptType"),
    ("contentstyletype", "contentStyleType"),
    ("diffuseconstant", "diffuseConstant"),
    ("edgemode", "edgeMode"),
    ("externalresourcesrequired", "externalResourcesRequired"),
    ("filterunits", "filterUnits"),
    ("glyphref", "glyphRef"),
    ("gradienttransform", "gradientTransform"),
    ("gradientunits", "gradientUnits"),
    ("kernelmatrix", "kernelMatrix"),
    ("kernelunitlength", "kernelUnitLength"),
    ("keysplines", "keySplines"),
    ("keytimes", "keyTimes"),
    ("lengthadjust", "lengthAdjust"),
    ("limitingconeangle", "limitingConeAngle"),
    ("markerheight", "markerHeight"),
    ("markerunits", "markerUnits"),
    ("markerwidth", "markerWidth"),
    ("maskcontentunits", "maskContentUnits"),
    ("maskunits", "maskUnits"),
    ("numoctaves", "numOctaves"),
    ("pathlength", "pathLength"),
    ("patterncontentunits", "patternContentUnits"),
    ("patterntransform", "patternTransform"),
    ("patternunits", "patternUnits"),
    ("pointsatx", "pointsAtX"),
    ("pointsaty", "pointsAtY"),
    ("pointsatz", "pointsAtZ"),
    ("preservealpha", "preserveAlpha"),
    ("preserveaspectratio", "preserveAspectRatio"),
    ("primitiveunits", "primitiveUnits"),
    ("refx", "refX"),
    ("refy", "refY"),
    ("repeatcount", "repeatCount"),
    ("repeatdur", "repeatDur"),
    ("requiredextensions", "requiredExtensions"),
    ("requiredfeatures", "requiredFeatures"),
    ("specularconstant", "specularConstant"),
    ("specularexponent", "specularExponent"),
    ("spreadmethod", "spreadMethod"),
    ("startoffset", "startOffset"),
    ("stddeviation", "stdDeviation"),
    ("stitchtiles", "stitchTiles"),
    ("surfacescale", "surfaceScale"),
    ("systemlanguage", "systemLanguage"),
    ("tablevalues", "tableValues"),
    ("targetx", "targetX"),
    ("targety", "targetY"),
    ("textlength", "textLength"),
    ("viewbox", "viewBox"),
    ("viewtarget", "viewTarget"),
    ("xchannelselector", "xChannelSelector"),
    ("ychannelselector", "yChannelSelector"),
    ("zoomandpan", "zoomAndPan"),
];

fn adjust_foreign_tag(kind: ForeignKind, name: &str) -> String {
    if kind == ForeignKind::Svg {
        if let Some((_, proper)) = SVG_TAG_ADJUSTMENTS.iter().find(|(lower, _)| *lower == name) {
            return proper.to_string();
        }
    }
    name.to_string()
}

fn adjust_foreign_attributes(
    kind: ForeignKind,
    attributes: Vec<(String, String)>,
) -> Vec<(String, String)> {
    attributes
        .into_iter()
        .map(|(name, value)| {
            let adjusted = match kind {
                ForeignKind::Svg => SVG_ATTR_ADJUSTMENTS
                    .iter()
                    .find(|(lower, _)| *lower == name)
                    .map(|(_, proper)| (*proper).to_string()),
                ForeignKind::Math => {
                    if name == "definitionurl" {
                        Some("definitionURL".to_string())
                    } else {
                        None
                    }
                }
            };
            (adjusted.unwrap_or(name), value)
        })
        .collect()
}

struct Builder {
    nodes: Vec<Node>,
    root: NodeId,
    stack: Vec<NodeId>,
    html: Option<NodeId>,
    head: Option<NodeId>,
    body: Option<NodeId>,
    mode: Mode,
    /// True while processing an "anything else" token in a table
    /// context, so insertions are foster-parented.
    foster_parenting: bool,
    /// Modes to restore when a `<template>` end tag is processed.
    template_modes: Vec<Mode>,
    /// A frameset replaced the body; `finish()` must not add one back.
    frameset_seen: bool,
    /// Self-closing flag of the token currently being processed
    /// (honored in foreign content only).
    token_self_closing: bool,
    /// Active formatting elements (with scope markers).
    afe: Vec<AfeEntry>,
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
            foster_parenting: false,
            template_modes: Vec::new(),
            frameset_seen: false,
            token_self_closing: false,
            afe: Vec::new(),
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

    fn is_table_context_name(name: &str) -> bool {
        matches!(name, "table" | "tbody" | "thead" | "tfoot" | "tr")
    }

    fn insert_element(
        &mut self,
        name: &str,
        attributes: Vec<(String, String)>,
        push: bool,
    ) -> NodeId {
        if self.foreign_context().is_none()
            && !NO_RECONSTRUCT_ELEMENTS.contains(&name)
        {
            self.reconstruct_afe();
        }
        let mut inserted: Option<NodeId> = None;
        if self.foster_parenting {
            let current = self.current();
            if Self::is_table_context_name(self.element_name(current).unwrap_or("")) {
                // Clone for the speculative fostered insert: on the
                // (rare) failure path we fall through and need the
                // original attributes again.
                inserted = self.insert_fostered(name, attributes.clone(), push);
            }
        }
        let id = match inserted {
            Some(id) => id,
            None => {
                let parent = self.insertion_parent();
                self.insert_into(parent, name, attributes, push)
            }
        };
        if name == "template" {
            self.open_template(id);
        }
        if FORMATTING_ELEMENTS.contains(&name) {
            self.afe_push(id);
        }
        if MARKER_ELEMENTS.contains(&name) {
            self.afe.push(AfeEntry::Marker);
        }
        id
    }

    /// The node new content is inserted into: the current node, or
    /// a template element's contents fragment when the current node
    /// is a `<template>`.
    fn insertion_parent(&self) -> NodeId {
        let current = self.current();
        if self.element_name(current) == Some("template") {
            if let Some(&frag) = self.nodes[current].children.first() {
                return frag;
            }
        }
        current
    }

    /// Sets up a just-inserted `<template>`: creates its contents
    /// fragment and switches to a template insertion mode (subset:
    /// in-table inside table contexts, in-body elsewhere), saving
    /// the current mode for the matching end tag.
    fn open_template(&mut self, id: NodeId) {
        let frag = self.nodes.len();
        self.nodes.push(Node {
            kind: NodeKind::DocumentFragment,
            parent: Some(id),
            children: Vec::new(),
        });
        self.nodes[id].children.push(frag);
        self.template_modes.push(self.mode);
        self.mode = match self.mode {
            Mode::InTable
            | Mode::InCaption
            | Mode::InTableBody
            | Mode::InRow
            | Mode::InCell
            | Mode::InColumnGroup => Mode::InTable,
            _ => Mode::InBody,
        };
    }

    /// Handles `</template>`: pops through the template element and
    /// restores the mode saved when it was opened.
    fn close_template_element(&mut self) -> bool {
        if self.stack_contains_element("template") {
            self.pop_through_element("template");
            if let Some(prev) = self.template_modes.pop() {
                self.mode = prev;
            }
            true
        } else {
            false
        }
    }

    fn body_accepts_frameset(&self) -> bool {
        let Some(body) = self.body else {
            return false;
        };
        !self.frameset_seen
            && self.nodes[body]
                .children
                .iter()
                .all(|&id| match &self.nodes[id].kind {
                    NodeKind::Text(text) => is_whitespace_only(text),
                    NodeKind::Comment(_) => true,
                    _ => false,
                })
    }

    /// Replaces an empty `<body>` with a `<frameset>` (WHATWG
    /// in-body frameset rule, subset) and enters in-frameset.
    fn start_frameset(&mut self, attributes: Vec<(String, String)>) {
        if !self.body_accepts_frameset() {
            return;
        }
        let html = self.ensure_html(Vec::new());
        if let Some(body) = self.body.take() {
            if let Some(pos) = self.nodes[html]
                .children
                .iter()
                .position(|&c| c == body)
            {
                self.nodes[html].children.remove(pos);
            }
            self.stack.retain(|&id| id != body);
        }
        let frameset = self.append_element(html, "frameset", attributes);
        self.stack.push(frameset);
        self.frameset_seen = true;
        self.mode = Mode::InFrameset;
    }

    /// Foster parenting: inserts the new element immediately before
    /// the last open table in the table's parent (or into the element
    /// below the table on the stack when the table has no parent).
    fn insert_fostered(
        &mut self,
        name: &str,
        attributes: Vec<(String, String)>,
        push: bool,
    ) -> Option<NodeId> {
        let idx = self
            .stack
            .iter()
            .rposition(|&id| self.element_name(id) == Some("table"))?;
        let table = self.stack[idx];
        match self.nodes[table].parent {
            Some(parent) => {
                let pos = self.nodes[parent]
                    .children
                    .iter()
                    .position(|&c| c == table)?;
                let id = self.nodes.len();
                self.nodes.push(Node {
                    kind: NodeKind::Element {
                        name: name.to_string(),
                        attributes,
                    },
                    parent: Some(parent),
                    children: Vec::new(),
                });
                self.nodes[parent].children.insert(pos, id);
                if push {
                    self.stack.push(id);
                }
                Some(id)
            }
            None => {
                if idx == 0 {
                    return None;
                }
                let below = self.stack[idx - 1];
                Some(self.insert_into(below, name, attributes, push))
            }
        }
    }

    /// Foster-parented text: same location rule as `insert_fostered`,
    /// merging into a preceding text node when there is one.
    fn foster_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(idx) = self
            .stack
            .iter()
            .rposition(|&id| self.element_name(id) == Some("table"))
        {
            let table = self.stack[idx];
            if let Some(parent) = self.nodes[table].parent {
                if let Some(pos) = self.nodes[parent]
                    .children
                    .iter()
                    .position(|&c| c == table)
                {
                    if pos > 0 {
                        let prev = self.nodes[parent].children[pos - 1];
                        if let NodeKind::Text(existing) = &mut self.nodes[prev].kind {
                            existing.push_str(text);
                            return;
                        }
                    }
                    let id = self.nodes.len();
                    self.nodes.push(Node {
                        kind: NodeKind::Text(text.to_string()),
                        parent: Some(parent),
                        children: Vec::new(),
                    });
                    self.nodes[parent].children.insert(pos, id);
                    return;
                }
            }
            if idx > 0 {
                let below = self.stack[idx - 1];
                self.append_text_to(below, text);
                return;
            }
        }
        let current = self.current();
        self.append_text_to(current, text);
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

    fn stack_has_in_table_scope(&self, names: &[&str]) -> bool {
        for &id in self.stack.iter().rev() {
            let name = self.element_name(id).unwrap_or("");
            if names.contains(&name) {
                return true;
            }
            if matches!(name, "html" | "table" | "template") {
                return false;
            }
        }
        false
    }

    fn pop_through_any(&mut self, names: &[&str]) -> bool {
        if let Some(pos) = self.stack.iter().rposition(|&id| {
            names.contains(&self.element_name(id).unwrap_or(""))
        }) {
            self.stack.truncate(pos);
            true
        } else {
            false
        }
    }

    /// Pops elements while the current node is an implied-end-tag
    /// element (WHATWG "generate implied end tags", subset).
    fn generate_implied_end_tags(&mut self, except: Option<&str>) {
        const IMPLIED: &[&str] = &[
            "dd", "dt", "li", "optgroup", "option", "p", "rb", "rp", "rt", "rtc",
        ];
        while let Some(&top) = self.stack.last() {
            let name = self.element_name(top).unwrap_or("");
            if IMPLIED.contains(&name) && Some(name) != except {
                self.stack.pop();
            } else {
                break;
            }
        }
    }

    fn clear_back_to_table_context(&mut self) {
        while let Some(&top) = self.stack.last() {
            if matches!(
                self.element_name(top).unwrap_or(""),
                "table" | "template" | "html"
            ) {
                break;
            }
            self.stack.pop();
        }
    }

    fn clear_back_to_table_body_context(&mut self) {
        while let Some(&top) = self.stack.last() {
            if matches!(
                self.element_name(top).unwrap_or(""),
                "tbody" | "thead" | "tfoot" | "template" | "html"
            ) {
                break;
            }
            self.stack.pop();
        }
    }

    fn clear_back_to_table_row_context(&mut self) {
        while let Some(&top) = self.stack.last() {
            if matches!(
                self.element_name(top).unwrap_or(""),
                "tr" | "template" | "html"
            ) {
                break;
            }
            self.stack.pop();
        }
    }

    /// Simplified "reset the insertion mode appropriately": picks the
    /// mode from the nearest open table-structure element on the stack.
    fn reset_insertion_mode(&mut self) {
        for &id in self.stack.iter().rev() {
            match self.element_name(id) {
                Some("td") | Some("th") => {
                    self.mode = Mode::InCell;
                    return;
                }
                Some("tr") => {
                    self.mode = Mode::InRow;
                    return;
                }
                Some("tbody") | Some("thead") | Some("tfoot") => {
                    self.mode = Mode::InTableBody;
                    return;
                }
                Some("caption") => {
                    self.mode = Mode::InCaption;
                    return;
                }
                Some("colgroup") => {
                    self.mode = Mode::InColumnGroup;
                    return;
                }
                Some("table") => {
                    self.mode = Mode::InTable;
                    return;
                }
                Some("body") => {
                    self.mode = Mode::InBody;
                    return;
                }
                Some("head") => {
                    self.mode = Mode::InHead;
                    return;
                }
                _ => {}
            }
        }
        self.mode = Mode::InBody;
    }

    fn close_cell(&mut self) {
        if self.stack_has_in_table_scope(&["td", "th"]) {
            self.generate_implied_end_tags(None);
            self.pop_through_any(&["td", "th"]);
            self.clear_afe_to_marker();
            self.mode = Mode::InRow;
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

    fn afe_push(&mut self, id: NodeId) {
        // Noah's Ark: at most three identical entries after the last
        // marker; drop the earliest beyond that.
        let (name, attrs) = match &self.nodes[id].kind {
            NodeKind::Element { name, attributes } => (name.clone(), attributes.clone()),
            _ => return,
        };
        let mut count = 0usize;
        let mut earliest: Option<usize> = None;
        for (i, entry) in self.afe.iter().enumerate().rev() {
            match entry {
                AfeEntry::Marker => break,
                AfeEntry::El(eid) => {
                    if let NodeKind::Element {
                        name: en,
                        attributes: ea,
                    } = &self.nodes[*eid].kind
                    {
                        if *en == name && *ea == attrs {
                            count += 1;
                            earliest = Some(i);
                        }
                    }
                }
            }
        }
        if count >= 3 {
            if let Some(pos) = earliest {
                self.afe.remove(pos);
            }
        }
        self.afe.push(AfeEntry::El(id));
    }

    fn afe_remove_id(&mut self, id: NodeId) {
        if let Some(pos) = self
            .afe
            .iter()
            .position(|e| matches!(e, AfeEntry::El(eid) if *eid == id))
        {
            self.afe.remove(pos);
        }
    }

    fn afe_find_after_marker(&self, name: &str) -> Option<NodeId> {
        let start = self
            .afe
            .iter()
            .rposition(|e| matches!(e, AfeEntry::Marker))
            .map(|i| i + 1)
            .unwrap_or(0);
        (start..self.afe.len()).rev().find_map(|i| match self.afe[i] {
            AfeEntry::El(id) if self.element_name(id) == Some(name) => Some(id),
            _ => None,
        })
    }

    fn clear_afe_to_marker(&mut self) {
        while let Some(entry) = self.afe.pop() {
            if matches!(entry, AfeEntry::Marker) {
                break;
            }
        }
    }

    fn stack_index_of(&self, id: NodeId) -> Option<usize> {
        self.stack.iter().position(|&x| x == id)
    }

    fn stack_has_in_scope(&self, name: &str) -> bool {
        for &id in self.stack.iter().rev() {
            let n = self.element_name(id).unwrap_or("");
            if n == name {
                return true;
            }
            if matches!(
                n,
                "applet" | "caption" | "html" | "table" | "td" | "th" | "marquee" | "object"
                    | "template"
            ) {
                return false;
            }
        }
        false
    }

    fn is_special_element(&self, id: NodeId) -> bool {
        SPECIAL_ELEMENTS.contains(&self.element_name(id).unwrap_or(""))
    }

    fn clone_shallow(&mut self, id: NodeId) -> NodeId {
        let new_id = self.nodes.len();
        self.nodes.push(Node {
            kind: self.nodes[id].kind.clone(),
            parent: None,
            children: Vec::new(),
        });
        new_id
    }

    fn detach_node(&mut self, id: NodeId) {
        if let Some(parent) = self.nodes[id].parent.take() {
            self.nodes[parent].children.retain(|&c| c != id);
        }
    }

    fn append_child(&mut self, parent: NodeId, child: NodeId) {
        self.detach_node(child);
        self.nodes[child].parent = Some(parent);
        self.nodes[parent].children.push(child);
    }

    fn move_all_children(&mut self, from: NodeId, to: NodeId) {
        let children: Vec<NodeId> = std::mem::take(&mut self.nodes[from].children);
        for &child in &children {
            self.nodes[child].parent = Some(to);
        }
        self.nodes[to].children.extend(children);
    }

    /// Foster-parents an existing node (adoption agency step).
    fn foster_reparent(&mut self, node: NodeId) {
        if let Some(idx) = self
            .stack
            .iter()
            .rposition(|&id| self.element_name(id) == Some("table"))
        {
            let table = self.stack[idx];
            if let Some(parent) = self.nodes[table].parent {
                if let Some(pos) = self.nodes[parent]
                    .children
                    .iter()
                    .position(|&c| c == table)
                {
                    self.detach_node(node);
                    self.nodes[parent].children.insert(pos, node);
                    self.nodes[node].parent = Some(parent);
                    return;
                }
            }
            if idx > 0 {
                let below = self.stack[idx - 1];
                self.append_child(below, node);
            }
        }
    }

    /// Reconstructs the active formatting elements (clones stale
    /// entries back onto the stack) before inserting content.
    fn reconstruct_afe(&mut self) {
        let Some(AfeEntry::El(last_id)) = self.afe.last().copied() else {
            return;
        };
        if self.stack.contains(&last_id) {
            return;
        }
        let mut idx = self.afe.len() - 1;
        while idx > 0 {
            match self.afe[idx - 1] {
                AfeEntry::Marker => break,
                AfeEntry::El(id) if self.stack.contains(&id) => break,
                _ => idx -= 1,
            }
        }
        for i in idx..self.afe.len() {
            let orig = match self.afe[i] {
                AfeEntry::El(id) => id,
                AfeEntry::Marker => continue,
            };
            let clone = self.clone_shallow(orig);
            let parent = self.insertion_parent();
            self.append_child(parent, clone);
            self.stack.push(clone);
            self.afe[i] = AfeEntry::El(clone);
        }
    }

    fn finish(&mut self) {
        let html = self.ensure_html(Vec::new());
        if self.head.is_none() {
            let head = self.append_element(html, "head", Vec::new());
            self.head = Some(head);
        }
        if self.body.is_none() && !self.frameset_seen {
            let body = self.append_element(html, "body", Vec::new());
            self.body = Some(body);
        }
    }

    fn process(&mut self, token: Token) {
        self.token_self_closing =
            matches!(token, Token::StartTag { self_closing: true, .. });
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
            Mode::InTable => self.step_in_table(token),
            Mode::InCaption => self.step_in_caption(token),
            Mode::InColumnGroup => self.step_in_column_group(token),
            Mode::InTableBody => self.step_in_table_body(token),
            Mode::InRow => self.step_in_row(token),
            Mode::InCell => self.step_in_cell(token),
            Mode::InSelect => self.step_in_select(token, false),
            Mode::InSelectInTable => self.step_in_select(token, true),
            Mode::InFrameset => self.step_in_frameset(token),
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
                self.reconstruct_afe();
                let parent = self.insertion_parent();
                self.append_text_to(parent, text);
                false
            }
            Token::Comment(data) => {
                let parent = self.insertion_parent();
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
        if self.foreign_context().is_some() {
            self.foreign_start_tag(name, attributes);
            return;
        }
        if name == "html" || name == "body" {
            return;
        }
        // Spec quirk: an `image` start tag is treated as `img`.
        let name = if name == "image" { "img" } else { name };
        if name == "frame" {
            return; // frames only live inside a frameset
        }
        if name == "frameset" {
            self.start_frameset(attributes);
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
        if name == "a" {
            if let Some(previous_a) = self.afe_find_after_marker("a") {
                self.adoption_agency("a");
                self.afe_remove_id(previous_a);
                if let Some(pos) = self.stack_index_of(previous_a) {
                    self.stack.remove(pos);
                }
            }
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
        if name == "select" {
            self.insert_element(name, attributes, true);
            self.mode = if matches!(
                self.mode,
                Mode::InTable
                    | Mode::InCaption
                    | Mode::InTableBody
                    | Mode::InRow
                    | Mode::InCell
                    | Mode::InColumnGroup
            ) {
                Mode::InSelectInTable
            } else {
                Mode::InSelect
            };
            return;
        }
        if P_CLOSERS.contains(&name) {
            self.close_p();
        }
        let attributes = if name == "svg" {
            adjust_foreign_attributes(ForeignKind::Svg, attributes)
        } else if name == "math" {
            adjust_foreign_attributes(ForeignKind::Math, attributes)
        } else {
            attributes
        };
        let push = !VOID_ELEMENTS.contains(&name);
        self.insert_element(name, attributes, push);
        if name == "table" {
            self.mode = Mode::InTable;
        }
    }

    /// The WHATWG adoption agency algorithm (subset): closes a
    /// misnested formatting element by moving its furthest block's
    /// contents into a clone, per the spec's outer/inner loops.
    fn adoption_agency(&mut self, subject: &str) {
        for _outer in 0..8 {
            // The formatting element: last AFE entry for `subject`
            // after the nearest marker.
            let search_from = self
                .afe
                .iter()
                .rposition(|e| matches!(e, AfeEntry::Marker))
                .map(|i| i + 1)
                .unwrap_or(0);
            let fmt_afe_pos = (search_from..self.afe.len()).rev().find(|&i| {
                matches!(self.afe[i], AfeEntry::El(id) if self.element_name(id) == Some(subject))
            });
            let Some(fmt_afe_pos) = fmt_afe_pos else {
                self.any_other_end_tag(subject);
                return;
            };
            let fmt_id = match self.afe[fmt_afe_pos] {
                AfeEntry::El(id) => id,
                AfeEntry::Marker => return,
            };
            let Some(fmt_idx) = self.stack_index_of(fmt_id) else {
                self.afe.remove(fmt_afe_pos);
                return;
            };
            if !self.stack_has_in_scope(subject) {
                return;
            }
            if self.stack.last() == Some(&fmt_id) {
                self.stack.pop();
                self.afe_remove_id(fmt_id);
                return;
            }
            // Furthest block: first special element below the
            // formatting element in the stack.
            let Some(mut fb_idx) = (fmt_idx + 1..self.stack.len())
                .find(|&i| self.is_special_element(self.stack[i]))
            else {
                self.stack.truncate(fmt_idx);
                self.afe_remove_id(fmt_id);
                return;
            };
            if fmt_idx == 0 {
                return;
            }
            let furthest_id = self.stack[fb_idx];
            let common_ancestor = self.stack[fmt_idx - 1];
            let mut bookmark = fmt_afe_pos;
            let mut last_node = furthest_id;
            let mut inner_count = 0usize;
            let mut node_idx = fb_idx;
            loop {
                inner_count += 1;
                if node_idx <= fmt_idx {
                    break;
                }
                node_idx -= 1;
                if node_idx == fmt_idx {
                    break;
                }
                let node_id = self.stack[node_idx];
                let apos = self
                    .afe
                    .iter()
                    .position(|e| matches!(e, AfeEntry::El(id) if *id == node_id));
                let Some(apos) = apos else {
                    // Not a formatting element: drop it from the
                    // stack and keep walking up.
                    self.stack.remove(node_idx);
                    fb_idx -= 1;
                    continue;
                };
                let drop_from_afe = inner_count > 3;
                if drop_from_afe {
                    self.afe.remove(apos);
                    if bookmark > apos {
                        bookmark -= 1;
                    }
                }
                let clone = self.clone_shallow(node_id);
                if !drop_from_afe {
                    self.afe[apos] = AfeEntry::El(clone);
                    if last_node == furthest_id {
                        bookmark = apos + 1;
                    }
                }
                self.append_child(clone, last_node);
                self.append_child(common_ancestor, clone);
                self.stack.remove(node_idx);
                fb_idx -= 1;
                self.stack.insert(fb_idx + 1, clone);
                last_node = clone;
            }
            // Move lastNode under the common ancestor (fostered if
            // the ancestor is a table context).
            let ancestor_name = self
                .element_name(common_ancestor)
                .unwrap_or("")
                .to_string();
            if matches!(
                ancestor_name.as_str(),
                "table" | "tbody" | "thead" | "tfoot" | "tr"
            ) {
                self.foster_reparent(last_node);
            } else {
                self.append_child(common_ancestor, last_node);
            }
            // Wrap the furthest block's children in a clone of the
            // formatting element.
            let new_element = self.clone_shallow(fmt_id);
            self.move_all_children(furthest_id, new_element);
            self.append_child(furthest_id, new_element);
            self.afe_remove_id(fmt_id);
            if bookmark > fmt_afe_pos {
                bookmark -= 1;
            }
            let at = bookmark.min(self.afe.len());
            self.afe.insert(at, AfeEntry::El(new_element));
            if let Some(pos) = self.stack_index_of(fmt_id) {
                self.stack.remove(pos);
                if pos < fb_idx {
                    fb_idx -= 1;
                }
            }
            let insert_at = (fb_idx + 1).min(self.stack.len());
            self.stack.insert(insert_at, new_element);
        }
    }

    /// "Any other end tag" fallback used by the adoption agency
    /// when no formatting element is active.
    fn any_other_end_tag(&mut self, name: &str) {
        let mut idx = self.stack.len();
        while idx > 0 {
            idx -= 1;
            let id = self.stack[idx];
            if self.element_name(id) == Some(name) {
                self.generate_implied_end_tags(Some(name));
                self.pop_through_element(name);
                return;
            }
            if self.is_special_element(id) {
                return;
            }
        }
    }

    fn in_body_end_tag(&mut self, name: &str) {
        if name != "br" && self.foreign_context().is_some() {
            self.foreign_end_tag(name);
            return;
        }
        match name {
            "body" | "html" => {
                self.mode = Mode::AfterBody;
            }
            "template" => {
                self.close_template_element();
            }
            "applet" | "marquee" | "object" => {
                if self.stack_has_in_scope(name) {
                    self.generate_implied_end_tags(None);
                    self.pop_through_element(name);
                    self.clear_afe_to_marker();
                }
            }
            "a" | "b" | "big" | "code" | "em" | "font" | "i" | "nobr" | "s" | "small"
            | "strike" | "strong" | "tt" | "u" => {
                if name == "nobr" {
                    self.reconstruct_afe();
                }
                self.adoption_agency(name);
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
                if !self.pop_through_element(name) {
                    // End tags for adjusted foreign element names
                    // (e.g. `</foreignObject>`) arrive lowercased.
                    let svg_name = adjust_foreign_tag(ForeignKind::Svg, name);
                    if svg_name != name {
                        self.pop_through_element(&svg_name);
                    }
                }
            }
        }
    }

    // ---- Table insertion modes -------------------------------------

    /// Character data seen while in a table context: whitespace stays
    /// in the table, other text is foster-parented (unless a fostered
    /// element or a raw-text element is currently open).
    fn table_character(&mut self, text: &str) {
        let current = self.current();
        let current_name = self.element_name(current).unwrap_or("").to_string();
        if matches!(current_name.as_str(), "script" | "style" | "title" | "textarea") {
            self.append_text_to(current, text);
        } else if Self::is_table_context_name(&current_name) {
            if is_whitespace_only(text) {
                self.append_text_to(current, text);
            } else {
                self.foster_text(text);
            }
        } else {
            let parent = self.insertion_parent();
            self.append_text_to(parent, text);
        }
    }

    /// "Anything else" start tag in a table context: processed with
    /// the in-body rules, foster-parenting insertions. Hidden inputs
    /// are the exception and stay inside the table, per spec.
    fn table_anything_else_start(&mut self, name: &str, attributes: Vec<(String, String)>) {
        if name == "template" {
            // Spec: templates in table contexts are inserted into
            // the table (in-head rules), never foster-parented.
            self.insert_element(name, attributes, true);
            return;
        }
        let hidden_input = name == "input"
            && attributes
                .iter()
                .any(|(n, v)| n == "type" && v.eq_ignore_ascii_case("hidden"));
        if hidden_input {
            self.insert_element(name, attributes, false);
            return;
        }
        let saved = self.foster_parenting;
        self.foster_parenting = true;
        self.in_body_start_tag(name, attributes);
        self.foster_parenting = saved;
    }

    fn table_anything_else_end(&mut self, name: &str) {
        if self.stack_has_in_table_scope(&[name]) {
            self.pop_through_element(name);
        }
    }

    fn step_in_table(&mut self, token: &Token) -> bool {
        match token {
            Token::Character(text) => {
                let text = text.clone();
                self.table_character(&text);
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
                self.in_table_start_tag(name, attributes.clone())
            }
            Token::EndTag { name } => self.in_table_end_tag(name),
        }
    }

    fn in_table_start_tag(
        &mut self,
        name: &str,
        attributes: Vec<(String, String)>,
    ) -> bool {
        match name {
            "caption" | "colgroup" | "tbody" | "thead" | "tfoot" => {
                self.clear_back_to_table_context();
                self.insert_element(name, attributes, true);
                self.mode = match name {
                    "caption" => Mode::InCaption,
                    "colgroup" => Mode::InColumnGroup,
                    _ => Mode::InTableBody,
                };
                false
            }
            "col" => {
                self.clear_back_to_table_context();
                self.insert_element("colgroup", Vec::new(), true);
                self.mode = Mode::InColumnGroup;
                true
            }
            "tr" | "td" | "th" => {
                self.clear_back_to_table_context();
                self.insert_element("tbody", Vec::new(), true);
                self.mode = Mode::InTableBody;
                true
            }
            "table" => {
                if self.stack_has_in_table_scope(&["table"]) {
                    self.pop_through_element("table");
                    self.reset_insertion_mode();
                    true
                } else {
                    false
                }
            }
            "style" | "script" | "template" | "title" | "textarea" => {
                // Spec processes these with the in-head rules, i.e.
                // inserted at the current (table-context) position.
                self.insert_element(name, attributes, true);
                false
            }
            _ => {
                self.table_anything_else_start(name, attributes);
                false
            }
        }
    }

    fn in_table_end_tag(&mut self, name: &str) -> bool {
        match name {
            "table" => {
                if self.stack_has_in_table_scope(&["table"]) {
                    self.pop_through_element("table");
                    self.reset_insertion_mode();
                }
                false
            }
            "template" => {
                self.close_template_element();
                false
            }
            "body" | "caption" | "col" | "colgroup" | "frame" | "head" | "tbody" | "td"
            | "tfoot" | "th" | "thead" | "tr" => false,
            _ => {
                self.table_anything_else_end(name);
                false
            }
        }
    }


    /// Whether the stack position `idx` is an HTML integration point
    /// (SVG foreignObject/desc/title).
    fn is_html_integration_point(&self, idx: usize) -> bool {
        let name = match self.element_name(self.stack[idx]) {
            Some(n) => n,
            None => return false,
        };
        if !matches!(name, "foreignObject" | "desc" | "title") {
            return false;
        }
        self.stack[..idx]
            .iter()
            .any(|&id| self.element_name(id) == Some("svg"))
    }

    /// The foreign-content context at the current insertion point,
    /// if any. MathML text integration points and HTML integration
    /// points count as HTML context (subset simplification).
    fn foreign_context(&self) -> Option<ForeignKind> {
        for idx in (0..self.stack.len()).rev() {
            let id = self.stack[idx];
            let name = self.element_name(id).unwrap_or("");
            match name {
                "svg" => return Some(ForeignKind::Svg),
                "math" => return Some(ForeignKind::Math),
                "foreignObject" | "desc" | "title" => {
                    if self.is_html_integration_point(idx) {
                        return None;
                    }
                }
                "mi" | "mo" | "mn" | "ms" | "mtext" => {
                    if self.stack[..idx]
                        .iter()
                        .any(|&aid| self.element_name(aid) == Some("math"))
                    {
                        return None; // MathML text integration point
                    }
                }
                "annotation-xml" => {
                    let encoding = self
                        .get_attr_of(id, "encoding")
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if encoding == "text/html" || encoding == "application/xhtml+xml" {
                        return None;
                    }
                }
                "html" => return None,
                _ => {}
            }
        }
        None
    }

    fn get_attr_of(&self, node: NodeId, name: &str) -> Option<&str> {
        if let NodeKind::Element { attributes, .. } = &self.nodes[node].kind {
            attributes
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
        } else {
            None
        }
    }

    /// Processes a start tag in foreign content: breakout tags pop
    /// foreign elements and are reprocessed as HTML; other tags are
    /// inserted with adjusted names, honoring the self-closing flag.
    fn foreign_start_tag(&mut self, name: &str, attributes: Vec<(String, String)>) {
        let kind = self.foreign_context().unwrap_or(ForeignKind::Svg);
        let breakout = FOREIGN_BREAKOUT.contains(&name)
            || (name == "font"
                && attributes.iter().any(|(n, _)| {
                    matches!(n.as_str(), "color" | "face" | "size")
                }));
        if breakout {
            while self.foreign_context().is_some() && !self.stack.is_empty() {
                self.stack.pop();
            }
            self.in_body_start_tag(name, attributes);
            return;
        }
        let adjusted_name = adjust_foreign_tag(kind, name);
        let adjusted_attrs = adjust_foreign_attributes(kind, attributes);
        let push = !self.token_self_closing && !VOID_ELEMENTS.contains(&name);
        self.insert_element(&adjusted_name, adjusted_attrs, push);
    }

    /// Index of the outermost foreign root element (`<svg>`/`<math>`)
    /// on the stack, if any.
    fn foreign_root_index(&self) -> Option<usize> {
        let mut seen_foreign = false;
        for (idx, &id) in self.stack.iter().enumerate() {
            match self.element_name(id) {
                Some("svg") | Some("math") => {
                    if !seen_foreign {
                        return Some(idx);
                    }
                    seen_foreign = true;
                }
                _ => {}
            }
        }
        None
    }

    /// Processes an end tag in foreign content (subset of the spec
    /// algorithm): if the matching adjusted element is open within
    /// the foreign region, pop through it; otherwise pop the whole
    /// foreign region and reprocess with the HTML rules.
    fn foreign_end_tag(&mut self, name: &str) {
        let kind = self.foreign_context().unwrap_or(ForeignKind::Svg);
        let adjusted = adjust_foreign_tag(kind, name);
        let Some(root_idx) = self.foreign_root_index() else {
            return;
        };
        if let Some(pos) = self.stack[root_idx..]
            .iter()
            .rposition(|&id| self.element_name(id) == Some(adjusted.as_str()))
        {
            self.stack.truncate(root_idx + pos);
            return;
        }
        self.stack.truncate(root_idx);
        self.in_body_end_tag(name);
    }

    fn step_in_caption(&mut self, token: &Token) -> bool {
        match token {
            Token::Character(text) => {
                self.reconstruct_afe();
                let parent = self.current();
                let text = text.clone();
                self.append_text_to(parent, &text);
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
                if matches!(
                    name.as_str(),
                    "caption" | "col" | "colgroup" | "tbody" | "td" | "tfoot" | "th"
                        | "thead" | "tr"
                ) {
                    if self.stack_has_in_table_scope(&["caption"]) {
                        self.pop_through_element("caption");
                        self.clear_afe_to_marker();
                        self.mode = Mode::InTable;
                        return true;
                    }
                    false
                } else {
                    self.in_body_start_tag(name, attributes.clone());
                    false
                }
            }
            Token::EndTag { name } => match name.as_str() {
                "caption" => {
                    if self.stack_has_in_table_scope(&["caption"]) {
                        self.generate_implied_end_tags(None);
                        self.pop_through_element("caption");
                        self.clear_afe_to_marker();
                        self.mode = Mode::InTable;
                    }
                    false
                }
                "table" | "tbody" | "tfoot" | "thead" | "tr" | "td" | "th" => {
                    if self.stack_has_in_table_scope(&["caption"]) {
                        self.pop_through_element("caption");
                        self.mode = Mode::InTable;
                        true
                    } else {
                        false
                    }
                }
                _ => {
                    self.in_body_end_tag(name);
                    false
                }
            },
        }
    }

    fn step_in_column_group(&mut self, token: &Token) -> bool {
        match token {
            Token::Character(text) => {
                if is_whitespace_only(text) {
                    let parent = self.current();
                    self.append_text_to(parent, text);
                    false
                } else if self.element_name(self.current()) == Some("colgroup") {
                    self.stack.pop();
                    self.mode = Mode::InTable;
                    true
                } else {
                    false
                }
            }
            Token::Comment(data) => {
                let parent = self.current();
                let data = data.clone();
                self.append_node(parent, NodeKind::Comment(data));
                false
            }
            Token::Doctype { .. } | Token::Eof => false,
            Token::StartTag { name, attributes, .. } => {
                if name == "col" {
                    self.insert_element(name, attributes.clone(), false);
                    false
                } else if self.element_name(self.current()) == Some("colgroup") {
                    self.stack.pop();
                    self.mode = Mode::InTable;
                    true
                } else {
                    false
                }
            }
            Token::EndTag { name } => {
                if name == "colgroup"
                    && self.element_name(self.current()) == Some("colgroup")
                {
                    self.stack.pop();
                    self.mode = Mode::InTable;
                }
                false
            }
        }
    }

    fn step_in_table_body(&mut self, token: &Token) -> bool {
        match token {
            Token::Character(text) => {
                let text = text.clone();
                self.table_character(&text);
                false
            }
            Token::Comment(data) => {
                let parent = self.current();
                let data = data.clone();
                self.append_node(parent, NodeKind::Comment(data));
                false
            }
            Token::Doctype { .. } | Token::Eof => false,
            Token::StartTag { name, attributes, .. } => match name.as_str() {
                "tr" => {
                    self.clear_back_to_table_body_context();
                    self.insert_element(name, attributes.clone(), true);
                    self.mode = Mode::InRow;
                    false
                }
                "td" | "th" => {
                    self.clear_back_to_table_body_context();
                    self.insert_element("tr", Vec::new(), true);
                    self.mode = Mode::InRow;
                    true
                }
                "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" => {
                    if self.stack_has_in_table_scope(&["tbody", "thead", "tfoot"]) {
                        self.clear_back_to_table_context();
                        self.mode = Mode::InTable;
                        true
                    } else {
                        false
                    }
                }
                _ => {
                    self.table_anything_else_start(name, attributes.clone());
                    false
                }
            },
            Token::EndTag { name } => match name.as_str() {
                "tbody" | "thead" | "tfoot" => {
                    if self.stack_has_in_table_scope(&[name]) {
                        self.clear_back_to_table_body_context();
                        self.stack.pop();
                        self.mode = Mode::InTable;
                    }
                    false
                }
                "table" => {
                    if self.stack_has_in_table_scope(&["tbody", "thead", "tfoot"]) {
                        self.clear_back_to_table_context();
                        self.mode = Mode::InTable;
                        true
                    } else {
                        false
                    }
                }
                "template" => {
                    self.close_template_element();
                    false
                }
                "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" | "tr" => {
                    false
                }
                _ => {
                    self.table_anything_else_end(name);
                    false
                }
            },
        }
    }

    fn step_in_row(&mut self, token: &Token) -> bool {
        match token {
            Token::Character(text) => {
                let text = text.clone();
                self.table_character(&text);
                false
            }
            Token::Comment(data) => {
                let parent = self.current();
                let data = data.clone();
                self.append_node(parent, NodeKind::Comment(data));
                false
            }
            Token::Doctype { .. } | Token::Eof => false,
            Token::StartTag { name, attributes, .. } => match name.as_str() {
                "td" | "th" => {
                    self.clear_back_to_table_row_context();
                    self.insert_element(name, attributes.clone(), true);
                    self.mode = Mode::InCell;
                    false
                }
                "caption" | "col" | "colgroup" | "tbody" | "tfoot" | "thead" | "tr" => {
                    if self.stack_has_in_table_scope(&["tr"]) {
                        self.clear_back_to_table_row_context();
                        self.stack.pop();
                        self.mode = Mode::InTableBody;
                        true
                    } else {
                        false
                    }
                }
                _ => {
                    self.table_anything_else_start(name, attributes.clone());
                    false
                }
            },
            Token::EndTag { name } => match name.as_str() {
                "tr" => {
                    if self.stack_has_in_table_scope(&["tr"]) {
                        self.clear_back_to_table_row_context();
                        self.stack.pop();
                        self.mode = Mode::InTableBody;
                    }
                    false
                }
                "table" => {
                    if self.stack_has_in_table_scope(&["tr"]) {
                        self.clear_back_to_table_row_context();
                        self.stack.pop();
                        self.mode = Mode::InTableBody;
                        true
                    } else {
                        false
                    }
                }
                "template" => {
                    self.close_template_element();
                    false
                }
                "tbody" | "tfoot" | "thead" => false,
                "body" | "caption" | "col" | "colgroup" | "html" | "td" | "th" => false,
                _ => {
                    self.table_anything_else_end(name);
                    false
                }
            },
        }
    }

    fn step_in_cell(&mut self, token: &Token) -> bool {
        match token {
            Token::Character(text) => {
                self.reconstruct_afe();
                let parent = self.current();
                let text = text.clone();
                self.append_text_to(parent, &text);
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
                if matches!(
                    name.as_str(),
                    "caption" | "col" | "colgroup" | "tbody" | "td" | "tfoot" | "th"
                        | "thead" | "tr"
                ) {
                    self.close_cell();
                    true
                } else {
                    self.in_body_start_tag(name, attributes.clone());
                    false
                }
            }
            Token::EndTag { name } => match name.as_str() {
                "td" | "th" => {
                    if self.stack_has_in_table_scope(&[name]) {
                        self.generate_implied_end_tags(Some(name));
                        self.pop_through_element(name);
                        self.mode = Mode::InRow;
                    }
                    false
                }
                "body" | "caption" | "col" | "colgroup" | "html" => false,
                "table" | "tbody" | "tfoot" | "thead" | "tr" => {
                    if self.stack_has_in_table_scope(&[name]) {
                        self.close_cell();
                        true
                    } else {
                        false
                    }
                }
                _ => {
                    self.in_body_end_tag(name);
                    false
                }
            },
        }
    }

    fn end_select(&mut self) {
        if self.stack_contains_element("select") {
            self.pop_through_element("select");
            self.reset_insertion_mode();
        }
    }

    fn step_in_select(&mut self, token: &Token, in_table: bool) -> bool {
        match token {
            Token::Character(text) => {
                let parent = self.current();
                let text = text.clone();
                self.append_text_to(parent, &text);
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
                match name.as_str() {
                    "option" => {
                        if self.element_name(self.current()) == Some("option") {
                            self.stack.pop();
                        }
                        self.insert_element(name, attributes.clone(), true);
                        false
                    }
                    "optgroup" => {
                        if self.element_name(self.current()) == Some("option") {
                            self.stack.pop();
                        }
                        if self.element_name(self.current()) == Some("optgroup") {
                            self.stack.pop();
                        }
                        self.insert_element(name, attributes.clone(), true);
                        false
                    }
                    "hr" => {
                        // Newer spec allows <hr> inside select; it
                        // behaves like a void element here.
                        self.insert_element(name, attributes.clone(), false);
                        false
                    }
                    "input" | "textarea" => {
                        // These terminate the select (spec).
                        self.end_select();
                        true
                    }
                    "script" | "template" => {
                        self.insert_element(name, attributes.clone(), true);
                        false
                    }
                    "select" => {
                        self.end_select();
                        false
                    }
                    "caption" | "table" | "tbody" | "tfoot" | "thead" | "tr" | "td"
                    | "th" if in_table => {
                        self.end_select();
                        true
                    }
                    _ => false,
                }
            }
            Token::EndTag { name } => match name.as_str() {
                "option" => {
                    if self.element_name(self.current()) == Some("option") {
                        self.stack.pop();
                    }
                    false
                }
                "optgroup" => {
                    if self.element_name(self.current()) == Some("option")
                        && self.stack.len() >= 2
                        && self.element_name(self.stack[self.stack.len() - 2])
                            == Some("optgroup")
                    {
                        self.stack.pop();
                        self.stack.pop();
                    } else if self.element_name(self.current()) == Some("optgroup") {
                        self.stack.pop();
                    }
                    false
                }
                "select" => {
                    self.end_select();
                    false
                }
                "template" => {
                    self.close_template_element();
                    false
                }
                "caption" | "table" | "tbody" | "tfoot" | "thead" | "tr" | "td"
                | "th" if in_table => {
                    if self.stack_has_in_table_scope(&[name]) {
                        self.end_select();
                        true
                    } else {
                        false
                    }
                }
                _ => false,
            },
        }
    }

    fn step_in_frameset(&mut self, token: &Token) -> bool {
        match token {
            Token::Character(text) => {
                let current = self.current();
                if is_whitespace_only(text)
                    || self.element_name(current) == Some("noframes")
                {
                    let text = text.clone();
                    self.append_text_to(current, &text);
                }
                false
            }
            Token::Comment(data) => {
                let parent = self.current();
                let data = data.clone();
                self.append_node(parent, NodeKind::Comment(data));
                false
            }
            Token::Doctype { .. } | Token::Eof => false,
            Token::StartTag { name, attributes, .. } => match name.as_str() {
                "frame" => {
                    self.insert_element(name, attributes.clone(), false);
                    false
                }
                "frameset" | "noframes" | "template" => {
                    self.insert_element(name, attributes.clone(), true);
                    false
                }
                _ => false,
            },
            Token::EndTag { name } => match name.as_str() {
                "frameset" => {
                    if self.element_name(self.current()) == Some("frameset") {
                        self.stack.pop();
                    }
                    if !self.stack_contains_element("frameset") {
                        self.mode = Mode::InBody;
                    }
                    false
                }
                "noframes" => {
                    self.pop_through_element(name);
                    false
                }
                "template" => {
                    self.close_template_element();
                    false
                }
                _ => false,
            },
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
    fn text_content_skips_non_rendered_subtrees() {
        let doc = Document::parse(
            "<p>visible</p><script>var x = 1;</script><style>p{color:red}</style>",
        );
        assert_eq!(doc.text_content(body(&doc)), "visible");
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
        let doc = Document::parse("<html lang=\"en\"><body>x</body></html>");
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
        let doc = Document::parse("<p>a<br>b<img src=\"x\">c</p>");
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
        let doc = Document::parse("<script>if (a<b) c(\"</p>\");</script><p>hi</p>");
        let script = doc.elements_named("script")[0];
        assert_eq!(doc.text_content(script), "if (a<b) c(\"</p>\");");
        // The "</p>" inside the script did not create or close anything.
        assert_eq!(doc.elements_named("p").len(), 1);
        assert_eq!(doc.text_content(doc.elements_named("p")[0]), "hi");
    }

    #[test]
    fn doctype_comment_and_queries() {
        let doc = Document::parse(
            "<!DOCTYPE html><!--note--><p id=\"main\">x \
             <a href=\"https://example.com/1\">one</a> \
             <a href=\"/2\">two</a></p>",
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
        let doc = Document::parse("<a href=\"/1\">x<a href=\"/2\">y</a>");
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

    #[test]
    fn table_implied_wrappers() {
        // Bare <tr> gets an implied <tbody>.
        let doc = Document::parse("<table><tr><td>a</td></tr></table>");
        let table = doc.elements_named("table")[0];
        assert_eq!(child_elements(&doc, table), vec!["tbody"]);
        let tbody = doc.elements_named("tbody")[0];
        assert_eq!(child_elements(&doc, tbody), vec!["tr"]);
        assert_eq!(doc.text_content(doc.elements_named("td")[0]), "a");

        // Bare <td> gets implied <tbody> and <tr>.
        let doc = Document::parse("<table><td>b</td></table>");
        assert_eq!(doc.elements_named("tbody").len(), 1);
        assert_eq!(doc.elements_named("tr").len(), 1);
        assert_eq!(doc.text_content(doc.elements_named("td")[0]), "b");
    }

    #[test]
    fn table_caption_and_columns() {
        let doc = Document::parse(
            "<table><caption>cap</caption><colgroup><col><col></colgroup><tr><td>x</td></tr></table>",
        );
        let table = doc.elements_named("table")[0];
        assert_eq!(child_elements(&doc, table), vec!["caption", "colgroup", "tbody"]);
        assert_eq!(doc.text_content(doc.elements_named("caption")[0]), "cap");
        let colgroup = doc.elements_named("colgroup")[0];
        assert_eq!(child_elements(&doc, colgroup), vec!["col", "col"]);
        assert_eq!(doc.text_content(doc.elements_named("td")[0]), "x");
    }

    #[test]
    fn table_cells_and_rows_autoclose() {
        let doc = Document::parse("<table><tr><td>a<td>b<tr><td>c</table>");
        let tds = doc.elements_named("td");
        assert_eq!(tds.len(), 3);
        assert_eq!(doc.text_content(tds[0]), "a");
        assert_eq!(doc.text_content(tds[1]), "b");
        assert_eq!(doc.text_content(tds[2]), "c");
        assert_eq!(doc.elements_named("tr").len(), 2);
    }

    #[test]
    fn table_foster_parenting_text() {
        let doc = Document::parse("<table>hello<tr><td>x</td></tr></table>");
        let b = body(&doc);
        // The stray text is moved before the table, inside body.
        let first = doc.node(b).children[0];
        assert!(matches!(&doc.node(first).kind, NodeKind::Text(s) if s == "hello"));
        assert_eq!(doc.text_content(b), "hellox");
        assert_eq!(doc.text_content(doc.elements_named("td")[0]), "x");

        // Two stray text runs merge into one text node before the table.
        let doc = Document::parse("<table>a<tr><td>x</td></tr>tail</table>");
        let b = body(&doc);
        let first = doc.node(b).children[0];
        assert!(matches!(&doc.node(first).kind, NodeKind::Text(s) if s == "atail"));
    }

    #[test]
    fn table_foster_parenting_element() {
        let doc = Document::parse("<table><div>hi</div><tr><td>x</td></tr></table>");
        let b = body(&doc);
        assert_eq!(child_elements(&doc, b), vec!["div", "table"]);
        assert_eq!(doc.text_content(doc.elements_named("div")[0]), "hi");
        assert_eq!(doc.text_content(doc.elements_named("td")[0]), "x");
    }

    #[test]
    fn table_whitespace_stays_inside() {
        let doc = Document::parse("<table> <tr><td>x</td></tr></table>");
        let table = doc.elements_named("table")[0];
        let first = doc.node(table).children[0];
        assert!(matches!(&doc.node(first).kind, NodeKind::Text(s) if s == " "));
    }

    #[test]
    fn nested_table_in_cell() {
        let doc = Document::parse(
            "<table><tr><td><table><tr><td>inner</td></tr></table></td></tr></table>",
        );
        assert_eq!(doc.elements_named("table").len(), 2);
        let tds = doc.elements_named("td");
        assert_eq!(tds.len(), 2);
        assert_eq!(doc.text_content(tds[1]), "inner");
        // Outer cell contains the inner table.
        assert_eq!(doc.node(doc.elements_named("table")[1]).parent, Some(tds[0]));
    }


    #[test]
    fn template_contents_fragment() {
        let doc = Document::parse(
            "<body><template><div>hi</div></template><p>after</p></body>",
        );
        let template = doc.elements_named("template")[0];
        let frag = doc.node(template).children[0];
        assert!(matches!(doc.node(frag).kind, NodeKind::DocumentFragment));
        assert_eq!(doc.node(frag).parent, Some(template));
        assert_eq!(child_elements(&doc, frag), vec!["div"]);
        let div = doc.elements_named("div")[0];
        assert_eq!(doc.node(div).parent, Some(frag));
        assert_eq!(doc.text_content(div), "hi");
        // Content after </template> lands back in the body.
        let body = body(&doc);
        assert_eq!(child_elements(&doc, body), vec!["template", "p"]);
        assert_eq!(doc.text_content(doc.elements_named("p")[0]), "after");
    }

    #[test]
    fn template_in_head_and_nested() {
        let doc = Document::parse("<template><span>x</span></template><p>y</p>");
        let head = doc.elements_named("head")[0];
        assert_eq!(doc.node(doc.elements_named("template")[0]).parent, Some(head));
        assert_eq!(doc.text_content(doc.elements_named("span")[0]), "x");
        assert_eq!(doc.text_content(doc.elements_named("p")[0]), "y");

        let doc = Document::parse("<template><template><b>deep</b></template></template>");
        assert_eq!(doc.elements_named("template").len(), 2);
        assert_eq!(doc.text_content(doc.elements_named("b")[0]), "deep");
    }

    #[test]
    fn template_inside_table_gets_table_modes() {
        let doc = Document::parse(
            "<table><template><tr><td>cell</td></tr></template><tr><td>body</td></tr></table>",
        );
        // The template's <tr> got an implied <tbody> inside the fragment.
        let template = doc.elements_named("template")[0];
        let frag = doc.node(template).children[0];
        assert!(child_elements(&doc, frag).contains(&"tbody".to_string()));
        assert_eq!(doc.elements_named("td").len(), 2);
        assert_eq!(doc.text_content(doc.elements_named("td")[0]), "cell");
        assert_eq!(doc.text_content(doc.elements_named("td")[1]), "body");
    }

    #[test]
    fn frameset_replaces_empty_body() {
        let doc = Document::parse(
            "<frameset cols=\"30%,70%\"><frame src=\"a.html\"><frame src=\"b.html\"><noframes>no frames</noframes></frameset>",
        );
        let html = doc.document_element().unwrap();
        assert_eq!(child_elements(&doc, html), vec!["head", "frameset"]);
        assert!(doc.elements_named("body").is_empty());
        let frameset = doc.elements_named("frameset")[0];
        assert_eq!(
            child_elements(&doc, frameset),
            vec!["frame", "frame", "noframes"]
        );
        assert_eq!(doc.text_content(doc.elements_named("noframes")[0]), "no frames");
        let frames = doc.elements_named("frame");
        assert_eq!(doc.get_attribute(frames[1], "src"), Some("b.html"));
    }

    #[test]
    fn frameset_ignored_after_body_content() {
        let doc = Document::parse("<p>text</p><frameset><frame></frameset>");
        assert!(doc.elements_named("frameset").is_empty());
        assert_eq!(doc.elements_named("body").len(), 1);
        assert_eq!(doc.text_content(doc.elements_named("p")[0]), "text");
    }

    #[test]
    fn select_structure_and_autoclose() {
        let doc = Document::parse(
            "<select name=\"s\"><option>a<option>b<optgroup label=\"g\"><option>c</optgroup><option>d</select>",
        );
        let select = doc.elements_named("select")[0];
        assert_eq!(doc.get_attribute(select, "name"), Some("s"));
        assert_eq!(
            child_elements(&doc, select),
            vec!["option", "option", "optgroup", "option"]
        );
        let options = doc.elements_named("option");
        assert_eq!(options.len(), 4);
        assert_eq!(doc.text_content(options[0]), "a");
        assert_eq!(doc.text_content(options[1]), "b");
        assert_eq!(doc.text_content(options[2]), "c");
        assert_eq!(doc.text_content(options[3]), "d");
        let optgroup = doc.elements_named("optgroup")[0];
        assert_eq!(child_elements(&doc, optgroup), vec!["option"]);
    }

    #[test]
    fn select_input_terminates_select() {
        let doc = Document::parse("<select><option>a</select><input type=\"text\">");
        assert_eq!(doc.elements_named("input").len(), 1);
        assert_eq!(doc.text_content(doc.elements_named("option")[0]), "a");

        let doc = Document::parse("<p>x</p><select><option>a<input>");
        // <input> inside select pops the select and is reconsumed.
        assert_eq!(doc.elements_named("input").len(), 1);
        let select = doc.elements_named("select")[0];
        assert_eq!(doc.node(doc.elements_named("input")[0]).parent, doc.node(select).parent);
    }

    #[test]
    fn select_in_table() {
        let doc = Document::parse(
            "<table><select><option>x</option></select><tr><td>c</td></tr></table>",
        );
        let body = body(&doc);
        assert_eq!(child_elements(&doc, body), vec!["select", "table"]);
        assert_eq!(doc.text_content(doc.elements_named("td")[0]), "c");
        assert_eq!(doc.text_content(doc.elements_named("option")[0]), "x");
    }

    #[test]
    fn image_start_tag_becomes_img() {
        let doc = Document::parse("<image src=\"a.png\" alt=\"pic\">");
        assert_eq!(doc.elements_named("img").len(), 1);
        assert!(doc.elements_named("image").is_empty());
        assert_eq!(
            doc.get_attribute(doc.elements_named("img")[0], "src"),
            Some("a.png")
        );
    }


    #[test]
    fn svg_foreign_content() {
        let doc = Document::parse(
            "<svg viewBox=\"0 0 100 100\"><circle cx=\"5\"/><rect x=\"1\"/><foreignObject><div>html</div></foreignObject><clipPath id=\"c\"><path d=\"M0 0\"/></clipPath></svg><p>after</p>",
        );
        let svg = doc.elements_named("svg")[0];
        assert_eq!(doc.get_attribute(svg, "viewBox"), Some("0 0 100 100"));
        assert_eq!(
            child_elements(&doc, svg),
            vec!["circle", "rect", "foreignObject", "clipPath"]
        );
        // Self-closing circle did not swallow its sibling.
        assert_eq!(doc.node(doc.elements_named("rect")[0]).parent, Some(svg));
        assert_eq!(doc.node(doc.elements_named("circle")[0]).parent, Some(svg));
        // Adjusted (camelCase) names are stored.
        assert_eq!(doc.elements_named("clipPath").len(), 1);
        assert!(doc.elements_named("clippath").is_empty());
        // HTML island inside foreignObject.
        let div = doc.elements_named("div")[0];
        assert_eq!(
            doc.node(div).parent,
            doc.elements_named("foreignObject").first().copied()
        );
        assert_eq!(doc.text_content(div), "html");
        // After </svg> we are back in the body.
        assert_eq!(doc.text_content(doc.elements_named("p")[0]), "after");
    }

    #[test]
    fn cdata_text_in_svg_and_math() {
        let doc =
            Document::parse("<svg><![CDATA[a<b&c]]><circle/></svg><math><![CDATA[x]]></math>");
        let svg = doc.elements_named("svg")[0];
        assert_eq!(doc.text_content(svg), "a<b&c");
        assert_eq!(child_elements(&doc, svg), vec!["circle"]);
        assert_eq!(doc.text_content(doc.elements_named("math")[0]), "x");
    }

    #[test]
    fn cdata_bogus_comment_in_html_content() {
        let doc = Document::parse("<div><![CDATA[x]]></div>");
        let div = doc.elements_named("div")[0];
        assert_eq!(doc.text_content(div), "");
        let has_comment = doc.node(div).children.iter().any(|&id| {
            matches!(doc.node(id).kind, NodeKind::Comment(ref data) if data == "[CDATA[x]]")
        });
        assert!(has_comment);
    }

    #[test]
    fn cdata_unterminated_at_eof_in_svg() {
        let doc = Document::parse("<svg><![CDATA[x");
        assert_eq!(doc.text_content(doc.elements_named("svg")[0]), "x");
    }

    #[test]
    fn cdata_directly_in_foreign_object() {
        let doc = Document::parse("<svg><foreignObject><![CDATA[x]]></foreignObject></svg>");
        assert_eq!(
            doc.text_content(doc.elements_named("foreignObject")[0]),
            "x"
        );
    }

    #[test]
    fn svg_breakout_closes_foreign_elements() {
        let doc = Document::parse("<svg><p>text</p></svg><p>after</p>");
        let ps = doc.elements_named("p");
        assert_eq!(ps.len(), 2);
        let body = body(&doc);
        assert_eq!(doc.node(ps[0]).parent, Some(body));
        assert_eq!(doc.node(ps[1]).parent, Some(body));
        assert_eq!(doc.text_content(ps[0]), "text");
        assert_eq!(doc.text_content(ps[1]), "after");
    }

    #[test]
    fn mathml_content_and_attributes() {
        let doc = Document::parse(
            "<math><mi>x</mi><annotation-xml encoding=\"text/html\" definitionurl=\"http://ex.com/d\"><span>html</span></annotation-xml></math>",
        );
        assert_eq!(doc.text_content(doc.elements_named("mi")[0]), "x");
        let annot = doc.elements_named("annotation-xml")[0];
        assert_eq!(
            doc.get_attribute(annot, "definitionURL"),
            Some("http://ex.com/d")
        );
        let span = doc.elements_named("span")[0];
        assert_eq!(doc.node(span).parent, Some(annot));
        assert_eq!(doc.text_content(span), "html");
    }

    #[test]
    fn nested_svg_inside_foreign_object() {
        let doc = Document::parse(
            "<svg><foreignObject><div><svg><circle/></svg></div></foreignObject></svg>",
        );
        assert_eq!(doc.elements_named("svg").len(), 2);
        let inner = doc.elements_named("svg")[1];
        assert_eq!(
            doc.node(doc.elements_named("circle")[0]).parent,
            Some(inner)
        );
    }

    #[test]
    fn html_self_closing_flag_still_ignored() {
        let doc = Document::parse("<div/>text");
        assert_eq!(doc.text_content(doc.elements_named("div")[0]), "text");
    }


    #[test]
    fn adoption_agency_misnested_formatting() {
        // <b><i>x</b>y</i>: </b> closes b and i; the following text
        // reconstructs a fresh <i> as a sibling.
        let doc = Document::parse("<b><i>x</b>y</i>");
        let body = body(&doc);
        assert_eq!(child_elements(&doc, body), vec!["b", "i"]);
        let b = doc.elements_named("b")[0];
        assert_eq!(child_elements(&doc, b), vec!["i"]);
        assert_eq!(doc.text_content(doc.elements_named("i")[0]), "x");
        assert_eq!(doc.text_content(doc.elements_named("i")[1]), "y");
    }

    #[test]
    fn adoption_agency_furthest_block() {
        // <b>1<p>2</b>3: adoption moves the <p> out of <b> and wraps
        // its contents in a clone of <b>.
        let doc = Document::parse("<b>1<p>2</b>3");
        let body = body(&doc);
        assert_eq!(child_elements(&doc, body), vec!["b", "p"]);
        assert_eq!(doc.text_content(doc.elements_named("b")[0]), "1");
        let p = doc.elements_named("p")[0];
        assert_eq!(child_elements(&doc, p), vec!["b"]);
        assert_eq!(doc.text_content(p), "23");
    }

    #[test]
    fn formatting_reconstruction_after_paragraph() {
        // </p> pops <b> implicitly; following text reconstructs it.
        let doc = Document::parse("<p><b>bold</p>text");
        let body = body(&doc);
        assert_eq!(child_elements(&doc, body), vec!["p", "b"]);
        assert_eq!(doc.text_content(doc.elements_named("b")[0]), "bold");
        assert_eq!(doc.text_content(doc.elements_named("b")[1]), "text");
    }

    #[test]
    fn nested_anchor_closes_previous() {
        let doc = Document::parse("<a href=\"1\">one<a href=\"2\">two</a>");
        let anchors = doc.elements_named("a");
        assert_eq!(anchors.len(), 2);
        assert_eq!(doc.text_content(anchors[0]), "one");
        assert_eq!(doc.text_content(anchors[1]), "two");
        assert_eq!(doc.get_attribute(anchors[1], "href"), Some("2"));
    }

    #[test]
    fn anchor_with_block_uses_adoption() {
        // Classic AAA shape: the second <a> start tag adopts.
        let doc = Document::parse("<a>1<p>2<a>3");
        let anchors = doc.elements_named("a");
        assert_eq!(anchors.len(), 3);
        // First <a> keeps "1"; the cloned <a> inside <p> wraps "2";
        // the new <a> wraps "3".
        assert_eq!(doc.text_content(anchors[0]), "1");
        assert_eq!(doc.text_content(doc.elements_named("p")[0]), "23");
    }

    #[test]
    fn formatting_survives_inline_flow() {
        let doc = Document::parse("<p>Hello <b>world</b> again</p>");
        assert_eq!(doc.text_content(doc.elements_named("p")[0]), "Hello world again");
        assert_eq!(doc.text_content(doc.elements_named("b")[0]), "world");
        // A stray formatting end tag is ignored.
        let doc = Document::parse("x</b>y");
        assert_eq!(doc.text_content(body(&doc)), "xy");
    }

    }
}
