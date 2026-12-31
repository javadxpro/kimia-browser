//! KIMIA layout engine (subset): resolves styles for the document
//! tree, lays out block and inline content into a box tree with
//! absolute border-box rectangles, and emits a simple paint list.
//!
//! Text is measured with a fixed metric (0.6em advance per
//! character, greedy word wrapping, whitespace collapsing outside
//! `pre`). Vertical margins collapse between siblings; parent/child
//! margin collapsing, floats, positioning, and proper table/line-box
//! alignment are deliberate subset gaps (see kimia-core/README.md).
//! Replaced elements (`img`, `input`, `button`, `select`,
//! `textarea`, `iframe`, `canvas`, `video`, `embed`, `object`) are
//! sized from CSS, then HTML attributes, then UA defaults.

pub mod style;

pub use style::{Color, ComputedStyle, Display, Length};

use kimia_dom::{Document, NodeId, NodeKind};
use style::{computed_style, parse_stylesheet, Rule};

/// An axis-aligned rectangle in CSS pixels (border box for layout
/// boxes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxKind {
    Block,
    Inline,
    Text,
    Atomic,
}

/// A laid-out box. Rectangles are border boxes in viewport
/// coordinates.
#[derive(Debug)]
pub struct LayoutBox {
    /// DOM node this box was generated for.
    pub node: NodeId,
    pub kind: BoxKind,
    pub rect: Rect,
    /// Resolved margins [top, right, bottom, left] in px.
    pub margin: [f64; 4],
    /// Resolved paddings [top, right, bottom, left] in px.
    pub padding: [f64; 4],
    pub border_width: f64,
    pub border_color: Color,
    pub background: Option<Color>,
    pub color: Color,
    pub font_size: f64,
    /// Text content for `BoxKind::Text` fragments.
    pub text: Option<String>,
    pub children: Vec<LayoutBox>,
}

/// A single paint operation, in painter's order.
#[derive(Debug, Clone, PartialEq)]
pub enum PaintOp {
    Fill(Rect, Color),
    Text {
        rect: Rect,
        text: String,
        color: Color,
        font_size: f64,
    },
}

/// Lays out a document at the given viewport width and returns the
/// root (`<html>`) box.
pub fn layout_document(doc: &Document, viewport_width: f64) -> LayoutBox {
    let mut rules: Vec<Rule> = Vec::new();
    for id in 0..doc.nodes().len() {
        if doc.element_name(id) == Some("style") {
            rules.extend(parse_stylesheet(&doc.text_content(id), viewport_width));
        }
    }
    let ctx = Ctx { doc, rules };
    let initial = ComputedStyle::initial();
    let root = doc.document_element().unwrap_or(doc.root);
    let root_style = ctx.style_of(root, &initial);
    ctx.layout_block(root, &root_style, 0.0, viewport_width, 0.0)
}

/// Flattens a box tree into paint operations (backgrounds, borders,
/// then text, depth-first in document order).
pub fn paint(root: &LayoutBox) -> Vec<PaintOp> {
    let mut ops = Vec::new();
    paint_into(root, &mut ops);
    ops
}

fn paint_into(b: &LayoutBox, ops: &mut Vec<PaintOp>) {
    if let Some(bg) = b.background {
        ops.push(PaintOp::Fill(b.rect, bg));
    }
    let bw = b.border_width;
    if bw > 0.0 {
        let (x, y, w, h) = (b.rect.x, b.rect.y, b.rect.width, b.rect.height);
        let inner_h = (h - 2.0 * bw).max(0.0);
        ops.push(PaintOp::Fill(Rect { x, y, width: w, height: bw }, b.border_color));
        ops.push(PaintOp::Fill(
            Rect { x, y: y + h - bw, width: w, height: bw },
            b.border_color,
        ));
        ops.push(PaintOp::Fill(
            Rect { x, y: y + bw, width: bw, height: inner_h },
            b.border_color,
        ));
        ops.push(PaintOp::Fill(
            Rect { x: x + w - bw, y: y + bw, width: bw, height: inner_h },
            b.border_color,
        ));
    }
    if b.kind == BoxKind::Text {
        if let Some(text) = &b.text {
            ops.push(PaintOp::Text {
                rect: b.rect,
                text: text.clone(),
                color: b.color,
                font_size: b.font_size,
            });
        }
    }
    for child in &b.children {
        paint_into(child, ops);
    }
}

struct Ctx<'a> {
    doc: &'a Document,
    rules: Vec<Rule>,
}

fn is_atomic_tag(tag: &str) -> bool {
    matches!(
        tag,
        "img" | "input" | "button" | "select" | "textarea" | "iframe" | "canvas" | "video"
            | "embed" | "object"
    )
}

fn is_collapsible_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0C' | '\r')
}

fn resolve_edges(edges: [Length; 4], font_size: f64, base: Option<f64>) -> [f64; 4] {
    edges.map(|l| l.resolve(font_size, base).unwrap_or(0.0))
}

fn parse_dimension(value: &str) -> Option<f64> {
    let trimmed = value.trim();
    let mut end = 0;
    for (i, c) in trimmed.char_indices() {
        if c.is_ascii_digit() || c == '.' {
            end = i + c.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        None
    } else {
        trimmed[..end].parse::<f64>().ok()
    }
}

impl<'a> Ctx<'a> {
    fn style_of(&self, node: NodeId, parent: &ComputedStyle) -> ComputedStyle {
        computed_style(self.doc, node, parent, &self.rules, 0)
    }

    fn tag_of(&self, node: NodeId) -> &str {
        self.doc.element_name(node).unwrap_or("")
    }

    fn attr_dimension(&self, node: NodeId, name: &str) -> Option<f64> {
        self.doc
            .get_attribute(node, name)
            .and_then(parse_dimension)
    }

    /// Intrinsic size (width, height) of a replaced element: CSS,
    /// then HTML attributes, then UA defaults.
    fn atomic_size(&self, node: NodeId, style: &ComputedStyle, cb_width: f64) -> (f64, f64) {
        let tag = self.tag_of(node).to_string();
        let css_w = style.width.resolve(style.font_size, Some(cb_width));
        let css_h = style.height.resolve(style.font_size, None);
        let (w, h) = match tag.as_str() {
            "img" | "iframe" | "canvas" | "video" | "embed" | "object" => (
                css_w
                    .or_else(|| self.attr_dimension(node, "width"))
                    .unwrap_or(300.0),
                css_h
                    .or_else(|| self.attr_dimension(node, "height"))
                    .unwrap_or(150.0),
            ),
            "input" => (
                css_w
                    .or_else(|| self.attr_dimension(node, "width"))
                    .unwrap_or(170.0),
                css_h
                    .or_else(|| self.attr_dimension(node, "height"))
                    .unwrap_or(22.0),
            ),
            "button" => {
                let text_w = self.doc.text_content(node).chars().count() as f64
                    * style.char_width();
                (
                    css_w.unwrap_or(text_w + 16.0),
                    css_h.unwrap_or(style.line_height_px() + 6.0),
                )
            }
            "select" => (css_w.unwrap_or(160.0), css_h.unwrap_or(22.0)),
            "textarea" => {
                let cols = self.attr_dimension(node, "cols").unwrap_or(20.0);
                let rows = self.attr_dimension(node, "rows").unwrap_or(2.0);
                (
                    css_w.unwrap_or(cols * style.char_width() + 8.0),
                    css_h.unwrap_or(rows * style.line_height_px() + 8.0),
                )
            }
            _ => (0.0, 0.0),
        };
        (w.max(0.0), h.max(0.0))
    }

    fn layout_block(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        cb_x: f64,
        cb_width: f64,
        border_top: f64,
    ) -> LayoutBox {
        let font = style.font_size;
        let pad = resolve_edges(style.padding, font, Some(cb_width));
        let border = style.border_width;
        let mt = style.margin[0].resolve(font, Some(cb_width)).unwrap_or(0.0);
        let mb = style.margin[2].resolve(font, Some(cb_width)).unwrap_or(0.0);

        let tag = self.tag_of(node).to_string();
        let atomic = if is_atomic_tag(&tag) {
            Some(self.atomic_size(node, style, cb_width))
        } else {
            None
        };
        let width_def = match atomic {
            Some((w, _)) => Some(w),
            None => style.width.resolve(font, Some(cb_width)),
        };

        let (ml, mr, content_w) = match width_def {
            Some(w) => {
                let ml = style.margin[3].resolve(font, Some(cb_width));
                let mr = style.margin[1].resolve(font, Some(cb_width));
                let rest = cb_width - w - pad[1] - pad[3] - 2.0 * border;
                let (ml, mr) = match (ml, mr) {
                    (None, None) => {
                        let each = (rest / 2.0).max(0.0);
                        (each, each)
                    }
                    (None, Some(r)) => ((rest - r).max(0.0), r),
                    (Some(l), None) => (l, (rest - l).max(0.0)),
                    (Some(l), Some(r)) => (l, r),
                };
                (ml, mr, w.max(0.0))
            }
            None => {
                let ml = style.margin[3].resolve(font, Some(cb_width)).unwrap_or(0.0);
                let mr = style.margin[1].resolve(font, Some(cb_width)).unwrap_or(0.0);
                let w = (cb_width - ml - mr - pad[1] - pad[3] - 2.0 * border).max(0.0);
                (ml, mr, w)
            }
        };

        let x = cb_x + ml;
        let y = border_top;
        let content_x = x + border + pad[3];
        let content_y = y + border + pad[0];
        let (children, auto_h) = self.layout_children(node, style, content_x, content_y, content_w);
        let content_h = match atomic {
            Some((_, h)) => h,
            None => style.height.resolve(font, None).unwrap_or(auto_h).max(0.0),
        };

        LayoutBox {
            node,
            kind: if atomic.is_some() {
                BoxKind::Atomic
            } else {
                BoxKind::Block
            },
            rect: Rect {
                x,
                y,
                width: content_w + pad[1] + pad[3] + 2.0 * border,
                height: content_h + pad[0] + pad[2] + 2.0 * border,
            },
            margin: [mt, mr, mb, ml],
            padding: pad,
            border_width: border,
            border_color: style.border_color,
            background: style.background,
            color: style.color,
            font_size: font,
            text: None,
            children,
        }
    }

    fn run_is_whitespace_only(&self, run: &[NodeId]) -> bool {
        run.iter().all(|&id| match &self.doc.node(id).kind {
            NodeKind::Text(text) => text.chars().all(is_collapsible_space),
            _ => false,
        })
    }

    fn layout_children(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        content_x: f64,
        content_top: f64,
        content_w: f64,
    ) -> (Vec<LayoutBox>, f64) {
        let mut boxes: Vec<LayoutBox> = Vec::new();
        let mut cursor = content_top;
        let mut prev_bottom = 0.0f64;
        let mut run: Vec<NodeId> = Vec::new();

        let child_ids: Vec<NodeId> = self.doc.node(node).children.clone();
        for child in child_ids {
            match self.doc.node(child).kind.clone() {
                NodeKind::Text(_) => run.push(child),
                NodeKind::Element { .. } => {
                    let cs = self.style_of(child, style);
                    match cs.display {
                        Display::None => {}
                        Display::Inline => run.push(child),
                        Display::Block => {
                            // Flush the pending inline run.
                            if !run.is_empty() && !self.run_is_whitespace_only(&run) {
                                cursor += prev_bottom;
                                prev_bottom = 0.0;
                                let (mut inline_boxes, h) = self.layout_inline_run(
                                    &run,
                                    node,
                                    style,
                                    content_x,
                                    content_w,
                                    cursor,
                                );
                                cursor += h;
                                boxes.append(&mut inline_boxes);
                            }
                            run.clear();
                            let mt = cs
                                .margin[0]
                                .resolve(cs.font_size, Some(content_w))
                                .unwrap_or(0.0);
                            let gap = prev_bottom.max(mt);
                            let child_top = cursor + gap;
                            let b =
                                self.layout_block(child, &cs, content_x, content_w, child_top);
                            cursor = child_top + b.rect.height;
                            prev_bottom = cs
                                .margin[2]
                                .resolve(cs.font_size, Some(content_w))
                                .unwrap_or(0.0);
                            boxes.push(b);
                        }
                    }
                }
                _ => {}
            }
        }
        if !run.is_empty() && !self.run_is_whitespace_only(&run) {
            cursor += prev_bottom;
            prev_bottom = 0.0;
            let (mut inline_boxes, h) =
                self.layout_inline_run(&run, node, style, content_x, content_w, cursor);
            cursor += h;
            boxes.append(&mut inline_boxes);
        }
        (boxes, cursor - content_top + prev_bottom)
    }

    fn layout_inline_run(
        &self,
        items: &[NodeId],
        container_node: NodeId,
        parent_style: &ComputedStyle,
        x: f64,
        width: f64,
        top: f64,
    ) -> (Vec<LayoutBox>, f64) {
        let mut atoms: Vec<Atom> = Vec::new();
        let mut pending_space = false;
        for &item in items {
            self.flatten(
                item,
                parent_style,
                None,
                width,
                &mut atoms,
                &mut pending_space,
            );
        }
        let mut boxes: Vec<LayoutBox> = Vec::new();
        let mut line: Vec<(Atom, f64)> = Vec::new();
        let mut pen = x;
        let mut line_top = top;
        let mut last_solid = false;
        let container_lh = parent_style.line_height_px();
        for atom in atoms {
            match atom {
                Atom::Break { line_height: blh } => {
                    emit_line(
                        &line,
                        &mut boxes,
                        &mut line_top,
                        container_lh.max(blh),
                        container_node,
                    );
                    line.clear();
                    pen = x;
                    last_solid = false;
                }
                Atom::Space { width: sw, .. } => {
                    if last_solid && pen + sw <= x + width {
                        pen += sw;
                        last_solid = false;
                    }
                }
                solid @ (Atom::Word { .. } | Atom::Atomic { .. }) => {
                    let aw = solid.width();
                    if !line.is_empty() && pen + aw > x + width {
                        emit_line(&line, &mut boxes, &mut line_top, container_lh, container_node);
                        line.clear();
                        pen = x;
                    }
                    line.push((solid, pen));
                    pen += aw;
                    last_solid = true;
                }
            }
        }
        emit_line(&line, &mut boxes, &mut line_top, container_lh, container_node);
        (boxes, line_top - top)
    }

    fn flatten(
        &self,
        node: NodeId,
        parent_style: &ComputedStyle,
        owner: Option<NodeId>,
        cb_width: f64,
        out: &mut Vec<Atom>,
        space_pending: &mut bool,
    ) {
        match self.doc.node(node).kind.clone() {
            NodeKind::Text(text) => {
                if parent_style.white_space_pre {
                    *space_pending = false;
                    for (i, segment) in text.split('\n').enumerate() {
                        if i > 0 {
                            out.push(Atom::Break {
                                line_height: parent_style.line_height_px(),
                            });
                        }
                        let segment = segment.strip_suffix('\r').unwrap_or(segment);
                        if !segment.is_empty() {
                            out.push(make_word(segment.to_string(), parent_style, owner));
                        }
                    }
                } else {
                    let mut word = String::new();
                    for c in text.chars() {
                        if is_collapsible_space(c) {
                            if !word.is_empty() {
                                out.push(make_word(
                                    std::mem::take(&mut word),
                                    parent_style,
                                    owner,
                                ));
                            }
                            *space_pending = true;
                        } else {
                            if *space_pending && word.is_empty() {
                                out.push(Atom::Space {
                                    width: parent_style.char_width(),
                                    owner,
                                });
                                *space_pending = false;
                            }
                            word.push(c);
                        }
                    }
                    if !word.is_empty() {
                        out.push(make_word(word, parent_style, owner));
                    }
                }
            }
            NodeKind::Element { .. } => {
                let st = self.style_of(node, parent_style);
                if st.display == Display::None {
                    return;
                }
                let tag = self.tag_of(node).to_string();
                if tag == "br" {
                    out.push(Atom::Break {
                        line_height: st.line_height_px(),
                    });
                    *space_pending = false;
                    return;
                }
                if is_atomic_tag(&tag) {
                    if *space_pending {
                        out.push(Atom::Space {
                            width: parent_style.char_width(),
                            owner,
                        });
                        *space_pending = false;
                    }
                    let (w, h) = self.atomic_size(node, &st, cb_width);
                    out.push(Atom::Atomic {
                        node,
                        width: w,
                        height: h,
                        owner,
                    });
                    return;
                }
                let child_ids: Vec<NodeId> = self.doc.node(node).children.clone();
                for child in child_ids {
                    self.flatten(child, &st, Some(node), cb_width, out, space_pending);
                }
            }
            _ => {}
        }
    }
}

enum Atom {
    Word {
        text: String,
        width: f64,
        font_size: f64,
        line_height: f64,
        color: Color,
        owner: Option<NodeId>,
    },
    Space {
        width: f64,
        owner: Option<NodeId>,
    },
    Atomic {
        node: NodeId,
        width: f64,
        height: f64,
        owner: Option<NodeId>,
    },
    Break {
        line_height: f64,
    },
}

impl Atom {
    fn width(&self) -> f64 {
        match self {
            Atom::Word { width, .. } => *width,
            Atom::Space { width, .. } => *width,
            Atom::Atomic { width, .. } => *width,
            Atom::Break { .. } => 0.0,
        }
    }

    fn height(&self) -> f64 {
        match self {
            Atom::Word { line_height, .. } => *line_height,
            Atom::Atomic { height, .. } => *height,
            _ => 0.0,
        }
    }

    fn owner(&self) -> Option<NodeId> {
        match self {
            Atom::Word { owner, .. } => *owner,
            Atom::Space { owner, .. } => *owner,
            Atom::Atomic { owner, .. } => *owner,
            Atom::Break { .. } => None,
        }
    }
}

/// Emits boxes for one completed line (atoms with their absolute x
/// positions) and advances `line_top` by the line height.
fn emit_line(
    line: &[(Atom, f64)],
    boxes: &mut Vec<LayoutBox>,
    line_top: &mut f64,
    container_line_height: f64,
    container_node: NodeId,
) {
    let mut height = container_line_height;
    for (atom, _) in line {
        height = height.max(atom.height());
    }
    let mut i = 0;
    while i < line.len() {
        let owner = line[i].0.owner();
        let mut fragments: Vec<LayoutBox> = Vec::new();
        while i < line.len() && line[i].0.owner() == owner {
            let (atom, ax) = &line[i];
            match atom {
                Atom::Word {
                    text,
                    width,
                    font_size,
                    line_height,
                    color,
                    ..
                } => {
                    fragments.push(LayoutBox {
                        node: owner.unwrap_or(container_node),
                        kind: BoxKind::Text,
                        rect: Rect {
                            x: *ax,
                            y: *line_top + (height - *line_height),
                            width: *width,
                            height: *line_height,
                        },
                        margin: [0.0; 4],
                        padding: [0.0; 4],
                        border_width: 0.0,
                        border_color: Color::BLACK,
                        background: None,
                        color: *color,
                        font_size: *font_size,
                        text: Some(text.clone()),
                        children: Vec::new(),
                    });
                }
                Atom::Atomic {
                    node,
                    width,
                    height: ah,
                    ..
                } => {
                    fragments.push(LayoutBox {
                        node: *node,
                        kind: BoxKind::Atomic,
                        rect: Rect {
                            x: *ax,
                            y: *line_top + height - *ah,
                            width: *width,
                            height: *ah,
                        },
                        margin: [0.0; 4],
                        padding: [0.0; 4],
                        border_width: 0.0,
                        border_color: Color::BLACK,
                        background: None,
                        color: Color::BLACK,
                        font_size: 0.0,
                        text: None,
                        children: Vec::new(),
                    });
                }
                _ => {}
            }
            i += 1;
        }
        match owner {
            Some(owner_node) => {
                if fragments.is_empty() {
                    continue;
                }
                let mut min_x = f64::INFINITY;
                let mut min_y = f64::INFINITY;
                let mut max_r = f64::NEG_INFINITY;
                let mut max_b = f64::NEG_INFINITY;
                for f in &fragments {
                    min_x = min_x.min(f.rect.x);
                    min_y = min_y.min(f.rect.y);
                    max_r = max_r.max(f.rect.right());
                    max_b = max_b.max(f.rect.bottom());
                }
                boxes.push(LayoutBox {
                    node: owner_node,
                    kind: BoxKind::Inline,
                    rect: Rect {
                        x: min_x,
                        y: min_y,
                        width: max_r - min_x,
                        height: max_b - min_y,
                    },
                    margin: [0.0; 4],
                    padding: [0.0; 4],
                    border_width: 0.0,
                    border_color: Color::BLACK,
                    background: None,
                    color: Color::BLACK,
                    font_size: 0.0,
                    text: None,
                    children: fragments,
                });
            }
            None => boxes.extend(fragments),
        }
    }
    *line_top += height;
}

fn make_word(text: String, style: &ComputedStyle, owner: Option<NodeId>) -> Atom {
    Atom::Word {
        width: text.chars().count() as f64 * style.char_width(),
        text,
        font_size: style.font_size,
        line_height: style.line_height_px(),
        color: style.color,
        owner,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kimia_dom::Document;

    fn lay(html: &str, viewport: f64) -> (Document, LayoutBox) {
        let doc = Document::parse(html);
        let root = layout_document(&doc, viewport);
        (doc, root)
    }

    fn named<'a>(doc: &Document, root: &'a LayoutBox, tag: &str) -> Vec<&'a LayoutBox> {
        fn walk<'a>(
            doc: &Document,
            b: &'a LayoutBox,
            tag: &str,
            out: &mut Vec<&'a LayoutBox>,
        ) {
            // Element boxes only: text fragments also carry the
            // container's node id and must not be counted here.
            if b.kind != BoxKind::Text && doc.element_name(b.node) == Some(tag) {
                out.push(b);
            }
            for c in &b.children {
                walk(doc, c, tag, out);
            }
        }
        let mut out = Vec::new();
        walk(doc, root, tag, &mut out);
        out
    }

    fn all_texts(b: &LayoutBox, out: &mut String) {
        if let Some(t) = &b.text {
            out.push_str(t);
        }
        for c in &b.children {
            all_texts(c, out);
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn block_stacking_with_sibling_margin_collapse() {
        let (doc, root) = lay("<p>Hello</p><p>World</p>", 800.0);
        let body = named(&doc, &root, "body")[0];
        assert!(close(body.rect.x, 8.0), "body x {}", body.rect.x);
        assert!(close(body.rect.width, 784.0), "body w {}", body.rect.width);
        let ps = named(&doc, &root, "p");
        assert_eq!(ps.len(), 2);
        // body margin 8 + p margin-top 16 (no parent/child collapse).
        assert!(close(ps[0].rect.y, 24.0), "p1 y {}", ps[0].rect.y);
        assert!(close(ps[0].rect.height, 19.2), "p1 h {}", ps[0].rect.height);
        // Sibling margins collapse to max(16, 16), not 32.
        assert!(close(ps[1].rect.y, 59.2), "p2 y {}", ps[1].rect.y);
    }

    #[test]
    fn text_wraps_to_multiple_lines() {
        let (doc, root) = lay(
            "<div style=\"width: 96px\">aaaa bbbb cccc dddd</div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        assert!(close(div.rect.width, 96.0));
        // Two 9.6px/char words + space fit per 96px line => 2 lines.
        assert!(close(div.rect.height, 38.4), "div h {}", div.rect.height);
    }

    #[test]
    fn display_none_removes_subtree() {
        let (doc, root) = lay(
            "<div>a</div><div style=\"display: none\">hidden</div><div>b</div>",
            800.0,
        );
        assert_eq!(named(&doc, &root, "div").len(), 2);
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        assert!(!texts.contains("hidden"), "{texts}");
        assert!(texts.contains('a') && texts.contains('b'));
    }

    #[test]
    fn stylesheet_specificity_and_order() {
        let (doc, root) = lay(
            "<style>div{width:100px} .w{width:200px} #i{width:300px}</style><div class=\"w\" id=\"i\">x</div><div class=\"w\">y</div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert_eq!(divs.len(), 2);
        assert!(close(divs[0].rect.width, 300.0), "{}", divs[0].rect.width);
        assert!(close(divs[1].rect.width, 200.0), "{}", divs[1].rect.width);
    }

    #[test]
    fn stylesheet_descendant_selector() {
        let (doc, root) = lay(
            "<style>div p { margin-top: 40px }</style><div><p>a</p></div><p>b</p>",
            800.0,
        );
        let ps = named(&doc, &root, "p");
        assert!(close(ps[0].rect.y, 48.0), "p1 y {}", ps[0].rect.y);
        // div height includes p1 bottom margin (subset: no
        // parent/child collapse): 8 + 40 + 19.2 + 16 = 83.2, then
        // p2's collapsed top margin 16 => 99.2.
        assert!(close(ps[1].rect.y, 99.2), "p2 y {}", ps[1].rect.y);
    }

    #[test]
    fn percent_width_and_auto_margins() {
        let (doc, root) = lay("<div style=\"width: 50%\">x</div>", 800.0);
        let div = named(&doc, &root, "div")[0];
        assert!(close(div.rect.width, 392.0), "{}", div.rect.width);

        let (doc, root) = lay(
            "<div style=\"width: 100px; margin-left: auto; margin-right: auto\">x</div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        // (784 - 100) / 2 = 342 leftover each side + body margin 8.
        assert!(close(div.rect.x, 350.0), "{}", div.rect.x);
    }

    #[test]
    fn heading_ua_sizes() {
        let (doc, root) = lay("<h1>Title</h1>", 800.0);
        let h1 = named(&doc, &root, "h1")[0];
        // font 32px, margin-top .67em = 21.44, line height 38.4.
        assert!(close(h1.font_size, 32.0), "h1 font {}", h1.font_size);
        assert!(close(h1.rect.y, 29.44), "{}", h1.rect.y);
        assert!(close(h1.rect.height, 38.4), "{}", h1.rect.height);
    }

    #[test]
    fn img_atomic_sizing() {
        let (doc, root) = lay("<p><img src=\"x\" width=\"120\" height=\"80\"></p>", 800.0);
        let img = named(&doc, &root, "img")[0];
        assert_eq!(img.kind, BoxKind::Atomic);
        assert!(close(img.rect.width, 120.0) && close(img.rect.height, 80.0));
        let p = named(&doc, &root, "p")[0];
        assert!(close(p.rect.height, 80.0), "p h {}", p.rect.height);
    }

    #[test]
    fn pre_preserves_lines_without_wrapping() {
        let (doc, root) = lay(
            "<pre style=\"width: 60px\">line1\nlonger line two</pre>",
            800.0,
        );
        let pre = named(&doc, &root, "pre")[0];
        assert!(close(pre.rect.height, 38.4), "pre h {}", pre.rect.height);
    }

    #[test]
    fn inline_element_boxes_exist() {
        let (doc, root) = lay("<p>a <b>bold</b> c</p>", 800.0);
        let bs = named(&doc, &root, "b");
        assert_eq!(bs.len(), 1);
        assert_eq!(bs[0].kind, BoxKind::Inline);
        let mut texts = String::new();
        all_texts(bs[0], &mut texts);
        assert_eq!(texts, "bold");
    }

    #[test]
    fn paint_emits_background_and_text() {
        let (doc, root) = lay(
            "<div style=\"background-color: #ff0000; width: 10px; height: 10px\"></div><p style=\"color: rgb(0, 0, 255)\">hi</p>",
            800.0,
        );
        let _ = &doc;
        let ops = paint(&root);
        assert!(ops.iter().any(|op| matches!(
            op,
            PaintOp::Fill(r, c) if *c == Color { r: 255, g: 0, b: 0 } && close(r.width, 10.0)
        )));
        assert!(ops.iter().any(|op| matches!(
            op,
            PaintOp::Text { text, color, .. }
                if text == "hi" && *color == Color { r: 0, g: 0, b: 255 }
        )));
    }

    #[test]
    fn child_and_descendant_combinators() {
        let (doc, root) = lay(
            "<style>div > p { margin-top: 40px } section p { margin-bottom: 41px }</style>
             <div><section><p>a</p></section><p>b</p></div>",
            800.0,
        );
        let ps = named(&doc, &root, "p");
        assert_eq!(ps.len(), 2);
        // Nested p: not a child of div (UA margin-top 1em = 16px),
        // but descendant of section (margin-bottom 41px).
        assert!(close(ps[0].margin[0], 16.0), "nested mt {}", ps[0].margin[0]);
        assert!(close(ps[0].margin[2], 41.0), "nested mb {}", ps[0].margin[2]);
        // Direct child p gets the child-combinator rule.
        assert!(close(ps[1].margin[0], 40.0), "child mt {}", ps[1].margin[0]);
    }

    #[test]
    fn sibling_combinators() {
        let (doc, root) = lay(
            "<style>h2 + p { margin-top: 30px } h2 ~ span { margin-bottom: 31px; display: block }</style>
             <span>z</span><h2>t</h2><p>a</p><p>b</p><span>c</span><span>d</span>",
            800.0,
        );
        let ps = named(&doc, &root, "p");
        assert_eq!(ps.len(), 2);
        assert!(close(ps[0].margin[0], 30.0), "adjacent mt {}", ps[0].margin[0]);
        // Second p is not adjacent to h2: UA margin-top 1em.
        assert!(close(ps[1].margin[0], 16.0), "non-adjacent mt {}", ps[1].margin[0]);
        let spans = named(&doc, &root, "span");
        assert_eq!(spans.len(), 3);
        // The span before h2 is not a following sibling.
        assert!(close(spans[0].margin[2], 0.0), "leading span mb {}", spans[0].margin[2]);
        assert!(close(spans[1].margin[2], 31.0), "following span mb {}", spans[1].margin[2]);
        assert!(close(spans[2].margin[2], 31.0), "following span2 mb {}", spans[2].margin[2]);
    }

    #[test]
    fn structural_pseudo_classes() {
        let (doc, root) = lay(
            "<style>
               li:first-child { margin-top: 11px }
               li:last-child { margin-bottom: 12px }
               li:nth-child(2) { margin-top: 22px }
               li:nth-child(odd) { margin-bottom: 13px }
               li:nth-of-type(3) { margin-top: 33px }
             </style>
             <ul><li>a</li><li>b</li><li>c</li><li>d</li></ul>",
            800.0,
        );
        let lis = named(&doc, &root, "li");
        assert_eq!(lis.len(), 4);
        assert!(close(lis[0].margin[0], 11.0) && close(lis[0].margin[2], 13.0),
            "li1 mt {} mb {}", lis[0].margin[0], lis[0].margin[2]);
        assert!(close(lis[1].margin[0], 22.0) && close(lis[1].margin[2], 0.0),
            "li2 mt {} mb {}", lis[1].margin[0], lis[1].margin[2]);
        assert!(close(lis[2].margin[0], 33.0) && close(lis[2].margin[2], 13.0),
            "li3 mt {} mb {}", lis[2].margin[0], lis[2].margin[2]);
        assert!(close(lis[3].margin[0], 0.0) && close(lis[3].margin[2], 12.0),
            "li4 mt {} mb {}", lis[3].margin[0], lis[3].margin[2]);
    }

    #[test]
    fn media_query_width_features() {
        let css = "<style>
                     p { margin-top: 5px }
                     @media (min-width: 600px) { p { margin-top: 55px } }
                     @media screen and (max-width: 500px) { p { margin-bottom: 56px } }
                   </style><p>x</p>";
        let (doc, root) = lay(css, 800.0);
        let p = named(&doc, &root, "p")[0];
        assert!(close(p.margin[0], 55.0), "wide mt {}", p.margin[0]);
        assert!(close(p.margin[2], 16.0), "wide mb {}", p.margin[2]);
        let (doc, root) = lay(css, 400.0);
        let p = named(&doc, &root, "p")[0];
        assert!(close(p.margin[0], 5.0), "narrow mt {}", p.margin[0]);
        assert!(close(p.margin[2], 56.0), "narrow mb {}", p.margin[2]);
    }

    #[test]
    fn stylesheet_margin_override() {
        let (doc, root) = lay("<style>p{margin-top:0}</style><p>x</p>", 800.0);
        let p = named(&doc, &root, "p")[0];
        assert!(close(p.rect.y, 8.0), "p y {}", p.rect.y);
    }
}
