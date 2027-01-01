//! KIMIA layout engine (subset): resolves styles for the document
//! tree, lays out block and inline content into a box tree with
//! absolute border-box rectangles, and emits a simple paint list.
//!
//! Text is measured with a fixed metric (0.6em advance per
//! character, greedy word wrapping, whitespace collapsing outside
//! `pre`). Vertical margins collapse between siblings and through
//! parent/child boundaries (CSS 2.1 §8.3.1, including negative
//! margins; the root element's margins never collapse outward).
//! Left/right floats are placed at the containing block's edge,
//! later floats stack beside or drop below earlier ones, and
//! overlapping line boxes are shortened; `clear` pushes a box
//! below earlier floats, and BFC-establishing boxes (floats,
//! out-of-flow boxes) grow to contain their floats. Relative
//! boxes are offset visually after layout; absolutely-positioned
//! and fixed boxes are placed against the nearest positioned
//! ancestor's padding box (or the initial containing block).
//! Tables lay out a simple grid: columns take their preferred
//! widths (proportionally distributed to a definite table width,
//! or shrink-to-fit), rows take the tallest cell's height with
//! cells stretched to match, `colspan` is honored (`rowspan` is
//! treated as 1), and a caption sits above the grid. Border
//! spacing/collapsing models are not simulated (spacing 0).
//! Percentage heights resolve against definite containing-block
//! heights (an explicit height chain); against an auto height
//! they compute to auto, per CSS. Flex containers (row/column,
//! wrap on the row axis, justify/align distribution, gap,
//! grow/shrink/basis) and min/max width/height clamping are
//! supported as a subset (auto margins on items compute to 0,
//! column wrap behaves as nowrap, anonymous items do not flex).
//! Grid containers support length/fr/auto track templates,
//! definite and auto placement with spans, gap, and
//! justify/align distribution (subset: no repeat()/minmax(),
//! negative lines are auto, row spans in auto-row sizing are
//! approximated by deficit distribution). Tables honor
//! `rowspan` (cells stretch over their spanned rows) and
//! `border-spacing` under the default separate-borders model.
//! Replaced elements (`img`, `input`, `button`, `select`,
//! `textarea`, `iframe`, `canvas`, `video`, `embed`, `object`) are
//! sized from CSS, then HTML attributes, then UA defaults.

pub mod style;

pub use style::{
    AlignItems, ClearSide, Color, ComputedStyle, Display, FlexDirection, FlexWrap,
    FloatSide, JustifyContent, Length, ListStyleType, OverflowWrap, Position, PseudoElt,
    TextAlign,
    BoxShadow, Gradient, TextOverflow, TextShadow, TextTransform, TrackSize, VerticalAlign, WhiteSpace, WordBreak,
};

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
#[derive(Debug, Clone)]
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
    /// Border-strip suppression for collapsed tables:
    /// bit 0 = suppress right edge, bit 1 = suppress bottom
    /// edge, bit 2 = suppress left edge, bit 3 = suppress top
    /// edge (a neighbor draws the shared line instead).
    pub suppress_edges: u8,
    /// `visibility: hidden` — takes layout space but paints
    /// nothing; children may override back to visible.
    pub hidden: bool,
    /// Baseline offset from the border-box top (baseline of
    /// the last in-flow line box), for aligning inline-blocks
    /// by their content baseline. None = no line boxes.
    pub baseline: Option<f64>,
    /// `overflow: hidden` — paint clips descendants to the
    /// padding box. Never set on generated boxes.
    pub clip: bool,
    /// Opacity of this box's group; paint multiplies it down
    /// the tree (approximation of spec group opacity).
    pub opacity: f64,
    /// Link target when this fragment is (part of) an
    /// `<a href>` (inline content only); paint emits a
    /// clickable-area op for it.
    pub link: Option<String>,
    /// `text-decoration` bits (1/2/4) for Text fragments.
    pub text_decoration: u8,
    /// Decoration thickness in px (0 = auto).
    pub deco_thickness: f64,
    /// Underline offset in px (0 = auto position).
    pub deco_offset: f64,
    /// Decoration style: 0 solid, 1 double, 2 dotted,
    /// 3 dashed, 4 wavy.
    pub deco_style: u8,
    /// `text-shadow` copies painted under Text fragments.
    pub text_shadow: std::rc::Rc<[TextShadow]>,
    /// `font-weight`/`font-style` for Text fragments and
    /// atomic placeholder text.
    pub font_weight: u16,
    pub font_italic: bool,
    /// `object-fit` code for `image` paint.
    pub image_fit: u8,
    /// `background-size` code for `background_image` paint.
    pub background_fit: u8,
    /// `background-position` (x, y) for `background_image`.
    pub background_pos: (Length, Length),
    /// Resolved `column-rule` width in px (0 = none).
    pub column_rule_width: f64,
    pub column_rule_color: Color,
    /// Engaged multicol geometry: (columns, column width,
    /// gap); count 0 when not a multicol container.
    pub multi_geometry: (u16, f64, f64),
    /// `transform: scale()` factors (paint only).
    pub transform_scale: (f64, f64),
    /// `transform: rotate()` degrees (paint only).
    pub transform_rotate: f64,
    /// `linear-gradient` background, if any.
    pub background_gradient: Option<Gradient>,
    /// `background-image` URL as written (host resolves
    /// and decodes; stretched to the border box).
    pub background_image: Option<String>,
    /// `<img src>` value as written (host resolves and
    /// decodes; alt text remains the fallback paint).
    pub image: Option<String>,
    /// Corner radius for background/shadow fills.
    pub border_radius: Length,
    /// `box-shadow` copies painted under the border box.
    pub box_shadow: std::rc::Rc<[BoxShadow]>,
    /// Outline ring (outside the border box; paint only).
    pub outline_width: f64,
    pub outline_offset: f64,
    pub outline_color: Option<Color>,
    /// Visual offset from `transform: translate(...)`:
    /// layout is unaffected; paint shifts this box's whole
    /// subtree by it (accumulated down the tree).
    pub visual_offset: (f64, f64),
    pub background: Option<Color>,
    pub color: Color,
    pub font_size: f64,
    /// Text content for `BoxKind::Text` fragments.
    pub text: Option<String>,
    pub children: Vec<LayoutBox>,
}

/// Margin-edge rectangle of a placed float, used to shorten
/// line boxes that overlap it.
#[derive(Debug, Clone, Copy)]
struct FloatRect {
    left: bool,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

/// One cell of a table grid (margins already zeroed, as CSS
/// computes cell margins to 0).
#[derive(Debug, Clone)]
struct TableCellInfo {
    node: NodeId,
    style: ComputedStyle,
    span: usize,
    rowspan: usize,
    col: usize,
}

/// Collected table structure: optional caption, rows of cells,
/// and per-column preferred widths (before distribution to a
/// definite table width).
#[derive(Debug, Clone)]
struct TableGrid {
    caption: Option<(NodeId, ComputedStyle)>,
    rows: Vec<Vec<TableCellInfo>>,
    cols: Vec<f64>,
    /// [horizontal, vertical] border-spacing, resolved.
    spacing: [f64; 2],
    collapse: bool,
}

/// A single paint operation, in painter's order.
#[derive(Debug, Clone, PartialEq)]
pub enum PaintOp {
    Save,
    Clip(Rect),
    Restore,
    Fill(Rect, Color),
    /// Rounded-rect fill (border radius; rx == ry).
    RoundFill(Rect, f64, Color),
    /// Linear gradient fill: rect, CSS angle degrees,
    /// stops (position 0..1, color).
    LinearGradient(Rect, f64, Vec<(f64, Color)>),
    /// Rounded-rect border stroke (border box, radius,
    /// stroke width). Emitted instead of the four strips
    /// when radius > 0 and no edges are suppressed.
    RoundStroke(Rect, f64, f64, Color),
    /// Scale/rotate about a point (CSS px, in the
    /// already-offset paint space), wrapped in
    /// Save/Restore by the emitter.
    Transform { cx: f64, cy: f64, sx: f64, sy: f64, deg: f64 },
    /// Decoded-image slot (`<img src>` or a
    /// `background-image`); the URL is as written in the
    /// page (the host resolves it). Fit: 0 fill, 1
    /// contain, 2 cover, 3 none, 4 scale-down.
    Image(Rect, String, u8, (i32, i32)),
    Text {
        rect: Rect,
        text: String,
        color: Color,
        font_size: f64,
        weight: u16,
        italic: bool,
    },
    /// Clickable area of a link (metadata for the host view;
    /// not itself painted).
    Link(Rect, String),
}

/// Lays out a document at the given viewport width and returns the
/// root (`<html>`) box.
pub fn layout_document(doc: &Document, viewport_width: f64) -> LayoutBox {
    layout_document_fragment(doc, viewport_width, None)
}

/// Like `layout_document`, with the URL fragment used for
/// `:target` matching (a leading `#` is tolerated; an empty
/// fragment means no target).
pub fn layout_document_fragment(
    doc: &Document,
    viewport_width: f64,
    fragment: Option<&str>,
) -> LayoutBox {
    let mut rules: Vec<Rule> = Vec::new();
    for id in 0..doc.nodes().len() {
        if doc.element_name(id) == Some("style") {
            rules.extend(parse_stylesheet(&doc.text_content(id), viewport_width));
        }
    }
    let ctx = Ctx {
        doc,
        rules,
        viewport_width,
        fragment: fragment
            .map(|f| f.trim_start_matches('#').to_string())
            .filter(|f| !f.is_empty()),
        counters: std::cell::RefCell::new(std::collections::HashMap::new()),
        abs_stack: std::cell::RefCell::new(Vec::new()),
        abs_base: std::cell::RefCell::new(Vec::new()),
    };
    let initial = ComputedStyle::initial();
    let root = doc.document_element().unwrap_or(doc.root);
    let root_style = ctx.style_of(root, &initial);
    let mut root_box = ctx.layout_block(root, &root_style, 0.0, viewport_width, 0.0, true, &[], None);
    // Out-of-flow boxes that never found a positioned ancestor
    // (and all `fixed` boxes) are placed against the initial
    // containing block: the viewport-width rectangle whose height
    // is the root box's height.
    let base = std::mem::take(&mut *ctx.abs_base.borrow_mut());
    if !base.is_empty() {
        let icb = Rect {
            x: 0.0,
            y: 0.0,
            width: viewport_width,
            height: root_box.rect.height,
        };
        let mut extra = Vec::new();
        for (node, style) in base {
            ctx.layout_absolute(node, &style, icb, &mut extra);
        }
        root_box.children.extend(extra);
    }
    root_box
}

/// Flattens a box tree into paint operations (backgrounds, borders,
/// then text, depth-first in document order).
pub fn paint(root: &LayoutBox) -> Vec<PaintOp> {
    let mut ops = Vec::new();
    paint_into(root, &mut ops, 1.0, 0.0, 0.0);
    ops
}

fn shifted(r: Rect, dx: f64, dy: f64) -> Rect {
    Rect {
        x: r.x + dx,
        y: r.y + dy,
        ..r
    }
}

/// Stamps [url] onto every box in the subtree that does not
/// already carry a (closer) link. Used for block-level anchors,
/// whose inline runs are flattened without a link context.
/// Vertical extent (top, bottom) of the text/atomic leaf
/// boxes in the subtree; None when there are none. Wrapper
/// boxes are ignored (their heights can differ from the
/// fragments they contain).
fn leaf_extent(b: &LayoutBox) -> Option<(f64, f64)> {
    if matches!(b.kind, BoxKind::Text | BoxKind::Atomic) {
        return Some((b.rect.y, b.rect.y + b.rect.height));
    }
    let mut acc: Option<(f64, f64)> = None;
    for c in &b.children {
        if let Some((t, bt)) = leaf_extent(c) {
            acc = Some(match acc {
                None => (t, bt),
                Some((at, ab)) => (at.min(t), ab.max(bt)),
            });
        }
    }
    acc
}

/// Moves the box and its whole subtree down by [dy].
fn shift_subtree_y(b: &mut LayoutBox, dy: f64) {
    b.rect.y += dy;
    for c in &mut b.children {
        shift_subtree_y(c, dy);
    }
}

fn stamp_link(bx: &mut LayoutBox, url: &str) {
    if bx.link.is_none() {
        bx.link = Some(url.to_string());
    }
    for c in &mut bx.children {
        stamp_link(c, url);
    }
}

/// Emits one decoration line rect in the requested style:
/// solid is a single strip; double repeats it below with a
/// thickness-sized gap; dotted/dashed tile segments along
/// the text; wavy zigzags short segments around the line.
fn push_deco(
    ops: &mut Vec<PaintOp>,
    r: Rect,
    kind: u8,
    color: Color,
    dx: f64,
    dy: f64,
) {
    let t = r.height.max(0.5);
    let push = |ops: &mut Vec<PaintOp>, rr: Rect| {
        ops.push(PaintOp::Fill(shifted(rr, dx, dy), color));
    };
    match kind {
        1 => {
            push(ops, r);
            push(
                ops,
                Rect {
                    y: r.y + t * 2.0,
                    ..r
                },
            );
        }
        2 | 3 | 4 => {
            let (seg, step) = if kind == 2 {
                (t, t * 2.0)
            } else if kind == 3 {
                (t * 3.0, t * 5.0)
            } else {
                (t, t)
            };
            let mut x = r.x;
            let mut up = false;
            while x < r.x + r.width {
                let w = seg.min(r.x + r.width - x);
                let y = if kind == 4 && up { r.y - t * 0.6 } else { r.y };
                push(
                    ops,
                    Rect {
                        x,
                        y,
                        width: w,
                        ..r
                    },
                );
                up = !up;
                x += step;
            }
        }
        _ => push(ops, r),
    }
}

fn paint_into(b: &LayoutBox, ops: &mut Vec<PaintOp>, alpha: f64, dx: f64, dy: f64) {
    // opacity acts on the whole group: accumulate down the
    // tree and stamp the resulting alpha on every primitive.
    let alpha = alpha * b.opacity.clamp(0.0, 1.0);
    let a8 = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
    let tint = |c: Color| Color { a: a8, ..c };
    let (dx, dy) = (dx + b.visual_offset.0, dy + b.visual_offset.1);
    let transformed =
        b.transform_scale != (1.0, 1.0) || b.transform_rotate != 0.0;
    if transformed {
        ops.push(PaintOp::Save);
        ops.push(PaintOp::Transform {
            cx: b.rect.x + dx + b.rect.width / 2.0,
            cy: b.rect.y + dy + b.rect.height / 2.0,
            sx: b.transform_scale.0,
            sy: b.transform_scale.1,
            deg: b.transform_rotate,
        });
    }
    if b.hidden {
        // visibility:hidden — no background/border/text of its
        // own, but children may be visible again.
        for child in &b.children {
            paint_into(child, ops, alpha, dx, dy);
        }
        if transformed {
            ops.push(PaintOp::Restore);
        }
        return;
    }
    // box-shadow (outset) paints under everything; inset
    // would clip inside the border box — approximated here
    // by the same offset rect, painted over the background
    // but under the border (later in this function).
    let radius = b
        .border_radius
        .resolve(b.font_size, Some(b.rect.width))
        .unwrap_or(0.0)
        .max(0.0)
        .min(b.rect.width.min(b.rect.height) / 2.0);
    let fill_rect = |ops: &mut Vec<PaintOp>, r: Rect, c: Color| {
        if radius > 0.0 {
            ops.push(PaintOp::RoundFill(shifted(r, dx, dy), radius, c));
        } else {
            ops.push(PaintOp::Fill(shifted(r, dx, dy), c));
        }
    };
    for sh in b.box_shadow.iter().filter(|sh| !sh.inset) {
        let r = Rect {
            x: b.rect.x + dx + sh.dx - sh.spread,
            y: b.rect.y + dy + sh.dy - sh.spread,
            width: (b.rect.width + 2.0 * sh.spread).max(0.0),
            height: (b.rect.height + 2.0 * sh.spread).max(0.0),
        };
        if radius > 0.0 {
            ops.push(PaintOp::RoundFill(shifted(r, dx, dy), radius + sh.spread.max(0.0), tint(sh.color)));
        } else {
            ops.push(PaintOp::Fill(shifted(r, dx, dy), tint(sh.color)));
        }
    }
    if let Some(bg) = b.background {
        fill_rect(ops, b.rect, tint(bg));
    }
    if let Some(g) = &b.background_gradient {
        let stops: Vec<(f64, Color)> =
            g.stops.iter().map(|(p, c)| (*p, tint(*c))).collect();
        ops.push(PaintOp::LinearGradient(
            shifted(b.rect, dx, dy),
            g.angle_deg,
            stops,
        ));
    }
    if b.column_rule_width > 0.0 && b.multi_geometry.0 > 1 {
        // column-rule lines centered in the gaps, over the
        // content-box height.
        let (ncols, col_w, gap) = b.multi_geometry;
        let bw0 = b.border_width;
        let cx0 = b.rect.x + dx + bw0 + b.padding[3];
        let cy0 = b.rect.y + dy + bw0 + b.padding[0];
        let ch = (b.rect.height - b.padding[0] - b.padding[2] - 2.0 * bw0).max(0.0);
        for i in 1..ncols {
            let gx = cx0 + i as f64 * (col_w + gap) - gap / 2.0;
            ops.push(PaintOp::Fill(
                Rect {
                    x: gx - b.column_rule_width / 2.0,
                    y: cy0,
                    width: b.column_rule_width,
                    height: ch,
                },
                tint(b.column_rule_color),
            ));
        }
    }
    if let Some(img_url) = &b.background_image {
        // background-image over the background color,
        // stretched to the border box (radius does not
        // clip it in this subset). Position travels as
        // percent*100 per axis (percentages directly;
        // lengths as a fraction of the area).
        let pos_of = |len: Length, area: f64| -> i32 {
            match len {
                Length::Percent(p) => (p * 100.0).round() as i32,
                other => {
                    let v = other.resolve(b.font_size, Some(area)).unwrap_or(0.0);
                    if area > 0.0 {
                        (v / area * 10000.0).round() as i32
                    } else {
                        0
                    }
                }
            }
        };
        let pos = (
            pos_of(b.background_pos.0, b.rect.width),
            pos_of(b.background_pos.1, b.rect.height),
        );
        ops.push(PaintOp::Image(
            shifted(b.rect, dx, dy),
            img_url.clone(),
            b.background_fit,
            pos,
        ));
    }
    let bw = b.border_width;
    if bw > 0.0 && radius > 0.0 && b.suppress_edges == 0 {
        ops.push(PaintOp::RoundStroke(
            shifted(b.rect, dx, dy),
            radius,
            bw,
            tint(b.border_color),
        ));
    } else if bw > 0.0 {
        let (x, y, w, h) = (b.rect.x + dx, b.rect.y + dy, b.rect.width, b.rect.height);
        let inner_h = (h - 2.0 * bw).max(0.0);
        if b.suppress_edges & 8 == 0 {
            ops.push(PaintOp::Fill(Rect { x, y, width: w, height: bw }, tint(b.border_color)));
        }
        if b.suppress_edges & 2 == 0 {
            ops.push(PaintOp::Fill(
                Rect { x, y: y + h - bw, width: w, height: bw },
                tint(b.border_color),
            ));
        }
        if b.suppress_edges & 4 == 0 {
            ops.push(PaintOp::Fill(
                Rect { x, y: y + bw, width: bw, height: inner_h },
                tint(b.border_color),
            ));
        }
        if b.suppress_edges & 1 == 0 {
            ops.push(PaintOp::Fill(
                Rect { x: x + w - bw, y: y + bw, width: bw, height: inner_h },
                tint(b.border_color),
            ));
        }
    }
    for sh in b.box_shadow.iter().filter(|sh| sh.inset) {
        let r = Rect {
            x: b.rect.x + dx + sh.dx,
            y: b.rect.y + dy + sh.dy,
            width: b.rect.width,
            height: b.rect.height,
        };
        ops.push(PaintOp::Fill(r, tint(sh.color)));
    }
    if b.outline_width > 0.0 {
        // Outline ring outside the border box (styles other
        // than none paint as solid in this subset).
        let ow = b.outline_width;
        let (x, y, w, h) = (
            b.rect.x + dx - b.outline_offset - ow,
            b.rect.y + dy - b.outline_offset - ow,
            b.rect.width + 2.0 * (b.outline_offset + ow),
            b.rect.height + 2.0 * (b.outline_offset + ow),
        );
        let col = tint(b.outline_color.unwrap_or(b.color));
        ops.push(PaintOp::Fill(Rect { x, y, width: w, height: ow }, col));
        ops.push(PaintOp::Fill(Rect { x, y: y + h - ow, width: w, height: ow }, col));
        let mid_h = (h - 2.0 * ow).max(0.0);
        ops.push(PaintOp::Fill(Rect { x, y: y + ow, width: ow, height: mid_h }, col));
        ops.push(PaintOp::Fill(Rect { x: x + w - ow, y: y + ow, width: ow, height: mid_h }, col));
    }
    if b.kind == BoxKind::Text || b.kind == BoxKind::Atomic {
        // Atomic placeholder text (img alt) sits inside the
        // border box.
        let trect = if b.kind == BoxKind::Atomic {
            Rect {
                x: b.rect.x + bw,
                y: b.rect.y + bw,
                width: (b.rect.width - 2.0 * bw).max(0.0),
                height: (b.rect.height - 2.0 * bw).max(0.0),
            }
        } else {
            b.rect
        };
        if let Some(text) = &b.text {
            if b.kind == BoxKind::Text {
                for sh in b.text_shadow.iter() {
                    let srect = Rect {
                        x: trect.x + sh.dx,
                        y: trect.y + sh.dy,
                        ..trect
                    };
                    ops.push(PaintOp::Text {
                        rect: shifted(srect, dx, dy),
                        text: text.clone(),
                        color: tint(sh.color),
                        font_size: b.font_size,
                        weight: b.font_weight,
                        italic: b.font_italic,
                    });
                }
            }
            ops.push(PaintOp::Text {
                rect: shifted(trect, dx, dy),
                text: text.clone(),
                color: tint(b.color),
                font_size: b.font_size,
                weight: b.font_weight,
                italic: b.font_italic,
            });
        }
        if b.kind == BoxKind::Atomic {
            if let Some(src) = &b.image {
                // After the gray fill and alt text above, so
                // a decoded bitmap covers the placeholder.
                ops.push(PaintOp::Image(
                    shifted(trect, dx, dy),
                    src.clone(),
                    b.image_fit,
                    (5000, 5000),
                ));
            }
        }
        if b.kind == BoxKind::Text && b.text_decoration != 0 {
            let t = if b.deco_thickness > 0.0 {
                b.deco_thickness
            } else {
                (b.font_size * 0.06).max(1.0)
            };
            let deco = |yoff: f64| Rect {
                x: trect.x,
                y: trect.y + yoff,
                width: trect.width,
                height: t,
            };
            let tinted = tint(b.color);
            if b.text_decoration & 1 != 0 {
                push_deco(
                    ops,
                    deco(b.font_size * 1.2 + b.font_size * 0.08 + b.deco_offset),
                    b.deco_style,
                    tinted,
                    dx,
                    dy,
                );
            }
            if b.text_decoration & 2 != 0 {
                push_deco(ops, deco(1.0), b.deco_style, tinted, dx, dy);
            }
            if b.text_decoration & 4 != 0 {
                push_deco(ops, deco(b.font_size * 0.9), b.deco_style, tinted, dx, dy);
            }
        }
        if let Some(url) = &b.link {
            ops.push(PaintOp::Link(shifted(trect, dx, dy), url.clone()));
        }
    }
    if b.clip {
        // Clip descendants to the padding box (spec:
        // overflow clips at the padding edge).
        ops.push(PaintOp::Save);
        let bw = b.border_width;
        ops.push(PaintOp::Clip(Rect {
            x: b.rect.x + dx + bw,
            y: b.rect.y + dy + bw,
            width: (b.rect.width - 2.0 * bw).max(0.0),
            height: (b.rect.height - 2.0 * bw).max(0.0),
        }));
        for child in &b.children {
            paint_into(child, ops, alpha, dx, dy);
        }
        ops.push(PaintOp::Restore);
    } else {
        for child in &b.children {
            paint_into(child, ops, alpha, dx, dy);
        }
    }
    if transformed {
        ops.push(PaintOp::Restore);
    }
}

struct Ctx<'a> {
    doc: &'a Document,
    rules: Vec<Rule>,
    viewport_width: f64,
    /// URL fragment for `:target` matching (None = no target).
    fragment: Option<String>,
    /// Live CSS counters (flat scoping subset: reset and
    /// increments apply in layout order; the map is restored
    /// when a parent's child layout finishes).
    counters: std::cell::RefCell<std::collections::HashMap<String, i64>>,
    /// Stack of pending out-of-flow boxes per positioned ancestor
    /// (innermost last); `abs_base` collects boxes with no
    /// positioned ancestor (placed against the initial containing
    /// block) and all `fixed` boxes.
    abs_stack: std::cell::RefCell<Vec<Vec<(NodeId, ComputedStyle)>>>,
    abs_base: std::cell::RefCell<Vec<(NodeId, ComputedStyle)>>,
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

/// CSS adjoining-margin collapse: both non-negative takes the
/// larger, both negative the smaller (more negative), mixed signs
/// sum.
fn collapse_margins(a: f64, b: f64) -> f64 {
    if a >= 0.0 && b >= 0.0 {
        a.max(b)
    } else if a < 0.0 && b < 0.0 {
        a.min(b)
    } else {
        a + b
    }
}

/// Whether the box establishes a block formatting context in our
/// subset (floats and out-of-flow positioned boxes); such boxes'
/// margins do not collapse with their children's, nor do floated
/// or absolutely-positioned boxes' margins collapse at all.
fn establishes_bfc(style: &ComputedStyle) -> bool {
    style.float != style::FloatSide::None
        || matches!(
            style.position,
            style::Position::Absolute | style::Position::Fixed
        )
}

/// Translates a box subtree (used for `position: relative`).
/// Converts a `width`/`height` (or min/max) value from the
/// box named by `box-sizing` to a content-box size: identity
/// for content-box, subtract padding+border for border-box.
fn bb_content(v: f64, extras: f64, border_box: bool) -> f64 {
    if border_box {
        (v - extras).max(0.0)
    } else {
        v
    }
}

/// Inverse of [bb_content]: hands a content size back to
/// `layout_block` as a Px width/height on a cloned style
/// (flex/grid/float/abs sizing passes already computed the
/// content size, so layout_block must convert exactly once).
fn bb_value(content: f64, extras: f64, border_box: bool) -> f64 {
    if border_box {
        content + extras
    } else {
        content
    }
}

/// Bijective base-26 label (1->a, 26->z, 27->aa).
fn alpha_label(mut n: usize) -> String {
    let mut s = Vec::new();
    while n > 0 {
        n -= 1;
        s.push((b'a' + (n % 26) as u8) as char);
        n /= 26;
    }
    s.iter().rev().collect()
}

fn roman_label(mut n: usize) -> String {
    if n == 0 || n > 3999 {
        return n.to_string();
    }
    const TABLE: [(usize, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut out = String::new();
    for (v, sym) in TABLE {
        while n >= v {
            out.push_str(sym);
            n -= v;
        }
    }
    out
}

/// Marker label for a list item; `index` is 1-based among
/// list-item siblings (only ordered styles use it).
fn list_marker_label(style_type: ListStyleType, index: usize) -> Option<String> {
    Some(match style_type {
        ListStyleType::None => return None,
        ListStyleType::Disc => "\u{2022}".to_string(),
        ListStyleType::Circle => "\u{25E6}".to_string(),
        ListStyleType::Square => "\u{25AA}".to_string(),
        ListStyleType::Decimal => format!("{index}."),
        ListStyleType::LowerAlpha => format!("{}.", alpha_label(index)),
        ListStyleType::UpperAlpha => format!("{}.", alpha_label(index).to_uppercase()),
        ListStyleType::LowerRoman => format!("{}.", roman_label(index)),
        ListStyleType::UpperRoman => format!("{}.", roman_label(index).to_uppercase()),
    })
}

fn shift_subtree(b: &mut LayoutBox, dx: f64, dy: f64) {
    b.rect.x += dx;
    b.rect.y += dy;
    for c in &mut b.children {
        shift_subtree(c, dx, dy);
    }
}

/// Scales column widths proportionally to sum to `target`
/// (equal split when all preferred widths are zero).
fn distribute_cols(cols: &mut [f64], target: f64) {
    if cols.is_empty() {
        return;
    }
    if target <= 0.0 {
        for c in cols.iter_mut() {
            *c = 0.0;
        }
        return;
    }
    let sum: f64 = cols.iter().sum();
    if sum <= 0.0 {
        let each = target / cols.len() as f64;
        for c in cols.iter_mut() {
            *c = each;
        }
    } else {
        let scale = target / sum;
        for c in cols.iter_mut() {
            *c *= scale;
        }
    }
}

/// Distributes free space along a flex line (grow/shrink
/// resolution on content main sizes, `extras` being each item's
/// padding+border+margins). Returns the leftover free space
/// after flexing (negative when items overflow).
fn resolve_flex_main(
    bases: &mut [f64],
    extras: &[f64],
    grows: &[f64],
    shrinks: &[f64],
    container_main: f64,
    gap: f64,
) -> f64 {
    let n = bases.len();
    if n == 0 {
        return container_main;
    }
    let total: f64 = bases.iter().zip(extras).map(|(b, e)| b + e).sum::<f64>()
        + gap * (n - 1) as f64;
    let free = container_main - total;
    if free > 0.0 {
        let sg: f64 = grows.iter().sum();
        if sg > 0.0 {
            // A grow sum below 1 distributes only that fraction.
            let distributable = if sg < 1.0 { free * sg } else { free };
            for i in 0..n {
                bases[i] += distributable * grows[i] / sg;
            }
        }
    } else if free < 0.0 {
        let mut deficit = -free;
        for _ in 0..=n {
            if deficit <= 1e-12 {
                break;
            }
            let weights: Vec<f64> = (0..n)
                .map(|i| if bases[i] > 0.0 { shrinks[i] * bases[i] } else { 0.0 })
                .collect();
            let sw: f64 = weights.iter().sum();
            if sw <= 0.0 {
                break;
            }
            let mut reduced = 0.0f64;
            let mut clamped = false;
            for i in 0..n {
                if weights[i] <= 0.0 {
                    continue;
                }
                let red = deficit * weights[i] / sw;
                let before = bases[i];
                bases[i] = (before - red).max(0.0);
                reduced += before - bases[i];
                if bases[i] == 0.0 && red > before {
                    clamped = true;
                }
            }
            deficit -= reduced;
            if !clamped || reduced <= 1e-12 {
                break;
            }
        }
    }
    let total: f64 = bases.iter().zip(extras).map(|(b, e)| b + e).sum::<f64>()
        + gap * (n - 1) as f64;
    container_main - total
}

/// (leading offset, extra space between items) for
/// `justify-content` given leftover free space. Negative
/// leftover with space-* distribution falls back to flex-start.
fn justify_offsets(j: JustifyContent, leftover: f64, n: usize) -> (f64, f64) {
    match j {
        JustifyContent::FlexStart => (0.0, 0.0),
        JustifyContent::FlexEnd => (leftover, 0.0),
        JustifyContent::Center => (leftover / 2.0, 0.0),
        JustifyContent::SpaceBetween => {
            if n > 1 && leftover > 0.0 {
                (0.0, leftover / (n - 1) as f64)
            } else {
                (0.0, 0.0)
            }
        }
        JustifyContent::SpaceAround => {
            if leftover > 0.0 && n > 0 {
                let u = leftover / n as f64;
                (u / 2.0, u)
            } else {
                (0.0, 0.0)
            }
        }
        JustifyContent::SpaceEvenly => {
            if leftover > 0.0 {
                let u = leftover / (n + 1) as f64;
                (u, u)
            } else {
                (0.0, 0.0)
            }
        }
        // Only produced by align-content parsing; distribution
        // modes that grow tracks/lines handle it before calling.
        JustifyContent::Stretch => (0.0, 0.0),
    }
}

/// Applies min/max clamps (max first, then min wins, per CSS).
fn clamp_len(v: f64, min: Option<f64>, max: Option<f64>) -> f64 {
    let mut v = v;
    if let Some(mx) = max {
        v = v.min(mx);
    }
    if let Some(mn) = min {
        v = v.max(mn);
    }
    v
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
    fn abs_push(&self) {
        self.abs_stack.borrow_mut().push(Vec::new());
    }

    fn abs_pop(&self) -> Vec<(NodeId, ComputedStyle)> {
        self.abs_stack.borrow_mut().pop().unwrap_or_default()
    }

    fn abs_register(&self, node: NodeId, style: &ComputedStyle) {
        if style.position == Position::Fixed {
            self.abs_base.borrow_mut().push((node, style.clone()));
            return;
        }
        let mut stack = self.abs_stack.borrow_mut();
        match stack.last_mut() {
            Some(top) => top.push((node, style.clone())),
            None => {
                drop(stack);
                self.abs_base.borrow_mut().push((node, style.clone()));
            }
        }
    }

    /// Snapshot of pending-abs list lengths, for rolling back a
    /// discarded probe layout (see `layout_float`).
    fn abs_snapshot(&self) -> (Vec<usize>, usize) {
        let stack = self.abs_stack.borrow();
        let base_len = self.abs_base.borrow().len();
        (stack.iter().map(Vec::len).collect(), base_len)
    }

    fn abs_rollback(&self, snap: &(Vec<usize>, usize)) {
        let mut stack = self.abs_stack.borrow_mut();
        for (list, &len) in stack.iter_mut().zip(snap.0.iter()) {
            list.truncate(len);
        }
        self.abs_base.borrow_mut().truncate(snap.1);
    }

    fn style_of(&self, node: NodeId, parent: &ComputedStyle) -> ComputedStyle {
        computed_style(self.doc, node, parent, &self.rules, 0, self.fragment.as_deref())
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

    /// `<picture>` source selection: the first `<source>`
    /// child of a wrapping `<picture>` whose media query
    /// matches the viewport (SVG-typed sources skipped —
    /// the host cannot decode them). Its srcset is picked
    /// like an img srcset.
    fn pick_picture_src(&self, node: NodeId, slot_w: f64) -> Option<String> {
        let parent = self.doc.node(node).parent?;
        if self.doc.element_name(parent) != Some("picture") {
            return None;
        }
        for child in self.doc.node(parent).children.clone() {
            if self.doc.element_name(child) != Some("source") {
                continue;
            }
            if let Some(media) = self.doc.get_attribute(child, "media") {
                if !style::media_matches(media, self.viewport_width) {
                    continue;
                }
            }
            if let Some(t) = self.doc.get_attribute(child, "type") {
                if t.to_ascii_lowercase().contains("svg") {
                    continue;
                }
            }
            if let Some(u) = self.pick_src(child, slot_w) {
                return Some(u);
            }
        }
        None
    }

    /// Picks an `<img>` candidate from `srcset` for a slot
    /// [slot_w] CSS px wide: smallest `Nw` candidate that
    /// covers the slot (else the largest); density-only
    /// lists pick the highest `Nx` up to 2 (else the
    /// smallest). None when no usable candidate exists.
    fn pick_src(&self, node: NodeId, slot_w: f64) -> Option<String> {
        let srcset = self.doc.get_attribute(node, "srcset")?;
        let mut by_width: Vec<(f64, &str)> = Vec::new();
        let mut by_density: Vec<(f64, &str)> = Vec::new();
        let mut first_url: Option<&str> = None;
        for cand in srcset.split(',') {
            let mut toks = cand.split_whitespace();
            let Some(url) = toks.next() else { continue };
            if first_url.is_none() {
                first_url = Some(url);
            }
            match toks.next() {
                Some(d) if d.ends_with('w') => {
                    if let Ok(w) = d[..d.len() - 1].parse::<f64>() {
                        by_width.push((w, url));
                    }
                }
                Some(d) if d.ends_with('x') => {
                    if let Ok(x) = d[..d.len() - 1].parse::<f64>() {
                        by_density.push((x, url));
                    }
                }
                _ => {}
            }
        }
        if !by_width.is_empty() {
            by_width.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            let pick = by_width
                .iter()
                .find(|(w, _)| *w >= slot_w.max(1.0))
                .or_else(|| by_width.last())
                .unwrap();
            return Some(pick.1.to_string());
        }
        if !by_density.is_empty() {
            by_density.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            let pick = by_density
                .iter()
                .filter(|(x, _)| *x <= 2.0)
                .last()
                .or_else(|| by_density.first())
                .unwrap();
            return Some(pick.1.to_string());
        }
        first_url.map(|u| u.to_string())
    }

    /// Display text for replaced elements: img alt, input
    /// value/placeholder, button/textarea text, first
    /// option of a select (whitespace collapsed).
    fn atomic_label(&self, node: NodeId, tag: &str) -> Option<String> {
        let cleaned = |s: &str| -> Option<String> {
            let t: Vec<&str> = s.split_whitespace().collect();
            if t.is_empty() {
                None
            } else {
                Some(t.join(" "))
            }
        };
        match tag {
            "img" => self
                .doc
                .get_attribute(node, "alt")
                .filter(|a| !a.is_empty())
                .map(|a| a.to_string()),
            "input" => {
                let ty = self.doc.get_attribute(node, "type").unwrap_or("");
                if ty.eq_ignore_ascii_case("checkbox") {
                    return Some(
                        if self.doc.get_attribute(node, "checked").is_some() {
                            "\u{2611}"
                        } else {
                            "\u{2610}"
                        }
                        .to_string(),
                    );
                }
                if ty.eq_ignore_ascii_case("radio") {
                    return Some(
                        if self.doc.get_attribute(node, "checked").is_some() {
                            "\u{25cf}"
                        } else {
                            "\u{25cb}"
                        }
                        .to_string(),
                    );
                }
                self.doc
                .get_attribute(node, "value")
                .filter(|a| !a.is_empty())
                .map(|a| a.to_string())
                .or_else(|| {
                    self.doc
                        .get_attribute(node, "placeholder")
                        .filter(|a| !a.is_empty())
                        .map(|a| a.to_string())
                })
            }
            "button" | "textarea" => cleaned(&self.doc.text_content(node)),
            "select" => {
                let mut found = None;
                for child in self.doc.node(node).children.iter() {
                    if self.doc.element_name(*child) == Some("option") {
                        found = cleaned(&self.doc.text_content(*child));
                        break;
                    }
                }
                found
            }
            _ => None,
        }
    }

    fn atomic_size(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        cb_width: f64,
        cb_height: Option<f64>,
    ) -> (f64, f64) {
        let tag = self.tag_of(node).to_string();
        let apad = resolve_edges(style.padding, style.font_size, Some(cb_width));
        let aex = apad[1] + apad[3] + 2.0 * style.border_width;
        let aey = apad[0] + apad[2] + 2.0 * style.border_width;
        let css_w = style
            .width
            .resolve(style.font_size, Some(cb_width))
            .map(|w| bb_content(w, aex, style.box_sizing_border));
        let css_h = style
            .height
            .resolve(style.font_size, cb_height)
            .map(|h| bb_content(h, aey, style.box_sizing_border));
        let (w, h) = match tag.as_str() {
            "img" | "iframe" | "canvas" | "video" | "embed" | "object" => {
                let aw = self.attr_dimension(node, "width");
                let ah = self.attr_dimension(node, "height");
                // Paired width/height attributes establish an
                // intrinsic aspect ratio: a lone CSS size on one
                // axis scales the other (responsive images).
                let ratio = match (aw, ah) {
                    (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Some(h / w),
                    _ => None,
                };
                let w = css_w
                    .or_else(|| css_h.and_then(|h| ratio.map(|r| h / r)))
                    .or(aw)
                    .unwrap_or(300.0);
                let h = css_h
                    .or_else(|| ratio.map(|r| w * r))
                    .or(ah)
                    .unwrap_or(150.0);
                (w, h)
            }
            "input" => {
                let ty = self.doc.get_attribute(node, "type").unwrap_or("");
                if ty.eq_ignore_ascii_case("checkbox")
                    || ty.eq_ignore_ascii_case("radio")
                {
                    (
                        css_w.unwrap_or(13.0),
                        css_h.unwrap_or(13.0),
                    )
                } else {
                    (
                        css_w
                            .or_else(|| self.attr_dimension(node, "width"))
                            .unwrap_or(170.0),
                        css_h
                            .or_else(|| self.attr_dimension(node, "height"))
                            .unwrap_or(22.0),
                    )
                }
            }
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
        let font = style.font_size;
        // min/max are in box-sizing space; sizes here are
        // content-box, so convert the limits too.
        let min_w = style
            .min_width
            .resolve(font, Some(cb_width))
            .map(|v| bb_content(v, aex, style.box_sizing_border));
        let max_w = style
            .max_width
            .resolve(font, Some(cb_width))
            .map(|v| bb_content(v, aex, style.box_sizing_border));
        let min_h = style
            .min_height
            .resolve(font, cb_height)
            .map(|v| bb_content(v, aey, style.box_sizing_border));
        let max_h = style
            .max_height
            .resolve(font, cb_height)
            .map(|v| bb_content(v, aey, style.box_sizing_border));
        let w = clamp_len(w.max(0.0), min_w, max_w);
        let h = clamp_len(h.max(0.0), min_h, max_h);
        (w, h)
    }

    /// Content width of a block box with the given style inside a
    /// containing block of width `cb_width` (mirrors the width
    /// resolution in `layout_block`, minus auto-margin sharing,
    /// which does not affect the content width).
    fn content_width_of(&self, node: NodeId, style: &ComputedStyle, cb_width: f64) -> f64 {
        let font = style.font_size;
        let pad = resolve_edges(style.padding, font, Some(cb_width));
        let border = style.border_width;
        let tag = self.tag_of(node).to_string();
        if is_atomic_tag(&tag) {
            return self.atomic_size(node, style, cb_width, None).0;
        }
        if let Some(w) = style.width.resolve(font, Some(cb_width)) {
            return bb_content(w, pad[1] + pad[3] + 2.0 * border, style.box_sizing_border)
                .max(0.0);
        }
        let ml = style.margin[3].resolve(font, Some(cb_width)).unwrap_or(0.0);
        let mr = style.margin[1].resolve(font, Some(cb_width)).unwrap_or(0.0);
        (cb_width - ml - mr - pad[1] - pad[3] - 2.0 * border).max(0.0)
    }

    /// First in-flow block child (skipping `display: none` elements
    /// and whitespace-only text). `None` if inline content comes
    /// first or there are no in-flow children.
    fn first_inflow_block(
        &self,
        node: NodeId,
        parent_style: &ComputedStyle,
    ) -> Option<(NodeId, ComputedStyle)> {
        for child in self.doc.node(node).children.clone() {
            match &self.doc.node(child).kind {
                NodeKind::Text(text) => {
                    if text.chars().all(is_collapsible_space) {
                        continue;
                    }
                    return None;
                }
                NodeKind::Element { .. } => {
                    let cs = self.style_of(child, parent_style);
                    if cs.float != FloatSide::None
                        || matches!(cs.position, Position::Absolute | Position::Fixed)
                    {
                        continue; // out of flow: margins never collapse
                    }
                    match cs.display {
                        Display::None => continue,
                        Display::Block
                        | Display::Flex
                        | Display::Grid
                        | Display::Table
                        | Display::TableRow
                        | Display::TableRowGroup
                        | Display::TableCell => return Some((child, cs)),
                        Display::Inline | Display::InlineBlock | Display::InlineFlex => return None,
                    }
                }
                _ => continue,
            }
        }
        None
    }

    fn last_inflow_block(
        &self,
        node: NodeId,
        parent_style: &ComputedStyle,
    ) -> Option<(NodeId, ComputedStyle)> {
        for child in self.doc.node(node).children.iter().rev().cloned() {
            match &self.doc.node(child).kind {
                NodeKind::Text(text) => {
                    if text.chars().all(is_collapsible_space) {
                        continue;
                    }
                    return None;
                }
                NodeKind::Element { .. } => {
                    let cs = self.style_of(child, parent_style);
                    if cs.float != FloatSide::None
                        || matches!(cs.position, Position::Absolute | Position::Fixed)
                    {
                        continue;
                    }
                    match cs.display {
                        Display::None => continue,
                        Display::Block
                        | Display::Flex
                        | Display::Grid
                        | Display::Table
                        | Display::TableRow
                        | Display::TableRowGroup
                        | Display::TableCell => return Some((child, cs)),
                        Display::Inline | Display::InlineBlock | Display::InlineFlex => return None,
                    }
                }
                _ => continue,
            }
        }
        None
    }

    /// The top margin that effectively faces this box's parent:
    /// its own margin collapsed with the first in-flow child's
    /// (recursively) when nothing (border/padding/BFC) separates
    /// them. Floated children are out of flow and skipped.
    fn eff_top_margin(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        cb_width: f64,
        cb_height: Option<f64>,
    ) -> f64 {
        if matches!(
            style.display,
            Display::Table | Display::Flex | Display::Grid
        ) {
            // Cell/item margins never collapse out of a table or
            // flex container.
            return style
                .margin[0]
                .resolve(style.font_size, Some(cb_width))
                .unwrap_or(0.0);
        }
        let mt = style
            .margin[0]
            .resolve(style.font_size, Some(cb_width))
            .unwrap_or(0.0);
        if establishes_bfc(style) {
            return mt;
        }
        let pad = resolve_edges(style.padding, style.font_size, Some(cb_width));
        if pad[0] > 0.0 || style.border_width > 0.0 {
            return mt;
        }
        match self.first_inflow_block(node, style) {
            Some((child, cs)) => {
                let cw = self.content_width_of(node, style, cb_width);
                let child_cb_h = style.height.resolve(style.font_size, cb_height);
                collapse_margins(mt, self.eff_top_margin(child, &cs, cw, child_cb_h))
            }
            None => mt,
        }
    }

    fn eff_bottom_margin(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        cb_width: f64,
        cb_height: Option<f64>,
    ) -> f64 {
        if matches!(
            style.display,
            Display::Table | Display::Flex | Display::Grid
        ) {
            return style
                .margin[2]
                .resolve(style.font_size, Some(cb_width))
                .unwrap_or(0.0);
        }
        let mb = style
            .margin[2]
            .resolve(style.font_size, Some(cb_width))
            .unwrap_or(0.0);
        if establishes_bfc(style) {
            return mb;
        }
        let pad = resolve_edges(style.padding, style.font_size, Some(cb_width));
        if pad[2] > 0.0 || style.border_width > 0.0 {
            return mb;
        }
        if style.height.resolve(style.font_size, cb_height).is_some() {
            return mb;
        }
        match self.last_inflow_block(node, style) {
            Some((child, cs)) => {
                let cw = self.content_width_of(node, style, cb_width);
                let child_cb_h = style.height.resolve(style.font_size, cb_height);
                collapse_margins(mb, self.eff_bottom_margin(child, &cs, cw, child_cb_h))
            }
            None => mb,
        }
    }

    /// Preferred (max-content-ish) margin-box width of a subtree,
    /// for shrink-to-fit sizing of floats. Inline content sums on
    /// one line; block content takes the widest child. Percentages
    /// are treated as auto (indefinite containing block).
    fn preferred_width(&self, node: NodeId, style: &ComputedStyle, avail: f64) -> f64 {
        let font = style.font_size;
        let pad = resolve_edges(style.padding, font, Some(avail));
        let border = style.border_width;
        let ml = style.margin[3].resolve(font, Some(avail)).unwrap_or(0.0);
        let mr = style.margin[1].resolve(font, Some(avail)).unwrap_or(0.0);
        let extras = ml + mr + pad[1] + pad[3] + 2.0 * border;
        let tag = self.tag_of(node).to_string();
        let content = if is_atomic_tag(&tag) {
            self.atomic_size(node, style, avail, None).0
        } else if let Some(w) = style.width.resolve(font, None) {
            bb_content(w, pad[1] + pad[3] + 2.0 * border, style.box_sizing_border).max(0.0)
        } else {
            let mut block_max = 0.0f64;
            let mut inline_sum = 0.0f64;
            for child in self.doc.node(node).children.clone() {
                match &self.doc.node(child).kind {
                    NodeKind::Text(text) => {
                        inline_sum += if matches!(
                            style.white_space,
                            WhiteSpace::Pre | WhiteSpace::PreWrap | WhiteSpace::PreLine
                        ) {
                            text.split('\n')
                                .map(|seg| {
                                    seg.strip_suffix('\r').unwrap_or(seg).chars().count()
                                })
                                .max()
                                .unwrap_or(0) as f64
                                * style.char_width()
                        } else {
                            text.chars().count() as f64 * style.char_width()
                        };
                    }
                    NodeKind::Element { .. } => {
                        let cs = self.style_of(child, style);
                        if cs.display == Display::None {
                            continue;
                        }
                        if matches!(
                            cs.display,
                            Display::Block | Display::Table | Display::Flex | Display::Grid
                        ) && cs.float == FloatSide::None
                        {
                            block_max =
                                block_max.max(self.preferred_width(child, &cs, avail));
                            inline_sum = 0.0;
                        } else if matches!(
                            cs.display,
                            Display::Inline | Display::InlineBlock | Display::InlineFlex
                        )
                            && cs.float == FloatSide::None
                        {
                            inline_sum += self.preferred_width(child, &cs, avail);
                        } else {
                            // Floated descendant: contributes its margin box.
                            block_max =
                                block_max.max(self.preferred_width(child, &cs, avail));
                        }
                    }
                    _ => {}
                }
            }
            block_max.max(inline_sum)
        };
        (content + extras).max(0.0)
    }

    /// Marker label for a list item at [node]: ordered styles
    /// count preceding list-item siblings (1-based). `start`
    /// attributes and reversed lists are not modeled.
    /// Emits generated-content atoms for a pseudo-element of
    /// [node]: resolves the pseudo style from the element's
    /// own style, renders `content` (string literals and
    /// attr() concatenated; other components skipped), and
    /// splits it like normal-flow text. Inline text only.
    fn pseudo_content_atoms(
        &self,
        node: NodeId,
        element_style: &ComputedStyle,
        elt: PseudoElt,
        owner: Option<NodeId>,
        out: &mut Vec<Atom>,
        space_pending: &mut bool,
        link: &Option<String>,
    ) {
        let pst = style::pseudo_style(
            self.doc,
            node,
            element_style,
            &self.rules,
            elt,
            self.fragment.as_deref(),
        );
        if pst.display == Display::None {
            return;
        }
        let Some(raw) = &pst.content else { return };
        let text = self.content_text(node, raw);
        if text.is_empty() {
            return;
        }
        let mut word = String::new();
        let mut prev_cjk = false;
        for c in text.chars() {
            if is_collapsible_space(c) {
                if !word.is_empty() {
                    out.push(make_word(std::mem::take(&mut word), &pst, owner, link));
                }
                *space_pending = true;
                prev_cjk = false;
            } else {
                if *space_pending && word.is_empty() {
                    out.push(Atom::Space {
                        width: pst.space_width(),
                        owner,
                        link: link.clone(),
                    });
                    *space_pending = false;
                }
                let cur_cjk = is_cjk(c);
                if pst.word_break != WordBreak::KeepAll && !word.is_empty() && (cur_cjk || prev_cjk)
                {
                    out.push(make_word(std::mem::take(&mut word), &pst, owner, link));
                }
                word.push(c);
                prev_cjk = cur_cjk;
            }
        }
        if !word.is_empty() {
            out.push(make_word(word, &pst, owner, link));
        }
    }

    /// Resolves a `content` value to text: quoted strings
    /// (with CSS escapes) and attr(name) are concatenated;
    /// other components (counters, open-quote, ...) skipped.
    fn format_counter(&self, value: i64, style_name: &str) -> String {
        match style_name {
            "decimal-leading-zero" => {
                if value < 0 {
                    format!("-{:02}", value.unsigned_abs())
                } else {
                    format!("{:02}", value)
                }
            }
            "lower-alpha" | "upper-alpha" => {
                if value < 1 {
                    return value.to_string();
                }
                let mut n = value;
                let mut s = String::new();
                while n > 0 {
                    n -= 1;
                    let c = (b'a' + (n % 26) as u8) as char;
                    s.push(c);
                    n /= 26;
                }
                let alpha: String = s.chars().rev().collect();
                if style_name == "upper-alpha" {
                    alpha.to_uppercase()
                } else {
                    alpha
                }
            }
            "lower-roman" | "upper-roman" => {
                if !(1..=3999).contains(&value) {
                    return value.to_string();
                }
                const TABLE: [(i64, &str); 13] = [
                    (1000, "m"),
                    (900, "cm"),
                    (500, "d"),
                    (400, "cd"),
                    (100, "c"),
                    (90, "xc"),
                    (50, "l"),
                    (40, "xl"),
                    (10, "x"),
                    (9, "ix"),
                    (5, "v"),
                    (4, "iv"),
                    (1, "i"),
                ];
                let mut n = value;
                let mut s = String::new();
                for (v, sym) in TABLE {
                    while n >= v {
                        s.push_str(sym);
                        n -= v;
                    }
                }
                if style_name == "upper-roman" {
                    s.to_uppercase()
                } else {
                    s
                }
            }
            _ => value.to_string(),
        }
    }

    fn content_text(&self, node: NodeId, raw: &str) -> String {
        let mut out = String::new();
        let mut rest = raw.trim();
        while !rest.is_empty() {
            let c = rest.chars().next().unwrap();
            if c == '"' || c == '\'' {
                let seg: Vec<char> = rest[1..].chars().collect();
                let mut i = 0usize;
                let mut s = String::new();
                while i < seg.len() {
                    let ch = seg[i];
                    if ch == c {
                        i += 1;
                        break;
                    }
                    if ch == '\\' {
                        i += 1;
                        if i >= seg.len() {
                            break;
                        }
                        let mut hex = String::new();
                        while i < seg.len() && hex.len() < 6 && seg[i].is_ascii_hexdigit() {
                            hex.push(seg[i]);
                            i += 1;
                        }
                        if hex.is_empty() {
                            s.push(seg[i]);
                            i += 1;
                        } else {
                            if i < seg.len() && seg[i].is_whitespace() {
                                i += 1;
                            }
                            if let Some(cp) =
                                u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                            {
                                s.push(cp);
                            }
                        }
                    } else {
                        s.push(ch);
                        i += 1;
                    }
                }
                out.push_str(&s);
                let byte_len = 1 + seg[..i].iter().map(|ch| ch.len_utf8()).sum::<usize>();
                rest = rest[byte_len.min(rest.len())..].trim_start();
            } else if rest.len() >= 5 && rest[..5].eq_ignore_ascii_case("attr(") {
                let close = rest.find(')').unwrap_or(rest.len());
                let name = rest[5..close].trim();
                if let Some(v) = self.doc.get_attribute(node, name) {
                    out.push_str(&v);
                }
                rest = rest[(close + 1).min(rest.len())..].trim_start();
            } else if rest.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("counter("))
                || rest.get(..9).is_some_and(|p| p.eq_ignore_ascii_case("counters("))
            {
                let open = rest.find('(').unwrap_or(rest.len());
                let close = rest.find(')').unwrap_or(rest.len());
                let inner = &rest[open + 1..close.min(rest.len())];
                let parts: Vec<&str> = inner.split(',').collect();
                let cname = parts.first().map(|part| part.trim()).unwrap_or("");
                let cstyle = parts
                    .get(1)
                    .map(|part| part.trim().to_ascii_lowercase())
                    .unwrap_or_else(|| "decimal".to_string());
                let value = self
                    .counters
                    .borrow()
                    .get(cname)
                    .copied()
                    .unwrap_or(0);
                out.push_str(&self.format_counter(value, &cstyle));
                rest = rest[(close + 1).min(rest.len())..].trim_start();
            } else {
                let end = rest.find(|ch: char| ch.is_whitespace()).unwrap_or(rest.len());
                rest = rest[end..].trim_start();
            }
        }
        out
    }

    fn marker_label(&self, node: NodeId, style: &ComputedStyle) -> Option<String> {
        if style.list_style_type == ListStyleType::None {
            return None;
        }
        let ordered = matches!(
            style.list_style_type,
            ListStyleType::Decimal
                | ListStyleType::LowerAlpha
                | ListStyleType::UpperAlpha
                | ListStyleType::LowerRoman
                | ListStyleType::UpperRoman
        );
        let mut index = 1usize;
        if ordered {
            if let Some(parent) = self.doc.node(node).parent {
                let initial = ComputedStyle::initial();
                for sib in self.doc.node(parent).children.clone() {
                    if sib == node {
                        break;
                    }
                    if matches!(self.doc.node(sib).kind, NodeKind::Element { .. })
                        && self.style_of(sib, &initial).list_item
                    {
                        index += 1;
                    }
                }
            }
        }
        list_marker_label(style.list_style_type, index)
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_block(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        cb_x: f64,
        cb_width: f64,
        border_top: f64,
        is_root: bool,
        ambient_floats: &[FloatRect],
        cb_height: Option<f64>,
    ) -> LayoutBox {
        // Counter reset/increment apply as the element's
        // layout starts (document order).
        {
            let mut map = self.counters.borrow_mut();
            for (name, v) in &style.counter_reset {
                map.insert(name.clone(), *v);
            }
            for (name, d) in &style.counter_increment {
                *map.entry(name.clone()).or_insert(0) += *d;
            }
        }
        let font = style.font_size;
        let pad = resolve_edges(style.padding, font, Some(cb_width));
        let border = style.border_width;
        let extras_x = pad[1] + pad[3] + 2.0 * border;
        let extras_y = pad[0] + pad[2] + 2.0 * border;
        let mt = style.margin[0].resolve(font, Some(cb_width)).unwrap_or(0.0);
        let mb = style.margin[2].resolve(font, Some(cb_width)).unwrap_or(0.0);

        let tag = self.tag_of(node).to_string();
        let atomic = if is_atomic_tag(&tag) {
            Some(self.atomic_size(node, style, cb_width, cb_height))
        } else {
            None
        };
        let min_w = style.min_width.resolve(font, Some(cb_width));
        let max_w = style.max_width.resolve(font, Some(cb_width));
        let width_def = match atomic {
            // atomic_size already returns content-box sizes
            // clamped in content space; convert the limits.
            Some((w, _)) => Some(clamp_len(
                w,
                min_w.map(|v| bb_content(v, extras_x, style.box_sizing_border)),
                max_w.map(|v| bb_content(v, extras_x, style.box_sizing_border)),
            )),
            None => style.width.resolve(font, Some(cb_width)).map(|w| {
                bb_content(
                    clamp_len(w, min_w, max_w),
                    extras_x,
                    style.box_sizing_border,
                )
            }),
        };

        let is_table = style.display == Display::Table && atomic.is_none();
        let mut table_grid: Option<TableGrid> = None;
        let (ml, mr, content_w) = if is_table {
            let mut grid = self.table_grid(node, style, cb_width);
            let spacing_h = grid.spacing[0];
            let dims = match style.width.resolve(font, Some(cb_width)).map(|w| {
                bb_content(
                    clamp_len(w, min_w, max_w),
                    extras_x,
                    style.box_sizing_border,
                )
            }) {
                Some(w) => {
                    let avail = (w.max(0.0)
                        - spacing_h * (grid.cols.len() + 1) as f64)
                        .max(0.0);
                    distribute_cols(&mut grid.cols, avail);
                    let ml = style.margin[3].resolve(font, Some(cb_width));
                    let mr = style.margin[1].resolve(font, Some(cb_width));
                    let rest = cb_width - w.max(0.0) - pad[1] - pad[3] - 2.0 * border;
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
                    let ml = style
                        .margin[3]
                        .resolve(font, Some(cb_width))
                        .unwrap_or(0.0);
                    let mr = style
                        .margin[1]
                        .resolve(font, Some(cb_width))
                        .unwrap_or(0.0);
                    if grid.cols.is_empty() {
                        let w =
                            (cb_width - ml - mr - pad[1] - pad[3] - 2.0 * border).max(0.0);
                        (ml, mr, w)
                    } else {
                        let w = grid.cols.iter().sum::<f64>()
                            + spacing_h * (grid.cols.len() + 1) as f64;
                        (ml, mr, w)
                    }
                }
            };
            table_grid = Some(grid);
            dims
        } else {
            match width_def {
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
                    (ml, mr, clamp_len(w, min_w, max_w))
                }
            }
        };

        let x = cb_x + ml;
        let y = border_top;
        let content_x = x + border + pad[3];
        let content_y = y + border + pad[0];
        // Parent/child margin collapsing (the root element's
        // margins never collapse with its children).
        let separated_top = pad[0] > 0.0 || border > 0.0;
        let separated_bottom = pad[2] > 0.0 || border > 0.0;
        let min_h = style.min_height.resolve(font, cb_height);
        let max_h = style.max_height.resolve(font, cb_height);
        let definite_h = match atomic {
            Some((_, h)) => Some(clamp_len(h.max(0.0), min_h, max_h)),
            None => style.height.resolve(font, cb_height).map(|h| {
                bb_content(
                    clamp_len(h.max(0.0), min_h, max_h),
                    extras_y,
                    style.box_sizing_border,
                )
            }),
        }
        .or_else(|| match (style.aspect_ratio, width_def) {
            // aspect-ratio transfers a definite width to the
            // height (the ratio is in box-sizing space).
            (Some(r), Some(w)) if r > 0.0 => {
                Some(((w + extras_x) / r - extras_y).max(0.0))
            }
            _ => None,
        });
        let height_auto = definite_h.is_none();
        let collapse_top = !is_root
            && !separated_top
            && !establishes_bfc(style)
            && atomic.is_none();
        let collapse_bottom = !is_root
            && !separated_bottom
            && !establishes_bfc(style)
            && height_auto;
        let positioned = !matches!(style.position, Position::Static);
        if positioned {
            self.abs_push();
        }
        let mut multicol_geom: (u16, f64, f64) = (0, 0.0, 0.0);
        let (children, auto_h, content_baseline) = if let Some(grid) = &table_grid {
            let (b, h) = self.layout_table_rows(content_x, content_y, content_w, grid);
            (b, h, None)
        } else if style.display == Display::Grid {
            let (b, h) = self.layout_grid(
                node,
                style,
                content_x,
                content_y,
                content_w,
                definite_h,
                ambient_floats,
            );
            (b, h, None)
        } else if matches!(style.display, Display::Flex | Display::InlineFlex) {
            let (b, h) = self.layout_flex(
                node,
                style,
                content_x,
                content_y,
                content_w,
                definite_h,
                ambient_floats,
            );
            (b, h, None)
        } else if atomic.is_none() {
            match self.layout_multicol_geom(
                node,
                style,
                content_x,
                content_y,
                content_w,
                collapse_top,
                collapse_bottom,
                establishes_bfc(style) || style.display == Display::TableCell,
                ambient_floats,
                definite_h,
            ) {
                Some((b, h, geom)) => {
                    multicol_geom = geom;
                    (b, h, None)
                }
                None => self.layout_children(
                    node,
                    style,
                    content_x,
                    content_y,
                    content_w,
                    collapse_top,
                    collapse_bottom,
                    establishes_bfc(style) || style.display == Display::TableCell,
                    ambient_floats,
                    definite_h,
                ),
            }
        } else {
            self.layout_children(
                node,
                style,
                content_x,
                content_y,
                content_w,
                collapse_top,
                collapse_bottom,
                establishes_bfc(style) || style.display == Display::TableCell,
                ambient_floats,
                definite_h,
            )
        };
        let raw_h = definite_h.unwrap_or(auto_h).max(0.0);
        let content_h = if style.box_sizing_border {
            // min/max-height are in border-box space.
            (clamp_len(raw_h + extras_y, min_h, max_h) - extras_y).max(0.0)
        } else {
            clamp_len(raw_h, min_h, max_h)
        };

        let mut bx = LayoutBox {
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
            suppress_edges: 0,
            hidden: style.visibility_hidden,
            baseline: content_baseline.map(|b| border + pad[0] + b),
            clip: style.overflow_hidden,
            opacity: style.opacity,
            visual_offset: (0.0, 0.0),
            text_decoration: 0,
            deco_thickness: 0.0,
            deco_offset: 0.0,
            deco_style: 0,
            text_shadow: Default::default(),
            box_shadow: style.box_shadow.clone(),
            border_radius: style.border_radius,
            image: None,
            outline_width: style.outline_width,
            outline_offset: style.outline_offset,
            outline_color: style.outline_color,
            column_rule_width: style
                .column_rule_width
                .resolve(font, Some(content_w))
                .unwrap_or(0.0)
                .max(0.0),
            column_rule_color: style.column_rule_color.unwrap_or(style.color),
            multi_geometry: multicol_geom,
            transform_scale: (style.transform_scale_x, style.transform_scale_y),
            transform_rotate: style.transform_rotate_deg,
            background_gradient: style.background_gradient.clone(),
            background_image: style.background_image.clone(),
            image_fit: style.object_fit,
            background_fit: style.background_fit,
            background_pos: style.background_pos,
            font_weight: style.font_weight,
            font_italic: style.font_italic,
            link: None,
            border_color: style.border_color,
            background: style.background,
            color: style.color,
            font_size: font,
            text: None,
            children,
        };
        if !style.translate_x.is_empty() || !style.translate_y.is_empty() {
            let vx: f64 = style
                .translate_x
                .iter()
                .map(|l| l.resolve(font, Some(bx.rect.width)).unwrap_or(0.0))
                .sum();
            let vy: f64 = style
                .translate_y
                .iter()
                .map(|l| l.resolve(font, Some(bx.rect.height)).unwrap_or(0.0))
                .sum();
            bx.visual_offset = (vx, vy);
        }
        if atomic.is_some() && tag == "img" {
            // Image: the host decodes `src`; alt text paints
            // inside a light-gray box underneath until a
            // bitmap is available (or forever, if it fails).
            bx.image = self
                .pick_picture_src(node, content_w)
                .or_else(|| self.pick_src(node, content_w))
                .or_else(|| {
                self.doc
                    .get_attribute(node, "src")
                    .filter(|a| !a.is_empty())
                    .map(|a| a.to_string())
            });
        }
        if atomic.is_some() && tag == "video" {
            bx.image = self
                .doc
                .get_attribute(node, "poster")
                .filter(|a| !a.is_empty())
                .map(|a| a.to_string());
        }
        if atomic.is_some() {
            bx.text = self.atomic_label(node, &tag);
            if tag == "img" && bx.background.is_none() {
                bx.background = Some(Color {
                    r: 238,
                    g: 238,
                    b: 238,
                    a: 255,
                });
            }
        }
        if tag == "a" {
            // Block-level (or blockified) anchor: its inline
            // runs were flattened without a link context, so
            // stamp the href onto the laid-out subtree.
            if let Some(href) = self
                .doc
                .get_attribute(node, "href")
                .filter(|h| !h.is_empty())
            {
                let href = href.to_string();
                stamp_link(&mut bx, &href);
            }
        }
        if tag == "summary" {
            // The first <summary> of a <details> stamps a
            // toggle marker the host view flips open/closed
            // on tap (real links inside keep their own href:
            // stamp_link never overwrites).
            let is_first_summary = self.doc.node(node).parent.map_or(false, |p| {
                self.doc.element_name(p) == Some("details")
                    && self
                        .doc
                        .node(p)
                        .children
                        .iter()
                        .copied()
                        .find(|&c| self.doc.element_name(c) == Some("summary"))
                        == Some(node)
            });
            if is_first_summary {
                stamp_link(&mut bx, "kimia-details");
            }
        }
        if positioned {
            // Place collected absolutely-positioned descendants
            // against this box's padding box (before any relative
            // shift, which then moves the whole subtree).
            let pending = self.abs_pop();
            if !pending.is_empty() {
                let pad_rect = Rect {
                    x: bx.rect.x + bx.border_width,
                    y: bx.rect.y + bx.border_width,
                    width: (bx.rect.width - 2.0 * bx.border_width).max(0.0),
                    height: (bx.rect.height - 2.0 * bx.border_width).max(0.0),
                };
                let mut extra = Vec::new();
                for (child, cs) in pending {
                    self.layout_absolute(child, &cs, pad_rect, &mut extra);
                }
                bx.children.extend(extra);
            }
        }
        // List marker: an outside marker box at the left of
        // the first line (visual only; content is unaffected).
        if style.list_item {
            if let Some(label) = self.marker_label(node, style) {
                let mw = label.chars().count() as f64 * style.char_width();
                let marker = LayoutBox {
                    node,
                    kind: BoxKind::Text,
                    rect: Rect {
                        x: (content_x - mw - font * 0.35).max(0.0),
                        y: content_y,
                        width: mw,
                        height: style.line_height_px(),
                    },
                    margin: [0.0; 4],
                    padding: [0.0; 4],
                    border_width: 0.0,
                    suppress_edges: 0,
                    hidden: style.visibility_hidden,
                    baseline: None,
                    clip: false,
                    opacity: 1.0,
                    visual_offset: (0.0, 0.0),
                    text_decoration: 0,
                    deco_thickness: 0.0,
                    deco_offset: 0.0,
                    deco_style: 0,
                    text_shadow: Default::default(),
                    box_shadow: Default::default(),
                    image: None,
                    font_weight: 400,
                    font_italic: false,
                    background_image: None,
                    image_fit: 0,
                    column_rule_width: 0.0,
                    column_rule_color: Color::BLACK,
                    multi_geometry: (0, 0.0, 0.0),
                    transform_scale: (1.0, 1.0),
                    transform_rotate: 0.0,
                    background_gradient: None,
                    background_fit: 0,
                    background_pos: (Length::Percent(0.0), Length::Percent(0.0)),
                    border_radius: Length::Px(0.0),
                    outline_width: 0.0,
                    outline_offset: 0.0,
                    outline_color: None,
                    link: None,
                    border_color: Color::BLACK,
                    background: None,
                    color: style.color,
                    font_size: font,
                    text: Some(label),
                    children: Vec::new(),
                };
                bx.children.insert(0, marker);
            }
        }
        // Sticky children: clamp each in-flow sticky child's
        // visual position within this box's content box (its
        // containing block). Insets act as constraints against
        // the scrollport edges at scroll offset 0 (document
        // origin); bottom/right use the containing block edge
        // (no viewport height is modeled). Sibling layout used
        // natural geometry, so this shift is visual-only.
        for i in 0..bx.children.len() {
            let cnode = bx.children[i].node;
            if cnode == node {
                continue;
            }
            let cs = self.style_of(cnode, style);
            if cs.position != Position::Sticky {
                continue;
            }
            if !matches!(
                cs.display,
                Display::Block | Display::Table | Display::Flex | Display::Grid
            ) {
                continue;
            }
            let cfont = cs.font_size;
            let r = bx.children[i].rect;
            let mut nx = r.x;
            let mut ny = r.y;
            if let Some(t) = cs.top.resolve(cfont, Some(content_h)) {
                ny = ny.max(t);
            }
            if let Some(b) = cs.bottom.resolve(cfont, Some(content_h)) {
                ny = ny.min(content_y + content_h - b - r.height);
            }
            if let Some(l) = cs.left.resolve(cfont, Some(content_w)) {
                nx = nx.max(l);
            }
            if let Some(ri) = cs.right.resolve(cfont, Some(content_w)) {
                nx = nx.min(content_x + content_w - ri - r.width);
            }
            if content_h >= r.height {
                ny = ny.clamp(content_y, content_y + content_h - r.height);
            }
            if content_w >= r.width {
                nx = nx.clamp(content_x, content_x + content_w - r.width);
            }
            let (dx, dy) = (nx - r.x, ny - r.y);
            if dx != 0.0 || dy != 0.0 {
                shift_subtree(&mut bx.children[i], dx, dy);
            }
        }
        if style.position == Position::Relative {
            // Visual offset only: siblings and the parent's cursor
            // already used the unshifted geometry.
            let dx = style
                .left
                .resolve(font, Some(cb_width))
                .unwrap_or(0.0)
                - style
                    .right
                    .resolve(font, Some(cb_width))
                    .unwrap_or(0.0);
            let dy = style.top.resolve(font, None).unwrap_or(0.0)
                - style.bottom.resolve(font, None).unwrap_or(0.0);
            shift_subtree(&mut bx, dx, dy);
        }
        bx
    }

    /// Lays out an absolutely-positioned (or fixed) box against
    /// its containing block `cb` (the padding box of the nearest
    /// positioned ancestor, or the initial containing block).
    /// Auto margins compute to 0; width/height auto stretch
    /// between opposing definite offsets, otherwise shrink-to-fit
    /// (width) / content height. With both offsets of an axis
    /// auto, the box sits at the containing block's origin edge
    /// (static-position approximation).
    fn layout_absolute(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        cb: Rect,
        out: &mut Vec<LayoutBox>,
    ) {
        let font = style.font_size;
        let mut fs = style.clone();
        for m in 0..4 {
            if fs.margin[m] == Length::Auto {
                fs.margin[m] = Length::Px(0.0);
            }
        }
        let pad = resolve_edges(fs.padding, font, Some(cb.width));
        let border = fs.border_width;
        let ml = fs.margin[3].resolve(font, Some(cb.width)).unwrap_or(0.0);
        let mr = fs.margin[1].resolve(font, Some(cb.width)).unwrap_or(0.0);
        let mt = fs.margin[0].resolve(font, Some(cb.width)).unwrap_or(0.0);
        let mb = fs.margin[2].resolve(font, Some(cb.width)).unwrap_or(0.0);
        let left = fs.left.resolve(font, Some(cb.width));
        let right = fs.right.resolve(font, Some(cb.width));
        let top = fs.top.resolve(font, Some(cb.height));
        let bottom = fs.bottom.resolve(font, Some(cb.height));
        let h_extras = pad[1] + pad[3] + 2.0 * border;
        let v_extras = pad[0] + pad[2] + 2.0 * border;

        if fs.width.resolve(font, Some(cb.width)).is_none() {
            let w = if let (Some(l), Some(r)) = (left, right) {
                (cb.width - l - r - ml - mr - h_extras).max(0.0)
            } else {
                let pref = self.preferred_width(node, &fs, cb.width);
                let avail = cb.width
                    - left.unwrap_or(0.0)
                    - right.unwrap_or(0.0)
                    - ml
                    - mr
                    - h_extras;
                (pref - ml - mr - h_extras).clamp(0.0, avail.max(0.0))
            };
            fs.width = Length::Px(bb_value(w, h_extras, fs.box_sizing_border));
        }
        if fs.height.resolve(font, Some(cb.height)).is_none() {
            if let (Some(t), Some(b)) = (top, bottom) {
                let h = (cb.height - t - b - mt - mb - v_extras).max(0.0);
                fs.height = Length::Px(bb_value(h, v_extras, fs.box_sizing_border));
            }
        }

        let tent_x = cb.x + left.unwrap_or(0.0);
        let tent_y_edge = cb.y + top.unwrap_or(0.0);
        let probe = self.layout_block(node, &fs, tent_x, cb.width, tent_y_edge + mt, false, &[], Some(cb.height));
        let mb_w = ml + probe.rect.width + mr;
        let mb_h = mt + probe.rect.height + mb;
        let final_x_edge = if left.is_some() {
            cb.x + left.unwrap()
        } else if right.is_some() {
            cb.x + cb.width - right.unwrap() - mb_w
        } else {
            cb.x
        };
        let final_y_edge = if top.is_some() {
            cb.y + top.unwrap()
        } else if bottom.is_some() {
            cb.y + cb.height - bottom.unwrap() - mb_h
        } else {
            cb.y
        };
        let placed = if (final_x_edge - tent_x).abs() < 1e-9
            && (final_y_edge - tent_y_edge).abs() < 1e-9
        {
            probe
        } else {
            self.layout_block(node, &fs, final_x_edge, cb.width, final_y_edge + mt, false, &[], Some(cb.height))
        };
        out.push(placed);
    }

    /// Collects a table's caption, rows and cells (through row
    /// groups), and per-column preferred widths. `colspan` is
    /// honored; `rowspan` is treated as 1 (subset). Cell margins
    /// are zeroed, as CSS computes them to 0 in table layout.
    fn table_grid(&self, node: NodeId, style: &ComputedStyle, cb_width: f64) -> TableGrid {
        fn collect_row(
            ctx: &Ctx,
            tr: NodeId,
            tr_style: &ComputedStyle,
            rows: &mut Vec<Vec<TableCellInfo>>,
        ) {
            let mut cells = Vec::new();
            for child in ctx.doc.node(tr).children.clone() {
                if ctx.doc.element_name(child).is_none() {
                    continue;
                }
                let cs = ctx.style_of(child, tr_style);
                if cs.display != Display::TableCell {
                    continue;
                }
                let span = ctx
                    .doc
                    .get_attribute(child, "colspan")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .filter(|&n| n > 0)
                    .unwrap_or(1);
                let rowspan = ctx
                    .doc
                    .get_attribute(child, "rowspan")
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .filter(|&n| n > 0)
                    .unwrap_or(1);
                let mut cs = cs;
                cs.margin = [Length::Px(0.0); 4];
                cells.push(TableCellInfo {
                    node: child,
                    style: cs,
                    span,
                    rowspan,
                    col: 0,
                });
            }
            rows.push(cells);
        }

        let mut grid = TableGrid {
            caption: None,
            rows: Vec::new(),
            cols: Vec::new(),
            collapse: style.border_collapse,
            spacing: if style.border_collapse {
                // border-spacing applies only to the separate model.
                [0.0, 0.0]
            } else {
                [
                style.border_spacing[0]
                    .resolve(style.font_size, Some(cb_width))
                    .unwrap_or(0.0)
                    .max(0.0),
                style.border_spacing[1]
                    .resolve(style.font_size, Some(cb_width))
                    .unwrap_or(0.0)
                    .max(0.0),
                ]
            },
        };
        // <col>/<colgroup> width specs (resolved later
        // against the containing block width).
        let mut col_specs: Vec<Option<Length>> = Vec::new();
        let span_attr = |ctx: &Ctx, n: NodeId| -> usize {
            ctx.doc
                .get_attribute(n, "span")
                .and_then(|v| v.trim().parse::<usize>().ok())
                .filter(|&n| n > 0)
                .unwrap_or(1)
        };
        for child in self.doc.node(node).children.clone() {
            if self.doc.element_name(child).is_none() {
                continue;
            }
            let cs = self.style_of(child, style);
            if cs.display == Display::None {
                continue;
            }
            match self.tag_of(child) {
                "col" => {
                    let w = match cs.width {
                        Length::Auto => None,
                        other => Some(other),
                    };
                    for _ in 0..span_attr(self, child) {
                        col_specs.push(w);
                    }
                    continue;
                }
                "colgroup" => {
                    let group_w = match cs.width {
                        Length::Auto => None,
                        other => Some(other),
                    };
                    let cols: Vec<NodeId> = self
                        .doc
                        .node(child)
                        .children
                        .iter()
                        .copied()
                        .filter(|c| self.tag_of(*c) == "col")
                        .collect();
                    if cols.is_empty() {
                        for _ in 0..span_attr(self, child) {
                            col_specs.push(group_w);
                        }
                    } else {
                        for col in cols {
                            let ccs = self.style_of(col, &cs);
                            let w = match ccs.width {
                                Length::Auto => group_w,
                                other => Some(other),
                            };
                            for _ in 0..span_attr(self, col) {
                                col_specs.push(w);
                            }
                        }
                    }
                    continue;
                }
                _ => {}
            }
            if self.tag_of(child) == "caption" {
                if grid.caption.is_none() {
                    grid.caption = Some((child, cs));
                }
                continue;
            }
            match cs.display {
                Display::TableRow => collect_row(self, child, &cs, &mut grid.rows),
                Display::TableRowGroup => {
                    for gc in self.doc.node(child).children.clone() {
                        if self.doc.element_name(gc).is_none() {
                            continue;
                        }
                        let gcs = self.style_of(gc, &cs);
                        if gcs.display == Display::TableRow {
                            collect_row(self, gc, &gcs, &mut grid.rows);
                        }
                    }
                }
                _ => {}
            }
        }

        // Assign columns, skipping slots occupied by rowspans
        // from earlier rows.
        {
            use std::collections::HashSet;
            let mut occupied: HashSet<(usize, usize)> = HashSet::new();
            for (r, row) in grid.rows.iter_mut().enumerate() {
                let mut c = 0usize;
                for cell in row.iter_mut() {
                    while occupied.contains(&(r, c)) {
                        c += 1;
                    }
                    cell.col = c;
                    for rr in r..r + cell.rowspan {
                        for cc in c..c + cell.span {
                            occupied.insert((rr, cc));
                        }
                    }
                    c += cell.span;
                }
            }
        }
        let ncols = grid
            .rows
            .iter()
            .map(|r| {
                r.iter()
                    .map(|c| c.col + c.span)
                    .max()
                    .unwrap_or(0)
            })
            .max()
            .unwrap_or(0);
        let mut prefs = vec![0.0f64; ncols];
        for row in &grid.rows {
            for cell in row {
                let pref = self.preferred_width(cell.node, &cell.style, cb_width);
                if cell.span == 1 {
                    if cell.col < ncols {
                        prefs[cell.col] = prefs[cell.col].max(pref);
                    }
                } else {
                    let per = pref / cell.span as f64;
                    for j in cell.col..(cell.col + cell.span).min(ncols) {
                        prefs[j] = prefs[j].max(per);
                    }
                }
            }
        }
        // Specified <col> widths act as minima over the
        // content-based preferences.
        for (idx, spec) in col_specs.iter().enumerate() {
            if idx < ncols {
                if let Some(w) = spec
                    .and_then(|l| l.resolve(style.font_size, Some(cb_width)))
                    .filter(|w| *w > 0.0)
                {
                    prefs[idx] = prefs[idx].max(w);
                }
            }
        }
        grid.cols = prefs;
        grid
    }

    /// Lays out a table's caption and cell grid inside the table's
    /// content box. Cells stretch to their row's height; their
    /// content stays top-aligned. Returns the boxes and the grid
    /// height (caption plus rows).
    fn layout_table_rows(
        &self,
        content_x: f64,
        content_y: f64,
        content_w: f64,
        grid: &TableGrid,
    ) -> (Vec<LayoutBox>, f64) {
        let [sp_h, sp_v] = grid.spacing;
        let mut boxes: Vec<LayoutBox> = Vec::new();
        let mut y = content_y;
        let caption_at_bottom = grid
            .caption
            .as_ref()
            .map_or(false, |(_, cs)| cs.caption_side_bottom);
        if !caption_at_bottom {
            if let Some((cnode, cs)) = &grid.caption {
                let b = self.layout_block(*cnode, cs, content_x, content_w, y, false, &[], None);
                y += b.rect.height;
                boxes.push(b);
            }
        }
        let grid_top = y + sp_v;
        // Column x positions (with border-spacing on both sides).
        let mut col_x: Vec<f64> = Vec::with_capacity(grid.cols.len());
        {
            let mut x = content_x + sp_h;
            for &w in &grid.cols {
                col_x.push(x);
                x += w + sp_h;
            }
        }
        let cell_span_w = |cell: &TableCellInfo| -> f64 {
            grid.cols[cell.col..(cell.col + cell.span).min(grid.cols.len())]
                .iter()
                .sum()
        };
        let cell_x = |cell: &TableCellInfo| -> f64 {
            col_x.get(cell.col).copied().unwrap_or(content_x + sp_h)
        };
        // Row count includes rows created by overhanging rowspans.
        let nrows = grid
            .rows
            .iter()
            .enumerate()
            .map(|(r, row)| {
                row.iter()
                    .map(|c| r + c.rowspan)
                    .max()
                    .unwrap_or(r + 1)
                    .max(r + 1)
            })
            .max()
            .unwrap_or(0);
        if nrows == 0 {
            if caption_at_bottom {
                if let Some((cnode, cs)) = &grid.caption {
                    let b = self.layout_block(*cnode, cs, content_x, content_w, y + sp_v, false, &[], None);
                    let h = b.rect.height;
                    boxes.push(b);
                    return (boxes, y - content_y + sp_v + h);
                }
            }
            return (boxes, y - content_y + sp_v);
        }
        // Measure pass: border-box height of every cell at its
        // final width.
        let mut measured: Vec<Vec<f64>> = Vec::with_capacity(grid.rows.len());
        for row in &grid.rows {
            let mut row_m = Vec::with_capacity(row.len());
            for cell in row {
                let snap = self.abs_snapshot();
                let b = self.layout_block(
                    cell.node,
                    &cell.style,
                    cell_x(cell),
                    cell_span_w(cell),
                    grid_top,
                    false,
                    &[],
                    None,
                );
                self.abs_rollback(&snap);
                row_m.push(b.rect.height);
            }
            measured.push(row_m);
        }
        // Row heights: single-row cells first, then spanning
        // cells distribute their deficit over the spanned rows.
        let mut row_h = vec![0.0f64; nrows];
        for (r, row) in grid.rows.iter().enumerate() {
            for (ci, cell) in row.iter().enumerate() {
                if cell.rowspan == 1 {
                    row_h[r] = row_h[r].max(measured[r][ci]);
                }
            }
        }
        for (r, row) in grid.rows.iter().enumerate() {
            for (ci, cell) in row.iter().enumerate() {
                if cell.rowspan > 1 {
                    let have: f64 = row_h[r..r + cell.rowspan].iter().sum::<f64>()
                        + sp_v * (cell.rowspan - 1) as f64;
                    if measured[r][ci] > have {
                        let add = (measured[r][ci] - have) / cell.rowspan as f64;
                        for rr in r..r + cell.rowspan {
                            row_h[rr] += add;
                        }
                    }
                }
            }
        }
        let mut row_y: Vec<f64> = Vec::with_capacity(nrows);
        {
            let mut yy = grid_top;
            for &h in &row_h {
                row_y.push(yy);
                yy += h + sp_v;
            }
        }
        // Final layout at the computed positions; auto-height
        // cells stretch to their spanned rows. Under
        // border-collapse each shared edge is drawn once by
        // the thicker border (ties go to the right/bottom
        // neighbor); losers suppress their strip.
        let cell_at = |r: usize, c: usize| -> Option<&TableCellInfo> {
            grid.rows
                .get(r)?
                .iter()
                .find(|cell| c >= cell.col && c < cell.col + cell.span)
        };
        let mut extra_suppress: Vec<(NodeId, u8)> = Vec::new();
        for (r, row) in grid.rows.iter().enumerate() {
            for cell in row {
                let mut b = self.layout_block(
                    cell.node,
                    &cell.style,
                    cell_x(cell),
                    cell_span_w(cell),
                    row_y[r],
                    false,
                    &[],
                    None,
                );
                let height_auto = cell
                    .style
                    .height
                    .resolve(cell.style.font_size, None)
                    .is_none();
                if height_auto && cell.rowspan > 0 {
                    let spanned: f64 = row_h[r..r + cell.rowspan].iter().sum::<f64>()
                        + sp_v * (cell.rowspan - 1) as f64;
                    b.rect.height = spanned;
                }
                // vertical-align on the cell aligns its content
                // within the (possibly stretched) cell height.
                if matches!(
                    cell.style.vertical_align,
                    VerticalAlign::Middle | VerticalAlign::Bottom
                ) {
                    let inner_top = b.rect.y + b.border_width + b.padding[0];
                    let inner_bottom =
                        b.rect.y + b.rect.height - b.border_width - b.padding[2];
                    let extent = b
                        .children
                        .iter()
                        .filter_map(leaf_extent)
                        .reduce(|a, c| (a.0.min(c.0), a.1.max(c.1)));
                    if let Some((ctop, cbot)) = extent {
                        let dy = if cell.style.vertical_align == VerticalAlign::Middle {
                            ((inner_bottom - cbot) - (ctop - inner_top)) / 2.0
                        } else {
                            inner_bottom - cbot
                        };
                        if dy != 0.0 {
                            for c in &mut b.children {
                                shift_subtree_y(c, dy);
                            }
                        }
                    }
                }
                if grid.collapse {
                    let mut se = 0u8;
                    if let Some(right) = cell_at(r, cell.col + cell.span) {
                        if cell.style.border_width > right.style.border_width {
                            // This cell wins: neighbor drops its
                            // left strip (bit 2).
                            extra_suppress.push((right.node, 4));
                        } else {
                            se |= 1;
                        }
                    }
                    if let Some(below) = cell_at(r + cell.rowspan, cell.col) {
                        if cell.style.border_width > below.style.border_width {
                            // This cell wins: neighbor drops its
                            // top strip (bit 3).
                            extra_suppress.push((below.node, 8));
                        } else {
                            se |= 2;
                        }
                    }
                    b.suppress_edges = se;
                }
                boxes.push(b);
            }
        }
        for (bnode, bit) in extra_suppress {
            if let Some(bx) = boxes.iter_mut().find(|b| b.node == bnode) {
                bx.suppress_edges |= bit;
            }
        }
        let total = sp_v + row_h.iter().sum::<f64>() + sp_v * nrows as f64;
        let mut height = y - content_y + total;
        if caption_at_bottom {
            if let Some((cnode, cs)) = &grid.caption {
                let b = self.layout_block(*cnode, cs, content_x, content_w, content_y + total, false, &[], None);
                height += b.rect.height;
                boxes.push(b);
            }
        }
        (boxes, height)
    }

    /// Lays out a flex container's items (subset: row/column,
    /// wrap on the row axis, justify-content distribution,
    /// align-items/self cross alignment, gap, grow/shrink with
    /// flex-basis). Absolutely-positioned children are collected
    /// for the containing-block machinery; floats on items are
    /// ignored (items are blockified). Consecutive inline content
    /// forms an anonymous item that does not flex.
    #[allow(clippy::too_many_arguments)]
    fn layout_flex(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        content_x: f64,
        content_y: f64,
        content_w: f64,
        definite_h: Option<f64>,
        ambient_floats: &[FloatRect],
    ) -> (Vec<LayoutBox>, f64) {
        #[derive(Clone)]
        struct Item {
            node: Option<NodeId>,
            style: Option<ComputedStyle>,
            run: Vec<NodeId>,
            ml: f64,
            mr: f64,
            mt: f64,
            mb: f64,
            pad_h: f64,
            pad_v: f64,
            border: f64,
            grow: f64,
            shrink: f64,
            align: AlignItems,
            base: f64,
            order: i32,
        }
        let zero_item = |run: Vec<NodeId>| Item {
            node: None,
            style: None,
            run,
            ml: 0.0,
            mr: 0.0,
            mt: 0.0,
            mb: 0.0,
            pad_h: 0.0,
            pad_v: 0.0,
            border: 0.0,
            grow: 0.0,
            shrink: 0.0,
            align: AlignItems::Auto,
            base: 0.0,
            order: 0,
        };

        let mut items: Vec<Item> = Vec::new();
        let mut run: Vec<NodeId> = Vec::new();
        macro_rules! flush_run {
            () => {
                if !run.is_empty() && !self.run_is_whitespace_only(&run) {
                    items.push(zero_item(std::mem::take(&mut run)));
                } else {
                    run.clear();
                }
            };
        }
        for child in self.doc.node(node).children.clone() {
            match self.doc.node(child).kind.clone() {
                NodeKind::Text(_) => run.push(child),
                NodeKind::Element { .. } => {
                    let cs = self.style_of(child, style);
                    if cs.display == Display::None {
                        continue;
                    }
                    if matches!(cs.position, Position::Absolute | Position::Fixed) {
                        self.abs_register(child, &cs);
                        continue;
                    }
                    // Direct element children are blockified into
                    // items (per spec); only bare text runs form
                    // anonymous items.
                    flush_run!();
                    let mut fs = cs.clone();
                    for m in 0..4 {
                        if fs.margin[m] == Length::Auto {
                            fs.margin[m] = Length::Px(0.0);
                        }
                    }
                    let f = fs.font_size;
                    let pad = resolve_edges(fs.padding, f, Some(content_w));
                    items.push(Item {
                        node: Some(child),
                        ml: fs.margin[3].resolve(f, Some(content_w)).unwrap_or(0.0),
                        mr: fs.margin[1].resolve(f, Some(content_w)).unwrap_or(0.0),
                        mt: fs.margin[0].resolve(f, Some(content_w)).unwrap_or(0.0),
                        mb: fs.margin[2].resolve(f, Some(content_w)).unwrap_or(0.0),
                        pad_h: pad[1] + pad[3],
                        pad_v: pad[0] + pad[2],
                        border: fs.border_width,
                        grow: fs.flex_grow,
                        shrink: fs.flex_shrink,
                        align: fs.align_self,
                        order: fs.order,
                        style: Some(fs),
                        run: Vec::new(),
                        base: 0.0,
                    });
                }
                _ => {}
            }
        }
        flush_run!();

        // Order-modified document order (stable: DOM order
        // breaks ties; anonymous run items sort as order 0).
        items.sort_by_key(|it| it.order);

        let gap_col = style
            .gap[1]
            .resolve(style.font_size, Some(content_w))
            .unwrap_or(0.0);
        let gap_row = style
            .gap[0]
            .resolve(style.font_size, definite_h)
            .unwrap_or(0.0);
        let reverse = matches!(
            style.flex_direction,
            FlexDirection::RowReverse | FlexDirection::ColumnReverse
        );
        let eff_align = |item_align: AlignItems| {
            if item_align == AlignItems::Auto {
                style.align_items
            } else {
                item_align
            }
        };

        if matches!(
            style.flex_direction,
            FlexDirection::Row | FlexDirection::RowReverse
        ) {
            // Flex base sizes (content widths).
            for item in &mut items {
                item.base = match (&item.node, &item.style) {
                    (Some(n), Some(fs)) => {
                        if let Some(b) = fs.flex_basis.resolve(fs.font_size, Some(content_w)) {
                            bb_content(b, item.pad_h + 2.0 * item.border, fs.box_sizing_border)
                                .max(0.0)
                        } else if let Some(w) =
                            fs.width.resolve(fs.font_size, Some(content_w))
                        {
                            bb_content(w, item.pad_h + 2.0 * item.border, fs.box_sizing_border)
                                .max(0.0)
                        } else {
                            (self.preferred_width(*n, fs, content_w)
                                - item.ml
                                - item.mr
                                - item.pad_h
                                - 2.0 * item.border)
                                .max(0.0)
                        }
                    }
                    _ => self.run_preferred_width(&item.run, style, content_w),
                };
                // min/max-width clamp the flex base size
                // (limits are in box-sizing space).
                if let Some(fs) = &item.style {
                    let ex = item.pad_h + 2.0 * item.border;
                    let mn = fs
                        .min_width
                        .resolve(fs.font_size, Some(content_w))
                        .map(|v| bb_content(v, ex, fs.box_sizing_border));
                    let mx = fs
                        .max_width
                        .resolve(fs.font_size, Some(content_w))
                        .map(|v| bb_content(v, ex, fs.box_sizing_border));
                    item.base = clamp_len(item.base, mn, mx);
                }
            }
            let outer = |it: &Item| it.base + it.pad_h + 2.0 * it.border + it.ml + it.mr;

            // Break into lines.
            let mut lines: Vec<Vec<usize>> = Vec::new();
            let mut cur: Vec<usize> = Vec::new();
            let mut cur_outer = 0.0f64;
            for (i, item) in items.iter().enumerate() {
                let o = outer(item);
                let add = if cur.is_empty() { o } else { o + gap_col };
                if style.flex_wrap == FlexWrap::Wrap
                    && !cur.is_empty()
                    && cur_outer + add > content_w + 1e-9
                {
                    lines.push(std::mem::take(&mut cur));
                    cur.push(i);
                    cur_outer = o;
                } else {
                    cur.push(i);
                    cur_outer += add;
                }
            }
            if !cur.is_empty() || lines.is_empty() {
                lines.push(cur);
            }

            // Pass A: flex each line's main sizes, record its
            // justify distribution, and probe outer heights at
            // the final widths for natural line cross sizes.
            let mut line_justify: Vec<(f64, f64)> = Vec::with_capacity(lines.len());
            let mut line_crosses: Vec<f64> = Vec::with_capacity(lines.len());
            for line in &lines {
                if line.is_empty() {
                    line_justify.push((0.0, 0.0));
                    line_crosses.push(0.0);
                    continue;
                }
                let mut bases: Vec<f64> = line.iter().map(|&i| items[i].base).collect();
                let extras: Vec<f64> = line
                    .iter()
                    .map(|&i| {
                        let it = &items[i];
                        it.pad_h + 2.0 * it.border + it.ml + it.mr
                    })
                    .collect();
                let grows: Vec<f64> = line.iter().map(|&i| items[i].grow).collect();
                let shrinks: Vec<f64> = line.iter().map(|&i| items[i].shrink).collect();
                let leftover = resolve_flex_main(
                    &mut bases,
                    &extras,
                    &grows,
                    &shrinks,
                    content_w,
                    gap_col,
                );
                for (slot, &i) in line.iter().enumerate() {
                    items[i].base = bases[slot];
                }
                line_justify
                    .push(justify_offsets(style.justify_content, leftover, line.len()));
                let mut lc = 0.0f64;
                for &i in line {
                    let item = &items[i];
                    let oc = match (&item.node, &item.style) {
                        (Some(n), Some(fs)) => {
                            if let Some(h) = fs.height.resolve(fs.font_size, definite_h) {
                                item.mt + item.mb + item.pad_v + 2.0 * item.border
                                    + bb_content(h, item.pad_v + 2.0 * item.border, fs.box_sizing_border).max(0.0)
                            } else {
                                let snap = self.abs_snapshot();
                                let mut fs2 = fs.clone();
                                fs2.width = Length::Px(bb_value(item.base.max(0.0), item.pad_h + 2.0 * item.border, fs.box_sizing_border));
                                let probe = self.layout_block(
                                    *n,
                                    &fs2,
                                    content_x,
                                    content_w,
                                    content_y,
                                    false,
                                    ambient_floats,
                                    definite_h,
                                );
                                self.abs_rollback(&snap);
                                item.mt + probe.rect.height + item.mb
                            }
                        }
                        _ => {
                            let snap = self.abs_snapshot();
                            let (_, h, _) = self.layout_inline_run(
                                &item.run,
                                node,
                                style,
                                content_x,
                                item.base,
                                content_y,
                                ambient_floats,
                                definite_h,
                                true,
                                false,
                            );
                            self.abs_rollback(&snap);
                            h
                        }
                    };
                    lc = lc.max(oc);
                }
                line_crosses.push(lc);
            }
            // align-content distributes leftover cross space
            // between lines. Single-line containers stretch
            // their one line to the container cross size.
            let nonempty = lines.iter().filter(|l| !l.is_empty()).count();
            let mut line_off = 0.0f64;
            let mut line_between = 0.0f64;
            if let Some(dh) = definite_h {
                if nonempty == 1 {
                    for (li, c) in line_crosses.iter_mut().enumerate() {
                        if !lines[li].is_empty() {
                            *c = dh;
                        }
                    }
                } else if nonempty > 1 {
                    let total: f64 = line_crosses.iter().sum::<f64>()
                        + gap_row * (nonempty - 1) as f64;
                    let leftover = (dh - total).max(0.0);
                    if style.align_content == JustifyContent::Stretch {
                        let add = leftover / nonempty as f64;
                        for c in &mut line_crosses {
                            *c += add;
                        }
                    } else {
                        let (o, b) =
                            justify_offsets(style.align_content, leftover, nonempty);
                        line_off = o;
                        line_between = b;
                    }
                }
            }

            let mut boxes: Vec<LayoutBox> = Vec::new();
            let mut total_h = 0.0f64;
            let mut line_y = content_y + line_off;
            let nlines = lines.len();
            for (li, line) in lines.iter().enumerate() {
                if line.is_empty() {
                    continue;
                }
                let (start, between) = line_justify[li];
                let mut cursor_x = content_x + start;
                struct Placed {
                    bx: LayoutBox,
                    outer_cross: f64,
                    outer_w: f64,
                    margin_x: f64,
                    mt: f64,
                    mb: f64,
                    align: AlignItems,
                    height_auto: bool,
                    /// Baseline distance from the top margin edge
                    /// (bottom margin edge when no baseline).
                    baseline_dist: f64,
                }
                let line_cross = line_crosses[li];
                let mut placed: Vec<Placed> = Vec::new();
                for &i in line {
                    let item = &items[i];
                    let bx = match (&item.node, &item.style) {
                        (Some(n), Some(fs)) => {
                            let mut fs = fs.clone();
                            fs.width = Length::Px(bb_value(item.base.max(0.0), item.pad_h + 2.0 * item.border, fs.box_sizing_border));
                            self.layout_block(
                                *n,
                                &fs,
                                cursor_x,
                                content_w,
                                line_y + item.mt,
                                false,
                                ambient_floats,
                                definite_h,
                            )
                        }
                        _ => {
                            let (children, h, _) = self.layout_inline_run(
                                &item.run,
                                node,
                                style,
                                cursor_x + item.ml,
                                item.base,
                                line_y + item.mt,
                                ambient_floats,
                                definite_h,
                                true,
                                false,
                            );
                            LayoutBox {
                                node,
                                kind: BoxKind::Block,
                                rect: Rect {
                                    x: cursor_x + item.ml,
                                    y: line_y + item.mt,
                                    width: item.base,
                                    height: h,
                                },
                                margin: [item.mt, item.mr, item.mb, item.ml],
                                padding: [0.0; 4],
                                border_width: 0.0,
                                suppress_edges: 0,
                                hidden: false,
                                baseline: None,
                                clip: false,
                                opacity: 1.0,
                                visual_offset: (0.0, 0.0),
                                text_decoration: 0,
                                deco_thickness: 0.0,
                                deco_offset: 0.0,
                                deco_style: 0,
                                text_shadow: Default::default(),
                                box_shadow: Default::default(),
                                image: None,
                                font_weight: 400,
                                font_italic: false,
                                background_image: None,
                                image_fit: 0,
                                column_rule_width: 0.0,
                                column_rule_color: Color::BLACK,
                                multi_geometry: (0, 0.0, 0.0),
                                transform_scale: (1.0, 1.0),
                                transform_rotate: 0.0,
                                background_gradient: None,
                                background_fit: 0,
                                background_pos: (Length::Percent(0.0), Length::Percent(0.0)),
                                border_radius: Length::Px(0.0),
                                outline_width: 0.0,
                                outline_offset: 0.0,
                                outline_color: None,
                                link: None,
                                border_color: Color::BLACK,
                                background: None,
                                color: style.color,
                                font_size: style.font_size,
                                text: None,
                                children,
                            }
                        }
                    };
                    let outer_cross = item.mt + bx.rect.height + item.mb;
                    let height_auto = match &item.style {
                        Some(fs) => fs
                            .height
                            .resolve(fs.font_size, definite_h)
                            .is_none(),
                        None => true,
                    };
                    let baseline_dist = bx
                        .baseline
                        .map(|bl| item.mt + bl)
                        .unwrap_or(item.mt + bx.rect.height + item.mb);
                    placed.push(Placed {
                        bx,
                        outer_cross,
                        outer_w: outer(item),
                        margin_x: cursor_x,
                        mt: item.mt,
                        mb: item.mb,
                        align: eff_align(item.align),
                        height_auto,
                        baseline_dist,
                    });
                    cursor_x += outer(item) + gap_col + between;
                }
                // Baseline-aligned items share one baseline; the
                // line grows if ascent+descent exceeds the
                // natural cross size.
                let line_baseline = placed
                    .iter()
                    .filter(|p| p.align == AlignItems::Baseline)
                    .map(|p| p.baseline_dist)
                    .fold(0.0f64, f64::max);
                let mut line_cross = line_cross;
                if placed.iter().any(|p| p.align == AlignItems::Baseline) {
                    let descent = placed
                        .iter()
                        .filter(|p| p.align == AlignItems::Baseline)
                        .map(|p| p.outer_cross - p.baseline_dist)
                        .fold(0.0f64, f64::max);
                    line_cross = line_cross.max(line_baseline + descent);
                }
                for mut p in placed {
                    match p.align {
                        AlignItems::Baseline => {
                            shift_subtree(&mut p.bx, 0.0, line_baseline - p.baseline_dist)
                        }
                        AlignItems::FlexEnd => {
                            shift_subtree(&mut p.bx, 0.0, line_cross - p.outer_cross)
                        }
                        AlignItems::Center => {
                            shift_subtree(&mut p.bx, 0.0, (line_cross - p.outer_cross) / 2.0)
                        }
                        AlignItems::Stretch if p.height_auto => {
                            p.bx.rect.height = (line_cross - p.mt - p.mb).max(0.0);
                        }
                        _ => {}
                    }
                    if reverse {
                        let target =
                            content_x + content_w - (p.margin_x - content_x) - p.outer_w;
                        shift_subtree(&mut p.bx, target - p.margin_x, 0.0);
                    }
                    boxes.push(p.bx);
                }
                total_h += line_cross;
                if li + 1 < nlines {
                    total_h += gap_row;
                    line_y += line_cross + gap_row + line_between;
                }
            }
            return (boxes, total_h);
        }

        // Column direction. With flex-wrap: wrap and a definite
        // container height, items break into columns (each as
        // tall as the container main size).
        let mut widths: Vec<f64> = Vec::with_capacity(items.len());
        for item in &items {
            let w = match (&item.node, &item.style) {
                (Some(n), Some(fs)) => {
                    if let Some(w) = fs.width.resolve(fs.font_size, Some(content_w)) {
                        bb_content(w, item.pad_h + 2.0 * item.border, fs.box_sizing_border)
                            .max(0.0)
                    } else if eff_align(item.align) == AlignItems::Stretch {
                        (content_w - item.ml - item.mr - item.pad_h - 2.0 * item.border)
                            .max(0.0)
                    } else {
                        (self.preferred_width(*n, fs, content_w)
                            - item.ml
                            - item.mr
                            - item.pad_h
                            - 2.0 * item.border)
                            .clamp(0.0, content_w.max(0.0))
                    }
                }
                _ => {
                    if eff_align(item.align) == AlignItems::Stretch {
                        content_w.max(0.0)
                    } else {
                        self.run_preferred_width(&item.run, style, content_w)
                            .min(content_w.max(0.0))
                    }
                }
            };
            widths.push(w);
        }
        // Main (height) bases: definite, or measured at final width.
        for (idx, item) in items.iter_mut().enumerate() {
            item.base = match (&item.node, &item.style) {
                (Some(n), Some(fs)) => {
                    if let Some(b) = fs.flex_basis.resolve(fs.font_size, definite_h) {
                        bb_content(b, item.pad_v + 2.0 * item.border, fs.box_sizing_border)
                            .max(0.0)
                    } else if let Some(h) = fs.height.resolve(fs.font_size, definite_h) {
                        bb_content(h, item.pad_v + 2.0 * item.border, fs.box_sizing_border)
                            .max(0.0)
                    } else {
                        let snap = self.abs_snapshot();
                        let mut fs2 = fs.clone();
                        fs2.width = Length::Px(bb_value(widths[idx], item.pad_h + 2.0 * item.border, fs.box_sizing_border));
                        let probe = self.layout_block(
                            *n,
                            &fs2,
                            content_x,
                            content_w,
                            content_y,
                            false,
                            ambient_floats,
                            definite_h,
                        );
                        self.abs_rollback(&snap);
                        probe.rect.height
                    }
                }
                _ => {
                    let snap = self.abs_snapshot();
                    let (_, h, _) = self.layout_inline_run(
                        &item.run,
                        node,
                        style,
                        content_x,
                        widths[idx],
                        content_y,
                        ambient_floats,
                        definite_h,
                        true,
                        false,
                    );
                    self.abs_rollback(&snap);
                    h
                }
            };
            if let Some(fs) = &item.style {
                let ex = item.pad_v + 2.0 * item.border;
                let mn = fs
                    .min_height
                    .resolve(fs.font_size, definite_h)
                    .map(|v| bb_content(v, ex, fs.box_sizing_border));
                let mx = fs
                    .max_height
                    .resolve(fs.font_size, definite_h)
                    .map(|v| bb_content(v, ex, fs.box_sizing_border));
                item.base = clamp_len(item.base, mn, mx);
            }
        }
        let outer_h = |it: &Item| it.base + it.pad_v + 2.0 * it.border + it.mt + it.mb;
        let n = items.len();
        // Column packing: break items into columns bounded by
        // the definite height (wrap only; otherwise one column).
        // Each column is flexed against the full height.
        let columns: Vec<Vec<usize>> = {
            let mut cols: Vec<Vec<usize>> = Vec::new();
            if style.flex_wrap == FlexWrap::Wrap {
                if let Some(dh) = definite_h {
                    let mut cur: Vec<usize> = Vec::new();
                    let mut cur_h = 0.0f64;
                    for (i, it) in items.iter().enumerate() {
                        let o = outer_h(it);
                        let add = if cur.is_empty() { o } else { o + gap_row };
                        if !cur.is_empty() && cur_h + add > dh + 1e-9 {
                            cols.push(std::mem::take(&mut cur));
                            cur.push(i);
                            cur_h = o;
                        } else {
                            cur.push(i);
                            cur_h += add;
                        }
                    }
                    if !cur.is_empty() || cols.is_empty() {
                        cols.push(cur);
                    }
                } else {
                    cols.push((0..n).collect());
                }
            } else {
                cols.push((0..n).collect());
            }
            cols
        };
        let mut col_widths: Vec<f64> = columns
            .iter()
            .map(|col| {
                col.iter()
                    .map(|&i| {
                        widths[i] + items[i].pad_h
                            + 2.0 * items[i].border
                            + items[i].ml
                            + items[i].mr
                    })
                    .fold(0.0f64, f64::max)
            })
            .collect();
        // align-content distributes leftover width between
        // wrapped columns (stretch grows them equally).
        let mut col_off = 0.0f64;
        let mut col_between = 0.0f64;
        if style.flex_wrap == FlexWrap::Wrap && columns.len() > 1 {
            let total_w: f64 = col_widths.iter().sum::<f64>()
                + gap_col * (columns.len() - 1) as f64;
            let leftover_w = (content_w - total_w).max(0.0);
            if style.align_content == JustifyContent::Stretch {
                let add = leftover_w / columns.len() as f64;
                for w in &mut col_widths {
                    *w += add;
                }
            } else {
                let (o, b) = justify_offsets(
                    style.align_content,
                    leftover_w,
                    columns.len(),
                );
                col_off = o;
                col_between = b;
            }
        }
        let (leftover, container_main) = match definite_h {
            Some(dh) => {
                // Flex each column (flex line) against the full
                // height; nowrap is the single-column case.
                let mut single_leftover = 0.0;
                for col in &columns {
                    let mut bases: Vec<f64> =
                        col.iter().map(|&i| items[i].base).collect();
                    let extras: Vec<f64> = col
                        .iter()
                        .map(|&i| {
                            items[i].pad_v + 2.0 * items[i].border
                                + items[i].mt + items[i].mb
                        })
                        .collect();
                    let grows: Vec<f64> = col.iter().map(|&i| items[i].grow).collect();
                    let shrinks: Vec<f64> =
                        col.iter().map(|&i| items[i].shrink).collect();
                    let left = resolve_flex_main(
                        &mut bases,
                        &extras,
                        &grows,
                        &shrinks,
                        dh,
                        gap_row,
                    );
                    for (k, &i) in col.iter().enumerate() {
                        items[i].base = bases[k];
                    }
                    if col.len() == items.len() {
                        single_leftover = left;
                    }
                }
                (single_leftover, dh)
            }
            None => (
                0.0,
                items.iter().map(|it| outer_h(it)).sum::<f64>()
                    + gap_row * n.saturating_sub(1) as f64,
            ),
        };
        let (start, between) =
            justify_offsets(style.justify_content, leftover, n.max(1));
        let span = if definite_h.is_some() {
            container_main
        } else {
            container_main
        };
        let mut boxes: Vec<LayoutBox> = Vec::new();
        let mut total_h = 0.0f64;
        let mut col_x = content_x + col_off;
        let wrap = style.flex_wrap == FlexWrap::Wrap;
        for (ci, col) in columns.iter().enumerate() {
            // Distribute this column's leftover along its main axis.
            let col_used: f64 =
                col.iter().map(|&i| outer_h(&items[i])).sum::<f64>()
                    + gap_row * col.len().saturating_sub(1) as f64;
            let col_leftover = (container_main - col_used).max(0.0);
            let (cstart, cbetween) = if wrap {
                justify_offsets(style.justify_content, col_leftover, col.len().max(1))
            } else {
                (start, between)
            };
            let col_w = col_widths[ci];
            let mut y = content_y + cstart;
            for &idx in col {
                let item = &items[idx];
                let ow = widths[idx] + item.pad_h + 2.0 * item.border + item.ml + item.mr;
                let align = eff_align(item.align);
                let margin_x = match align {
                    AlignItems::Center => col_x + (col_w - ow) / 2.0,
                    AlignItems::FlexEnd => col_x + col_w - ow,
                    _ => col_x,
                };
                let bx = match (&item.node, &item.style) {
                    (Some(nd), Some(fs)) => {
                        let mut fs = fs.clone();
                        fs.width = Length::Px(bb_value(widths[idx], item.pad_h + 2.0 * item.border, fs.box_sizing_border));
                        // Override the height when flexing (or a
                        // definite flex-basis) changed the main size
                        // away from the resolved height property.
                        let resolved_h = fs.height.resolve(fs.font_size, definite_h).map(|h| bb_content(h, item.pad_v + 2.0 * item.border, fs.box_sizing_border));
                        if resolved_h != Some(item.base) {
                            fs.height = Length::Px(bb_value(item.base.max(0.0), item.pad_v + 2.0 * item.border, fs.box_sizing_border));
                        }
                        self.layout_block(
                            *nd,
                            &fs,
                            margin_x,
                            content_w,
                            y + item.mt,
                            false,
                            ambient_floats,
                            definite_h,
                        )
                    }
                    _ => {
                        let (children, h, _) = self.layout_inline_run(
                            &item.run,
                            node,
                            style,
                            margin_x + item.ml,
                            widths[idx],
                            y + item.mt,
                            ambient_floats,
                            definite_h,
                            true,
                            false,
                        );
                        LayoutBox {
                            node,
                            kind: BoxKind::Block,
                            rect: Rect {
                                x: margin_x + item.ml,
                                y: y + item.mt,
                                width: widths[idx],
                                height: h,
                            },
                            margin: [item.mt, item.mr, item.mb, item.ml],
                            padding: [0.0; 4],
                            border_width: 0.0,
                            suppress_edges: 0,
                            hidden: false,
                            baseline: None,
                            clip: false,
                            opacity: 1.0,
                            visual_offset: (0.0, 0.0),
                            text_decoration: 0,
                            deco_thickness: 0.0,
                            deco_offset: 0.0,
                            deco_style: 0,
                            text_shadow: Default::default(),
                            box_shadow: Default::default(),
                            image: None,
                            font_weight: 400,
                            font_italic: false,
                            background_image: None,
                            image_fit: 0,
                            column_rule_width: 0.0,
                            column_rule_color: Color::BLACK,
                            multi_geometry: (0, 0.0, 0.0),
                            transform_scale: (1.0, 1.0),
                            transform_rotate: 0.0,
                            background_gradient: None,
                            background_fit: 0,
                            background_pos: (Length::Percent(0.0), Length::Percent(0.0)),
                            border_radius: Length::Px(0.0),
                            outline_width: 0.0,
                            outline_offset: 0.0,
                            outline_color: None,
                            link: None,
                            border_color: Color::BLACK,
                            background: None,
                            color: style.color,
                            font_size: style.font_size,
                            text: None,
                            children,
                        }
                    }
                };
                let mut bx = bx;
                if reverse {
                    let oh = item.mt + bx.rect.height + item.mb;
                    let my = y;
                    let target = content_y + span - (my - content_y) - oh;
                    shift_subtree(&mut bx, 0.0, target - my);
                }
                if ci == 0 {
                    total_h += item.mt + bx.rect.height + item.mb;
                }
                boxes.push(bx);
                y += outer_h(item) + gap_row + cbetween;
            }
            col_x += col_w + gap_col + col_between;
        }
        let first_col_len = columns.first().map(|c| c.len()).unwrap_or(0);
        if first_col_len > 1 {
            total_h += gap_row * (first_col_len - 1) as f64;
        }
        (boxes, total_h)
    }

    /// Preferred (unwrapped single-line) width of an anonymous
    /// flex item's inline run.
    fn run_preferred_width(&self, run: &[NodeId], style: &ComputedStyle, cb_width: f64) -> f64 {
        let mut total = 0.0;
        for &child in run {
            match &self.doc.node(child).kind {
                NodeKind::Text(text) => {
                    total += text.chars().count() as f64 * style.char_width();
                }
                NodeKind::Element { .. } => {
                    let cs = self.style_of(child, style);
                    if cs.display != Display::None {
                        total += self.preferred_width(child, &cs, cb_width);
                    }
                }
                _ => {}
            }
        }
        total
    }

    /// Lays out a grid container (subset): track templates with
    /// length/fr/auto sizes, auto placement (sparse, row-major)
    /// plus definite line placement, spans on both axes,
    /// justify/align distribution of leftover space, and
    /// justify/align self positioning with stretch defaults.
    /// Items are blockified; floats are ignored;
    /// absolutely-positioned children use the usual
    /// containing-block machinery; consecutive inline content
    /// forms anonymous items.
    #[allow(clippy::too_many_arguments)]
    fn layout_grid(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        content_x: f64,
        content_y: f64,
        content_w: f64,
        definite_h: Option<f64>,
        ambient_floats: &[FloatRect],
    ) -> (Vec<LayoutBox>, f64) {
        #[derive(Clone)]
        struct GItem {
            node: Option<NodeId>,
            style: Option<ComputedStyle>,
            run: Vec<NodeId>,
            ml: f64,
            mr: f64,
            mt: f64,
            mb: f64,
            pad_h: f64,
            pad_v: f64,
            border: f64,
            col_start: Option<usize>,
            col_span: usize,
            row_start: Option<usize>,
            row_span: usize,
            justify_self: AlignItems,
            align_self: AlignItems,
            order: i32,
            // resolved during layout
            col: usize,
            row: usize,
            width: f64,
            height_auto: bool,
        }
        let eff = |self_a: AlignItems, container_a: AlignItems| {
            if self_a == AlignItems::Auto {
                container_a
            } else {
                self_a
            }
        };

        // Named-area rectangles (row0, col0, row1excl, col1excl)
        // from the container's grid-template-areas.
        let mut area_map: std::collections::HashMap<String, (usize, usize, usize, usize)> =
            std::collections::HashMap::new();
        for (r, row) in style.grid_template_areas.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if let Some(name) = cell {
                    area_map
                        .entry(name.clone())
                        .and_modify(|e| {
                            e.0 = e.0.min(r);
                            e.1 = e.1.min(c);
                            e.2 = e.2.max(r + 1);
                            e.3 = e.3.max(c + 1);
                        })
                        .or_insert((r, c, r + 1, c + 1));
                }
            }
        }

        // ---- collect items (mirrors flex collection) ----
        let mut items: Vec<GItem> = Vec::new();
        let mut run: Vec<NodeId> = Vec::new();
        macro_rules! flush_run {
            () => {
                if !run.is_empty() && !self.run_is_whitespace_only(&run) {
                    items.push(GItem {
                        node: None,
                        style: None,
                        run: std::mem::take(&mut run),
                        ml: 0.0, mr: 0.0, mt: 0.0, mb: 0.0,
                        pad_h: 0.0, pad_v: 0.0, border: 0.0,
                        col_start: None, col_span: 1,
                        row_start: None, row_span: 1,
                        justify_self: AlignItems::Auto,
                        align_self: AlignItems::Auto,
                        order: 0,
                        col: 0, row: 0, width: 0.0, height_auto: true,
                    });
                } else {
                    run.clear();
                }
            };
        }
        for child in self.doc.node(node).children.clone() {
            match self.doc.node(child).kind.clone() {
                NodeKind::Text(_) => run.push(child),
                NodeKind::Element { .. } => {
                    let cs = self.style_of(child, style);
                    if cs.display == Display::None {
                        continue;
                    }
                    if matches!(cs.position, Position::Absolute | Position::Fixed) {
                        self.abs_register(child, &cs);
                        continue;
                    }
                    // Direct element children are blockified into
                    // items (per spec); only bare text runs form
                    // anonymous items.
                    flush_run!();
                    let mut fs = cs.clone();
                    for m in 0..4 {
                        if fs.margin[m] == Length::Auto {
                            fs.margin[m] = Length::Px(0.0);
                        }
                    }
                    let f = fs.font_size;
                    let pad = resolve_edges(fs.padding, f, Some(content_w));
                    let (
                        mut g_col_start,
                        mut g_col_span,
                        mut g_row_start,
                        mut g_row_span,
                    ) = (
                        fs.grid_col_start.filter(|&n| n >= 1).map(|n| (n - 1) as usize),
                        fs.grid_col_span.max(1) as usize,
                        fs.grid_row_start.filter(|&n| n >= 1).map(|n| (n - 1) as usize),
                        fs.grid_row_span.max(1) as usize,
                    );
                    // A named grid-area overrides line placement.
                    if let Some(name) = &fs.grid_area_name {
                        if let Some(&(r0, c0, r1, c1)) = area_map.get(name) {
                            g_row_start = Some(r0);
                            g_col_start = Some(c0);
                            g_row_span = (r1 - r0).max(1);
                            g_col_span = (c1 - c0).max(1);
                        }
                    }
                    items.push(GItem {
                        node: Some(child),
                        ml: fs.margin[3].resolve(f, Some(content_w)).unwrap_or(0.0),
                        mr: fs.margin[1].resolve(f, Some(content_w)).unwrap_or(0.0),
                        mt: fs.margin[0].resolve(f, Some(content_w)).unwrap_or(0.0),
                        mb: fs.margin[2].resolve(f, Some(content_w)).unwrap_or(0.0),
                        pad_h: pad[1] + pad[3],
                        pad_v: pad[0] + pad[2],
                        border: fs.border_width,
                        col_start: g_col_start,
                        col_span: g_col_span,
                        row_start: g_row_start,
                        row_span: g_row_span,
                        justify_self: fs.justify_self,
                        align_self: fs.align_self,
                        order: fs.order,
                        style: Some(fs),
                        run: Vec::new(),
                        col: 0, row: 0, width: 0.0, height_auto: true,
                    });
                }
                _ => {}
            }
        }
        flush_run!();
        // Auto-placement follows order-modified document order.
        items.sort_by_key(|it| it.order);
        if items.is_empty() {
            return (Vec::new(), 0.0);
        }

        let gap_col = style.gap[1].resolve(style.font_size, Some(content_w)).unwrap_or(0.0);
        let gap_row = style.gap[0].resolve(style.font_size, definite_h).unwrap_or(0.0);

        // Expand repeat(auto-fill/auto-fit, ...) against the
        // container size: count = max(1, floor((size + gap) /
        // (track + gap))). Rows expand against the definite
        // height only (indefinite collapses to one track).
        let expand_auto_repeat = |tracks: &[TrackSize],
                                  container: f64,
                                  gap: f64|
         -> Vec<TrackSize> {
            let mut out: Vec<TrackSize> = Vec::new();
            let font = style.font_size;
            for t in tracks {
                match *t {
                    TrackSize::AutoRepeatLength(l) => {
                        let px = l.resolve(font, Some(container)).unwrap_or(0.0).max(0.0);
                        let n = if px + gap > 0.0 {
                            ((container + gap) / (px + gap)).floor().max(1.0) as usize
                        } else {
                            1
                        };
                        for _ in 0..n.min(1024) {
                            out.push(TrackSize::Length(l));
                        }
                    }
                    TrackSize::AutoRepeatMinMax { min, fr } => {
                        let px = min.resolve(font, Some(container)).unwrap_or(0.0).max(0.0);
                        let n = if px + gap > 0.0 {
                            ((container + gap) / (px + gap)).floor().max(1.0) as usize
                        } else {
                            1
                        };
                        for _ in 0..n.min(1024) {
                            out.push(TrackSize::Fr(fr));
                        }
                    }
                    other => out.push(other),
                }
            }
            out
        };
        let col_tracks = expand_auto_repeat(
            &style.grid_template_columns,
            content_w,
            gap_col,
        );
        let row_tracks =
            expand_auto_repeat(&style.grid_template_rows, definite_h.unwrap_or(0.0), gap_row);

        // ---- placement ----
        let explicit_cols = col_tracks.len();
        let mut occupied: Vec<Vec<bool>> = Vec::new();
        let mut put = |occupied: &mut Vec<Vec<bool>>, r: usize, c: usize, rs: usize, cs: usize| {
            while occupied.len() < r + rs {
                occupied.push(Vec::new());
            }
            for row in occupied.iter_mut().skip(r).take(rs) {
                if row.len() < c + cs {
                    row.resize(c + cs, false);
                }
            }
            for rr in r..r + rs {
                for cc in c..c + cs {
                    occupied[rr][cc] = true;
                }
            }
        };
        let free = |occupied: &Vec<Vec<bool>>, r: usize, c: usize, rs: usize, cs: usize| {
            for rr in r..r + rs {
                for cc in c..c + cs {
                    if occupied.get(rr).and_then(|row| row.get(cc)) == Some(&true) {
                        return false;
                    }
                }
            }
            true
        };
        let mut extent_cols = explicit_cols.max(1);
        let mut extent_rows = 0usize;
        // Phase A: definite row+col.
        for i in 0..items.len() {
            let (r0, c0, rs, cs) = (
                items[i].row_start,
                items[i].col_start,
                items[i].row_span,
                items[i].col_span,
            );
            if let (Some(r), Some(c)) = (r0, c0) {
                items[i].row = r;
                items[i].col = c;
                put(&mut occupied, r, c, rs, cs);
                extent_cols = extent_cols.max(c + cs);
                extent_rows = extent_rows.max(r + rs);
            }
        }
        // Phase B: definite col, auto row (scan from row 0).
        // Phase C: definite row, auto col (scan current extent).
        // Phase D: fully auto with a sparse row-major cursor.
        let mut cursor = (0usize, 0usize);
        for i in 0..items.len() {
            if items[i].row_start.is_some() && items[i].col_start.is_some() {
                continue;
            }
            let (rs, cs) = (items[i].row_span, items[i].col_span);
            let (r, c) = if let Some(c0) = items[i].col_start {
                let mut r = 0;
                while !free(&occupied, r, c0, rs, cs) {
                    r += 1;
                }
                (r, c0)
            } else if let Some(r0) = items[i].row_start {
                let limit = extent_cols.max(cs);
                let mut c = 0;
                loop {
                    if c + cs > limit {
                        // No free slot: extend the grid.
                        extent_cols = c + cs;
                        break;
                    }
                    if free(&occupied, r0, c, rs, cs) {
                        break;
                    }
                    c += 1;
                }
                (r0, c)
            } else {
                extent_cols = extent_cols.max(cs);
                if style.grid_auto_flow_dense {
                    // Dense packing: restart the search from
                    // the grid start so earlier holes fill in.
                    cursor = (0, 0);
                }
                let (mut r, mut c) = cursor;
                loop {
                    if c + cs > extent_cols {
                        r += 1;
                        c = 0;
                        continue;
                    }
                    if free(&occupied, r, c, rs, cs) {
                        break;
                    }
                    c += 1;
                }
                cursor = (r, c + cs);
                (r, c)
            };
            items[i].row = r;
            items[i].col = c;
            put(&mut occupied, r, c, rs, cs);
            extent_cols = extent_cols.max(c + cs);
            extent_rows = extent_rows.max(r + rs);
        }
        let ncols = extent_cols.max(1);
        let nrows = extent_rows.max(1);

        // ---- track sizing: columns ----
        let col_size = |idx: usize, tracks: &[TrackSize]| -> TrackSize {
            tracks.get(idx).copied().unwrap_or(TrackSize::Auto)
        };
        let mut col_w: Vec<f64> = vec![0.0; ncols];
        let mut col_fr: Vec<f64> = vec![0.0; ncols];
        for c in 0..ncols {
            match col_size(c, &col_tracks) {
                TrackSize::Length(l) => {
                    col_w[c] = l.resolve(style.font_size, Some(content_w)).unwrap_or(0.0).max(0.0)
                }
                TrackSize::Fr(f) => col_fr[c] = f,
                TrackSize::Auto
                | TrackSize::AutoRepeatLength(_)
                | TrackSize::AutoRepeatMinMax { .. } => {}
            }
        }
        // Auto columns from single-span items' preferred widths.
        for it in &items {
            if it.col_span == 1 && col_size(it.col, &col_tracks) == TrackSize::Auto {
                let pref = match (&it.node, &it.style) {
                    (Some(n), Some(fs)) => self.preferred_width(*n, fs, content_w),
                    _ => self.run_preferred_width(&it.run, style, content_w),
                };
                col_w[it.col] = col_w[it.col].max(pref);
            }
        }
        // Spanning items: distribute deficits over auto tracks.
        for it in &items {
            if it.col_span > 1 {
                let pref = match (&it.node, &it.style) {
                    (Some(n), Some(fs)) => self.preferred_width(*n, fs, content_w),
                    _ => self.run_preferred_width(&it.run, style, content_w),
                };
                let have: f64 = col_w[it.col..it.col + it.col_span].iter().sum::<f64>()
                    + gap_col * (it.col_span - 1) as f64;
                if pref > have {
                    let add = (pref - have) / it.col_span as f64;
                    for c in it.col..it.col + it.col_span {
                        if col_size(c, &col_tracks) == TrackSize::Auto {
                            col_w[c] += add;
                        }
                    }
                }
            }
        }
        // fr columns share the leftover (container width is definite).
        let used: f64 = col_w.iter().sum::<f64>() + gap_col * (ncols - 1) as f64;
        let fr_total: f64 = col_fr.iter().sum();
        if fr_total > 0.0 {
            let leftover = (content_w - used).max(0.0);
            for c in 0..ncols {
                if col_fr[c] > 0.0 {
                    col_w[c] = leftover * col_fr[c] / fr_total;
                }
            }
        }
        let total_cols: f64 = col_w.iter().sum::<f64>() + gap_col * (ncols - 1) as f64;
        let (col_start, col_between) =
            justify_offsets(style.justify_content, content_w - total_cols, ncols);
        let mut col_x: Vec<f64> = Vec::with_capacity(ncols);
        {
            let mut x = content_x + col_start;
            for &w in &col_w {
                col_x.push(x);
                x += w + gap_col + col_between;
            }
        }

        // ---- item widths (content width inside its cell) ----
        let cell_w = |it: &GItem| -> f64 {
            col_w[it.col..it.col + it.col_span].iter().sum::<f64>()
                + gap_col * (it.col_span - 1) as f64
        };
        for it in items.iter_mut() {
            if let Some(fs) = &it.style {
                it.height_auto = fs.height.resolve(fs.font_size, definite_h).is_none();
            }
            it.width = match (&it.node, &it.style) {
                (Some(_), Some(fs)) => {
                    if let Some(w) = fs.width.resolve(fs.font_size, Some(content_w)) {
                        bb_content(w, it.pad_h + 2.0 * it.border, fs.box_sizing_border).max(0.0)
                    } else if eff(it.justify_self, style.justify_items) == AlignItems::Stretch {
                        (cell_w(it) - it.ml - it.mr - it.pad_h - 2.0 * it.border).max(0.0)
                    } else {
                        (self.preferred_width(it.node.unwrap(), fs, content_w)
                            - it.ml - it.mr - it.pad_h - 2.0 * it.border)
                            .clamp(0.0, cell_w(it).max(0.0))
                    }
                }
                _ => {
                    if eff(it.justify_self, style.justify_items) == AlignItems::Stretch {
                        cell_w(it)
                    } else {
                        self.run_preferred_width(&it.run, style, content_w)
                            .min(cell_w(it).max(0.0))
                    }
                }
            };
        }

        // ---- track sizing: rows ----
        let mut row_h: Vec<f64> = vec![0.0; nrows];
        let mut row_fr: Vec<f64> = vec![0.0; nrows];
        let row_fixed = |idx: usize, tracks: &[TrackSize]| -> Option<f64> {
            // None = auto (content-sized).
            match tracks.get(idx).copied().unwrap_or(TrackSize::Auto) {
                TrackSize::Length(l) => match l {
                    Length::Percent(_) if definite_h.is_none() => None,
                    _ => Some(
                        l.resolve(style.font_size, definite_h).unwrap_or(0.0).max(0.0),
                    ),
                },
                TrackSize::Fr(_) => None,
                TrackSize::Auto => None,
                // Expanded away before sizing; defensive.
                TrackSize::AutoRepeatLength(_) | TrackSize::AutoRepeatMinMax { .. } => None,
            }
        };
        for r in 0..nrows {
            match row_tracks.get(r).copied().unwrap_or(TrackSize::Auto) {
                TrackSize::Length(_) => {
                    if let Some(v) = row_fixed(r, &row_tracks) {
                        row_h[r] = v;
                    }
                }
                TrackSize::Fr(f) if definite_h.is_some() => row_fr[r] = f,
                _ => {}
            }
        }
        // Measure items (outer heights at final widths), and
        // each item's baseline distance from its top margin
        // edge (for align-items: baseline).
        let mut item_outer_h: Vec<f64> = Vec::with_capacity(items.len());
        let mut item_baseline: Vec<f64> = Vec::with_capacity(items.len());
        for it in &items {
            let (oh, base) = match (&it.node, &it.style) {
                (Some(n), Some(fs)) => {
                    let fixed_h = fs.height.resolve(fs.font_size, definite_h).map(|h| {
                        it.mt + it.mb + it.pad_v + 2.0 * it.border
                            + bb_content(h, it.pad_v + 2.0 * it.border, fs.box_sizing_border)
                                .max(0.0)
                    });
                    let wants_baseline =
                        eff(it.align_self, style.align_items) == AlignItems::Baseline;
                    if let Some(oh) = fixed_h.filter(|_| !wants_baseline) {
                        (oh, oh)
                    } else {
                        let snap = self.abs_snapshot();
                        let mut fs2 = fs.clone();
                        fs2.width = Length::Px(bb_value(it.width, it.pad_h + 2.0 * it.border, fs.box_sizing_border));
                        let probe = self.layout_block(
                            *n,
                            &fs2,
                            content_x,
                            content_w,
                            content_y,
                            false,
                            ambient_floats,
                            definite_h,
                        );
                        self.abs_rollback(&snap);
                        let oh = fixed_h
                            .unwrap_or_else(|| it.mt + probe.rect.height + it.mb);
                        let base = it.mt
                            + probe.baseline.unwrap_or(probe.rect.height);
                        (oh, base.min(oh))
                    }
                }
                _ => {
                    let snap = self.abs_snapshot();
                    let (_, h, rb) = self.layout_inline_run(
                        &it.run,
                        node,
                        style,
                        content_x,
                        it.width,
                        content_y,
                        ambient_floats,
                        definite_h,
                        true,
                        false,
                    );
                    self.abs_rollback(&snap);
                    (h, rb.unwrap_or(h))
                }
            };
            item_outer_h.push(oh);
            item_baseline.push(base);
        }
        let row_is_auto = |r: usize| match row_tracks
            .get(r)
            .copied()
            .unwrap_or(TrackSize::Auto)
        {
            TrackSize::Auto => true,
            TrackSize::Fr(_) => definite_h.is_none(),
            TrackSize::Length(Length::Percent(_)) => definite_h.is_none(),
            TrackSize::Length(_) => false,
            TrackSize::AutoRepeatLength(_) | TrackSize::AutoRepeatMinMax { .. } => true,
        };
        for (idx, it) in items.iter().enumerate() {
            if it.row_span == 1 && row_is_auto(it.row) {
                row_h[it.row] = row_h[it.row].max(item_outer_h[idx]);
            }
        }
        for (idx, it) in items.iter().enumerate() {
            if it.row_span > 1 {
                let have: f64 = row_h[it.row..it.row + it.row_span].iter().sum::<f64>()
                    + gap_row * (it.row_span - 1) as f64;
                if item_outer_h[idx] > have {
                    let add = (item_outer_h[idx] - have) / it.row_span as f64;
                    for r in it.row..it.row + it.row_span {
                        if row_is_auto(r) {
                            row_h[r] += add;
                        }
                    }
                }
            }
        }
        if let Some(dh) = definite_h {
            let used: f64 = row_h.iter().sum::<f64>() + gap_row * (nrows - 1) as f64;
            let fr_total: f64 = row_fr.iter().sum();
            if fr_total > 0.0 {
                let leftover = (dh - used).max(0.0);
                for r in 0..nrows {
                    if row_fr[r] > 0.0 {
                        row_h[r] = leftover * row_fr[r] / fr_total;
                    }
                }
            }
        }
        // Baseline groups: per row, the shared baseline sits
        // at the largest item baseline; auto rows grow to fit
        // the deepest descent below it.
        let mut row_peak_base = vec![0.0f64; nrows];
        let mut row_peak_desc = vec![0.0f64; nrows];
        let mut row_has_baseline = vec![false; nrows];
        for (idx, it) in items.iter().enumerate() {
            if it.row_span == 1
                && eff(it.align_self, style.align_items) == AlignItems::Baseline
            {
                row_has_baseline[it.row] = true;
                row_peak_base[it.row] =
                    row_peak_base[it.row].max(item_baseline[idx]);
                row_peak_desc[it.row] = row_peak_desc[it.row]
                    .max(item_outer_h[idx] - item_baseline[idx]);
            }
        }
        for r in 0..nrows {
            if row_has_baseline[r] && row_is_auto(r) {
                row_h[r] =
                    row_h[r].max(row_peak_base[r] + row_peak_desc[r]);
            }
        }
        let total_rows: f64 = row_h.iter().sum::<f64>() + gap_row * (nrows - 1) as f64;
        let (row_start, row_between) = match definite_h {
            Some(dh) => justify_offsets(style.align_content, dh - total_rows, nrows),
            None => (0.0, 0.0),
        };
        let mut row_y: Vec<f64> = Vec::with_capacity(nrows);
        {
            let mut y = content_y + row_start;
            for &h in &row_h {
                row_y.push(y);
                y += h + gap_row + row_between;
            }
        }

        // ---- final item layout ----
        let mut boxes: Vec<LayoutBox> = Vec::with_capacity(items.len());
        for (idx, it) in items.iter().enumerate() {
            let cw_cell = cell_w(it);
            let ch_cell: f64 = row_h[it.row..it.row + it.row_span].iter().sum::<f64>()
                + gap_row * (it.row_span - 1) as f64;
            let outer_w = it.ml + it.mr + it.pad_h + 2.0 * it.border + it.width;
            let outer_h = item_outer_h[idx];
            let jalign = eff(it.justify_self, style.justify_items);
            let dx = match jalign {
                AlignItems::Center => (cw_cell - outer_w) / 2.0,
                AlignItems::FlexEnd => cw_cell - outer_w,
                _ => 0.0,
            };
            let aalign = eff(it.align_self, style.align_items);
            let dy = match aalign {
                AlignItems::Center => (ch_cell - outer_h) / 2.0,
                AlignItems::FlexEnd => ch_cell - outer_h,
                AlignItems::Baseline if it.row_span == 1 => {
                    row_peak_base[it.row] - item_baseline[idx]
                }
                _ => 0.0,
            };
            let mx = col_x[it.col] + dx;
            let my = row_y[it.row] + dy;
            let mut bx = match (&it.node, &it.style) {
                (Some(n), Some(fs)) => {
                    let mut fs = fs.clone();
                    fs.width = Length::Px(bb_value(it.width, it.pad_h + 2.0 * it.border, fs.box_sizing_border));
                    self.layout_block(
                        *n,
                        &fs,
                        mx,
                        content_w,
                        my + it.mt,
                        false,
                        ambient_floats,
                        definite_h,
                    )
                }
                _ => {
                    let (children, h, _) = self.layout_inline_run(
                        &it.run,
                        node,
                        style,
                        mx + it.ml,
                        it.width,
                        my + it.mt,
                        ambient_floats,
                        definite_h,
                        true,
                        false,
                    );
                    LayoutBox {
                        node,
                        kind: BoxKind::Block,
                        rect: Rect {
                            x: mx + it.ml,
                            y: my + it.mt,
                            width: it.width,
                            height: h,
                        },
                        margin: [it.mt, it.mr, it.mb, it.ml],
                        padding: [0.0; 4],
                        border_width: 0.0,
                        suppress_edges: 0,
                        hidden: false,
                        baseline: None,
                        clip: false,
                        opacity: 1.0,
                        visual_offset: (0.0, 0.0),
                        text_decoration: 0,
                        deco_thickness: 0.0,
                        deco_offset: 0.0,
                        deco_style: 0,
                        text_shadow: Default::default(),
                        box_shadow: Default::default(),
                        image: None,
                        font_weight: 400,
                        font_italic: false,
                        background_image: None,
                        image_fit: 0,
                        column_rule_width: 0.0,
                        column_rule_color: Color::BLACK,
                        multi_geometry: (0, 0.0, 0.0),
                        transform_scale: (1.0, 1.0),
                        transform_rotate: 0.0,
                        background_gradient: None,
                        background_fit: 0,
                        background_pos: (Length::Percent(0.0), Length::Percent(0.0)),
                        border_radius: Length::Px(0.0),
                        outline_width: 0.0,
                        outline_offset: 0.0,
                        outline_color: None,
                        link: None,
                        border_color: Color::BLACK,
                        background: None,
                        color: style.color,
                        font_size: style.font_size,
                        text: None,
                        children,
                    }
                }
            };
            if aalign == AlignItems::Stretch && it.height_auto {
                bx.rect.height = (ch_cell - it.mt - it.mb).max(0.0);
            }
            boxes.push(bx);
        }
        let auto_h = total_rows
            + if nrows > 1 {
                row_between * (nrows - 1) as f64
            } else {
                0.0
            };
        (boxes, auto_h)
    }

    fn run_is_whitespace_only(&self, run: &[NodeId]) -> bool {
        run.iter().all(|&id| match &self.doc.node(id).kind {
            NodeKind::Text(text) => text.chars().all(is_collapsible_space),
            _ => false,
        })
    }


    /// Multi-column layout (subset): balanced columns
    /// (or sequential fill at a definite height). Children
    /// are laid out once at the column width, then each
    /// line fragment / block box is shifted into its
    /// column. Returns None (caller falls back) for
    /// floated/out-of-flow children, ambient floats, or a
    /// single column. Boxes crossing a column boundary
    /// move by their center (`break-inside` unmodeled).
    #[allow(clippy::too_many_arguments)]
    fn layout_multicol_geom(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        content_x: f64,
        content_y: f64,
        content_w: f64,
        collapse_top: bool,
        collapse_bottom: bool,
        bfc: bool,
        ambient_floats: &[FloatRect],
        definite_h: Option<f64>,
    ) -> Option<(Vec<LayoutBox>, f64, (u16, f64, f64))> {
        if style.column_count == 0 && matches!(style.column_width, Length::Auto) {
            return None;
        }
        if !ambient_floats.is_empty() {
            return None;
        }
        // Floated/out-of-flow direct children keep the
        // single-column fallback (their placement inside
        // columns is not modeled); everything else —
        // inline runs and block boxes — flows through
        // columns, whole boxes moving by their center.
        for child in self.doc.node(node).children.clone() {
            if self.doc.element_name(child).is_none() {
                continue;
            }
            let cs = self.style_of(child, style);
            if cs.float != FloatSide::None
                || matches!(cs.position, Position::Absolute | Position::Fixed)
            {
                return None;
            }
        }
        let font = style.font_size;
        let gap = match style.column_gap {
            Length::Auto => font,
            other => other.resolve(font, Some(content_w)).unwrap_or(font),
        }
        .max(0.0);
        let by_width = match style.column_width {
            Length::Auto => None,
            other => {
                let w = other.resolve(font, Some(content_w)).unwrap_or(0.0);
                if w <= 0.0 {
                    return None;
                }
                Some(((content_w + gap) / (w + gap)).floor().max(1.0) as usize)
            }
        };
        let n = match (style.column_count, by_width) {
            (0, Some(w)) => w,
            (c, None) => c as usize,
            (c, Some(w)) => (c as usize).min(w).max(1),
        };
        if n < 2 {
            return None;
        }
        let col_w = (content_w - gap * (n - 1) as f64) / n as f64;
        if col_w < 1.0 {
            return None;
        }
        // Nodes with break-inside: avoid (whole subtree walk
        // carrying computed styles for the cascade).
        let mut avoid_nodes: std::collections::HashSet<NodeId> =
            std::collections::HashSet::new();
        {
            let mut stack: Vec<(NodeId, ComputedStyle)> =
                vec![(node, style.clone())];
            while let Some((n, pst)) = stack.pop() {
                for child in self.doc.node(n).children.clone() {
                    if self.doc.element_name(child).is_none() {
                        continue;
                    }
                    let cs = self.style_of(child, &pst);
                    if cs.break_inside_avoid {
                        avoid_nodes.insert(child);
                    }
                    stack.push((child, cs));
                }
            }
        }
        // Partition children into column-flow segments split
        // by `column-span: all` spanners. A definite container
        // height with spanners keeps the single-column
        // fallback (not modeled).
        enum Seg {
            Cols(Vec<NodeId>),
            Span(NodeId),
        }
        let mut segs: Vec<Seg> = vec![Seg::Cols(Vec::new())];
        let mut has_spanner = false;
        for child in self.doc.node(node).children.clone() {
            let spanner = match self.doc.node(child).kind.clone() {
                NodeKind::Element { .. } => {
                    let cs = self.style_of(child, style);
                    cs.column_span_all
                        && !matches!(
                            cs.display,
                            Display::None
                                | Display::Inline
                                | Display::InlineBlock
                                | Display::InlineFlex
                        )
                }
                _ => false,
            };
            if spanner {
                has_spanner = true;
                segs.push(Seg::Span(child));
                segs.push(Seg::Cols(Vec::new()));
            } else if let Some(Seg::Cols(kids)) = segs.last_mut() {
                kids.push(child);
            }
        }
        if has_spanner && definite_h.is_some() {
            return None;
        }
        if has_spanner {
            // Each segment balances independently (starting
            // below the previous segment/spanner); spanners
            // lay out at the full content width. Margins at
            // segment boundaries do not collapse (subset).
            let mut boxes: Vec<LayoutBox> = Vec::new();
            let mut seg_top = content_y;
            let mut first_seg = true;
            for seg in &segs {
                match seg {
                    Seg::Cols(kids) => {
                        if kids.is_empty() {
                            continue;
                        }
                        let (mut seg_boxes, seg_h, _) = self.layout_children_kids(
                            node,
                            style,
                            content_x,
                            seg_top,
                            col_w,
                            collapse_top && first_seg,
                            false,
                            bfc,
                            ambient_floats,
                            None,
                            kids.clone(),
                        );
                        first_seg = false;
                        if seg_boxes.is_empty() || seg_h <= 0.0 {
                            boxes.append(&mut seg_boxes);
                            continue;
                        }
                        let col_h = (seg_h / n as f64).ceil().max(1.0);
                        let mut cur_col = 0usize;
                        let mut bottoms: Vec<f64> = Vec::new();
                        for b in &mut seg_boxes {
                            place(b, seg_top, col_h, col_w, gap, &mut cur_col, &mut bottoms, &avoid_nodes);
                        }
                        let used = bottoms.iter().copied().fold(0.0f64, f64::max);
                        boxes.append(&mut seg_boxes);
                        seg_top += used;
                    }
                    Seg::Span(kid) => {
                        let (mut span_boxes, span_h, _) = self.layout_children_kids(
                            node,
                            style,
                            content_x,
                            seg_top,
                            content_w,
                            false,
                            false,
                            bfc,
                            ambient_floats,
                            None,
                            vec![*kid],
                        );
                        first_seg = false;
                        boxes.append(&mut span_boxes);
                        seg_top += span_h;
                    }
                }
            }
            return Some((boxes, seg_top - content_y, (n as u16, col_w, gap)));
        }
        let (mut boxes, total_h, _) = self.layout_children(
            node,
            style,
            content_x,
            content_y,
            col_w,
            collapse_top,
            collapse_bottom,
            bfc,
            ambient_floats,
            definite_h,
        );
        if boxes.is_empty() || total_h <= 0.0 {
            return Some((boxes, total_h, (n as u16, col_w, gap)));
        }
        let col_h = match definite_h {
            Some(h) if h > 0.0 => h,
            _ => (total_h / n as f64).ceil(),
        };
        if col_h <= 0.0 {
            return Some((boxes, total_h, (n as u16, col_w, gap)));
        }
        // Shift each inline fragment into its column;
        // Inline owner boxes keep a union rect afterwards.
        fn place(
            b: &mut LayoutBox,
            content_y: f64,
            col_h: f64,
            col_w: f64,
            gap: f64,
            cur_col: &mut usize,
            bottoms: &mut Vec<f64>,
            avoid: &std::collections::HashSet<NodeId>,
        ) {
            if b.kind == BoxKind::Inline {
                for c in &mut b.children {
                    place(c, content_y, col_h, col_w, gap, cur_col, bottoms, avoid);
                }
                if !b.children.is_empty() {
                    let (mut x0, mut y0) = (f64::INFINITY, f64::INFINITY);
                    let (mut x1, mut y1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
                    for c in &b.children {
                        x0 = x0.min(c.rect.x);
                        y0 = y0.min(c.rect.y);
                        x1 = x1.max(c.rect.right());
                        y1 = y1.max(c.rect.bottom());
                    }
                    b.rect = Rect { x: x0, y: y0, width: x1 - x0, height: y1 - y0 };
                }
                return;
            }
            // Avoid boxes key on their top edge so a box that
            // starts in a column stays whole in it (possibly
            // overflowing the column bottom); others key on
            // their center.
            let key_y = if avoid.contains(&b.node) {
                b.rect.y
            } else {
                b.rect.y + b.rect.height / 2.0
            };
            let center_rel = (key_y - content_y).max(0.0);
            let mut col = (center_rel / col_h).floor() as usize;
            if col < *cur_col {
                col = *cur_col;
            }
            *cur_col = col;
            shift_subtree(b, col as f64 * (col_w + gap), -(col as f64 * col_h));
            while bottoms.len() <= col {
                bottoms.push(0.0);
            }
            let used = b.rect.bottom() - content_y - col as f64 * col_h;
            if used > bottoms[col] {
                bottoms[col] = used;
            }
        }
        let mut cur_col = 0usize;
        let mut bottoms: Vec<f64> = Vec::new();
        for b in &mut boxes {
            place(b, content_y, col_h, col_w, gap, &mut cur_col, &mut bottoms, &avoid_nodes);
        }
        let used_h = bottoms.iter().copied().fold(0.0f64, f64::max);
        Some((boxes, used_h, (n as u16, col_w, gap)))
    }

    fn layout_children(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        content_x: f64,
        content_top: f64,
        content_w: f64,
        collapse_top: bool,
        collapse_bottom: bool,
        include_floats: bool,
        ambient_floats: &[FloatRect],
        cb_height: Option<f64>,
    ) -> (Vec<LayoutBox>, f64, Option<f64>) {
        let child_ids: Vec<NodeId> = self.doc.node(node).children.clone();
        self.layout_children_kids(
            node,
            style,
            content_x,
            content_top,
            content_w,
            collapse_top,
            collapse_bottom,
            include_floats,
            ambient_floats,
            cb_height,
            child_ids,
        )
    }

    fn layout_children_kids(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        content_x: f64,
        content_top: f64,
        content_w: f64,
        collapse_top: bool,
        collapse_bottom: bool,
        include_floats: bool,
        ambient_floats: &[FloatRect],
        cb_height: Option<f64>,
        child_ids: Vec<NodeId>,
    ) -> (Vec<LayoutBox>, f64, Option<f64>) {
        let mut boxes: Vec<LayoutBox> = Vec::new();
        // Counter scope: values visible entering these
        // children are restored when they finish, so a reset
        // inside does not leak to the parent's siblings.
        let counter_snapshot = self.counters.borrow().clone();
        let mut cursor = content_top;
        // Baseline of the last in-flow line box, offset from
        // content_top (propagated for inline-block alignment).
        let mut last_baseline: Option<f64> = None;
        // Effective bottom margin of the previous in-flow block
        // sibling (already collapsed through its own descendants).
        let mut prev_bottom = 0.0f64;
        let mut first = true;
        let mut run: Vec<NodeId> = Vec::new();
        // Floats already placed by ancestors in this BFC shorten
        // line boxes here too; own floats are appended after them.
        let mut floats: Vec<FloatRect> = ambient_floats.to_vec();
        let own_start = floats.len();

        macro_rules! flush_run {
            ($last:expr) => {
                if !run.is_empty() && !self.run_is_whitespace_only(&run) {
                    cursor += prev_bottom;
                    prev_bottom = 0.0;
                    let run_top = cursor;
                    let (mut inline_boxes, h, rb) = self.layout_inline_run(
                        &run,
                        node,
                        style,
                        content_x,
                        content_w,
                        cursor,
                        &floats,
                        cb_height,
                        first,
                        $last,
                    );
                    last_baseline = rb.map(|b| (run_top - content_top) + b);
                    cursor += h;
                    boxes.append(&mut inline_boxes);
                    first = false;
                }
                run.clear();
            };
        }

        // A closed <details> renders only its first <summary>
        // child; everything else is skipped.
        let details_closed = self.doc.element_name(node) == Some("details")
            && self.doc.get_attribute(node, "open").is_none();
        let visible_summary: Option<NodeId> = if details_closed {
            child_ids.iter().copied().find(|&c| {
                self.doc.element_name(c) == Some("summary")
            })
        } else {
            None
        };
        for child in child_ids {
            if details_closed && Some(child) != visible_summary {
                continue;
            }
            match self.doc.node(child).kind.clone() {
                NodeKind::Text(_) => run.push(child),
                NodeKind::Element { .. } => {
                    let cs = self.style_of(child, style);
                    if cs.display == Display::None {
                        continue;
                    }
                    let floated = cs.float != FloatSide::None
                        && !matches!(
                            cs.position,
                            Position::Absolute | Position::Fixed
                        );
                    if floated {
                        flush_run!(false);
                        self.layout_float(
                            child,
                            &cs,
                            content_x,
                            content_w,
                            cursor + prev_bottom,
                            &mut boxes,
                            &mut floats,
                            cb_height,
                        );
                        continue;
                    }
                    if matches!(cs.position, Position::Absolute | Position::Fixed) {
                        // Out of flow: collected for placement by
                        // the nearest positioned ancestor (or the
                        // initial containing block).
                        flush_run!(false);
                        self.abs_register(child, &cs);
                        continue;
                    }
                    match cs.display {
                        Display::Inline | Display::InlineBlock | Display::InlineFlex => {
                            run.push(child)
                        }
                        Display::Block
                        | Display::Flex
                        | Display::Grid
                        | Display::Table
                        | Display::TableRow
                        | Display::TableRowGroup
                        | Display::TableCell => {
                            flush_run!(false);
                            let eff_mt = self.eff_top_margin(child, &cs, content_w, cb_height);
                            let cleared = cs.clear != ClearSide::None;
                            let gap = if first && collapse_top && !cleared {
                                // Margins collapse with the parent's:
                                // border tops coincide.
                                0.0
                            } else {
                                collapse_margins(prev_bottom, eff_mt)
                            };
                            let mut child_top = cursor + gap;
                            if cleared {
                                // Clearance: the top margin edge must
                                // fall below the cleared floats.
                                let floor = floats
                                    .iter()
                                    .filter(|f| match cs.clear {
                                        ClearSide::Left => f.left,
                                        ClearSide::Right => !f.left,
                                        ClearSide::Both => true,
                                        ClearSide::None => false,
                                    })
                                    .map(|f| f.y1)
                                    .fold(f64::NEG_INFINITY, f64::max);
                                if floor.is_finite() {
                                    child_top = child_top.max(floor + eff_mt);
                                }
                            }
                            let b = self.layout_block(
                                child,
                                &cs,
                                content_x,
                                content_w,
                                child_top,
                                false,
                                &floats,
                                cb_height,
                            );
                            cursor = child_top + b.rect.height;
                            last_baseline =
                                b.baseline.map(|bb| (b.rect.y - content_top) + bb);
                            prev_bottom =
                                self.eff_bottom_margin(child, &cs, content_w, cb_height);
                            first = false;
                            boxes.push(b);
                        }
                        Display::None => unreachable!(),
                    }
                }
                _ => {}
            }
        }
        flush_run!(true);
        if first && boxes.is_empty() {
            // No in-flow content was laid out, but the
            // container may still generate ::before/::after
            // content boxes.
            let run_top = cursor + prev_bottom;
            let (mut inline_boxes, h, rb) = self.layout_inline_run(
                &[],
                node,
                style,
                content_x,
                content_w,
                run_top,
                &floats,
                cb_height,
                true,
                true,
            );
            if !inline_boxes.is_empty() {
                last_baseline = rb.map(|b| (run_top - content_top) + b);
                cursor = run_top + h;
                boxes.append(&mut inline_boxes);
            }
        }
        let mut content_h = cursor - content_top
            + if collapse_bottom { 0.0 } else { prev_bottom };
        if include_floats {
            // A BFC's height grows to contain its own floats
            // (ambient ones belong to an ancestor's BFC).
            for f in &floats[own_start..] {
                content_h = content_h.max(f.y1 - content_top);
            }
        }
        *self.counters.borrow_mut() = counter_snapshot;
        (boxes, content_h, last_baseline)
    }

    /// Lays out a floated box: shrink-to-fit width (when auto),
    /// placed against the containing block edge at the current
    /// vertical position, stacking beside earlier floats on the
    /// same side and dropping below them when it does not fit.
    /// Pushes the box and registers its margin rect.
    #[allow(clippy::too_many_arguments)]
    fn layout_float(
        &self,
        node: NodeId,
        style: &ComputedStyle,
        content_x: f64,
        content_w: f64,
        base_y: f64,
        boxes: &mut Vec<LayoutBox>,
        floats: &mut Vec<FloatRect>,
        cb_height: Option<f64>,
    ) {
        // Floats placed before this one (ancestors' ambient floats
        // included) constrain placement; this float is appended
        // to the list at the end.
        let existing_len = floats.len();
        let font = style.font_size;
        let mut fs = style.clone();
        // Auto side margins compute to 0 on floats.
        if fs.margin[1] == Length::Auto {
            fs.margin[1] = Length::Px(0.0);
        }
        if fs.margin[3] == Length::Auto {
            fs.margin[3] = Length::Px(0.0);
        }
        if fs.width == Length::Auto {
            let pref = self.preferred_width(node, &fs, content_w);
            let pad = resolve_edges(fs.padding, font, Some(content_w));
            let extras = pad[1] + pad[3] + 2.0 * fs.border_width;
            let ml = fs.margin[3].resolve(font, Some(content_w)).unwrap_or(0.0);
            let mr = fs.margin[1].resolve(font, Some(content_w)).unwrap_or(0.0);
            // Shrink-to-fit caps at the width available beside
            // earlier floats at this float's top (after
            // clearance), so a float narrows to fit instead of
            // dropping below its neighbor when possible.
            let mut y_top = base_y;
            if fs.clear != ClearSide::None {
                let applies = |f: &FloatRect| match fs.clear {
                    ClearSide::Left => f.left,
                    ClearSide::Right => !f.left,
                    ClearSide::Both => true,
                    ClearSide::None => false,
                };
                for f in floats[..existing_len].iter().filter(|f| applies(f)) {
                    y_top = y_top.max(f.y1);
                }
            }
            let (mut l_inset, mut r_inset) = (0.0f64, 0.0f64);
            for f in &floats[..existing_len] {
                if f.y0 <= y_top && y_top < f.y1 {
                    if f.left {
                        l_inset = l_inset.max(f.x1 - content_x);
                    } else {
                        r_inset = r_inset.max(content_x + content_w - f.x0);
                    }
                }
            }
            let avail_top = (content_w - l_inset - r_inset).max(0.0);
            let shrink = (pref - extras - ml - mr).clamp(0.0, avail_top);
            fs.width = Length::Px(bb_value(shrink, extras, fs.box_sizing_border));
        }
        let mt = fs.margin[0].resolve(font, Some(content_w)).unwrap_or(0.0);
        let mb = fs.margin[2].resolve(font, Some(content_w)).unwrap_or(0.0);
        let ml = fs.margin[3].resolve(font, Some(content_w)).unwrap_or(0.0);
        let mr = fs.margin[1].resolve(font, Some(content_w)).unwrap_or(0.0);
        let left_side = fs.float == FloatSide::Left;

        // A probe pass measures the margin-box height (width is
        // independent of position in this engine). If the probe
        // is discarded, its abs registrations roll back too.
        let snap = self.abs_snapshot();
        let probe =
            self.layout_block(node, &fs, content_x, content_w, base_y + mt, false, &floats[..existing_len], cb_height);
        let mb_h = mt + probe.rect.height + mb;
        let mb_w = ml + probe.rect.width + mr;

        let mut y_edge = base_y;
        if fs.clear != ClearSide::None {
            let applies = |f: &FloatRect| match fs.clear {
                ClearSide::Left => f.left,
                ClearSide::Right => !f.left,
                ClearSide::Both => true,
                ClearSide::None => false,
            };
            for f in floats[..existing_len].iter().filter(|f| applies(f)) {
                y_edge = y_edge.max(f.y1);
            }
        }
        let (x_edge, border_top) = loop {
            let y0 = y_edge;
            let y1 = y_edge + mb_h;
            let (mut l_inset, mut r_inset) = (0.0f64, 0.0f64);
            for f in &floats[..existing_len] {
                if f.y0 < y1 && y0 < f.y1 {
                    if f.left {
                        l_inset = l_inset.max(f.x1 - content_x);
                    } else {
                        r_inset = r_inset.max(content_x + content_w - f.x0);
                    }
                }
            }
            let avail = content_w - l_inset - r_inset;
            if mb_w <= avail + 1e-9 {
                let xe = if left_side {
                    content_x + l_inset
                } else {
                    content_x + content_w - r_inset - mb_w
                };
                break (xe, y_edge + mt);
            }
            // Drop below the nearest conflicting float bottom.
            let next = floats[..existing_len]
                .iter()
                .filter(|f| f.y0 < y1 && y0 < f.y1 && f.y1 > y_edge + 1e-9)
                .map(|f| f.y1)
                .fold(f64::INFINITY, f64::min);
            if !next.is_finite() {
                // Wider than the container: place it anyway.
                let xe = if left_side {
                    content_x + l_inset
                } else {
                    content_x + content_w - r_inset - mb_w
                };
                break (xe, y_edge + mt);
            }
            y_edge = next;
        };

        // The probe was laid out at the containing block's left
        // edge; re-lay at the final position unless it already
        // sits there. (layout_block derives x from cb_x + ml, so
        // cb_x = x_edge puts the margin-left edge at x_edge.)
        let placed = if (x_edge - content_x).abs() < 1e-9
            && (border_top - (base_y + mt)).abs() < 1e-9
        {
            probe
        } else {
            self.abs_rollback(&snap);
            self.layout_block(node, &fs, x_edge, content_w, border_top, false, &floats[..existing_len], cb_height)
        };
        floats.push(FloatRect {
            left: left_side,
            x0: x_edge,
            y0: y_edge,
            x1: x_edge + mb_w,
            y1: y_edge + mb_h,
        });
        boxes.push(placed);
    }

    fn layout_inline_run(
        &self,
        items: &[NodeId],
        container_node: NodeId,
        parent_style: &ComputedStyle,
        x: f64,
        width: f64,
        top: f64,
        floats: &[FloatRect],
        cb_height: Option<f64>,
        indent_first: bool,
        last_run: bool,
    ) -> (Vec<LayoutBox>, f64, Option<f64>) {
        let mut atoms: Vec<Atom> = Vec::new();
        let mut pending_space = false;
        if indent_first {
            // The container's ::before content starts its
            // first run.
            self.pseudo_content_atoms(
                container_node,
                parent_style,
                PseudoElt::Before,
                Some(container_node),
                &mut atoms,
                &mut pending_space,
                &None,
            );
        }
        for &item in items {
            self.flatten(
                item,
                parent_style,
                None,
                width,
                cb_height,
                &mut atoms,
                &mut pending_space,
                &None,
            );
        }
        // Horizontal bounds of a line whose band starts at `ty`
        // with estimated height `th`, narrowed by overlapping
        // floats.
        let bounds = |ty: f64, th: f64| -> (f64, f64) {
            let (mut l, mut r) = (x, x + width);
            for f in floats {
                if f.y0 < ty + th && ty < f.y1 {
                    if f.left {
                        l = l.max(f.x1);
                    } else {
                        r = r.min(f.x0);
                    }
                }
            }
            (l, (r - l).max(0.0))
        };
        if last_run {
            // The container's ::after content ends its last
            // run.
            self.pseudo_content_atoms(
                container_node,
                parent_style,
                PseudoElt::After,
                Some(container_node),
                &mut atoms,
                &mut pending_space,
                &None,
            );
        }
        // overflow-wrap: break-word / word-break: break-all:
        // pre-split words wider than the container into
        // chunks that fit whole lines (splitting mid-line to
        // fill the remainder is not modeled). nowrap/pre
        // never break.
        let no_wrap_pre = matches!(
            parent_style.white_space,
            WhiteSpace::Pre | WhiteSpace::NoWrap
        );
        if parent_style.breaks_long_words() && !no_wrap_pre && width > 0.0 {
            let mut split: Vec<Atom> = Vec::with_capacity(atoms.len());
            for atom in atoms {
                match atom {
                    Atom::Word {
                        text,
                        width: ww,
                        font_size,
                        line_height,
                        color,
                        owner,
                        valign,
                        hidden,
                        link,
                        text_decoration,
                        deco_thickness,
                        deco_offset,
                        deco_style,
                        text_shadow,
                        font_weight,
                        font_italic,
                    } if ww > width => {
                        let n = text.chars().count();
                        let per = ww / n.max(1) as f64;
                        let take = ((width / per).floor() as usize).max(1);
                        let mk = |chunk: &str| Atom::Word {
                            width: chunk.chars().count() as f64 * per,
                            text: chunk.to_string(),
                            font_size,
                            line_height,
                            color,
                            owner,
                            valign,
                            hidden,
                            link: link.clone(),
                            text_decoration,
                            deco_thickness,
                            deco_offset,
                            deco_style,
                            text_shadow: text_shadow.clone(),
                            font_weight,
                            font_italic,
                        };
                        let mut rest = text.as_str();
                        while rest.chars().count() > take {
                            let cut = rest
                                .char_indices()
                                .nth(take)
                                .map(|(i, _)| i)
                                .unwrap_or(rest.len());
                            let (chunk, r) = rest.split_at(cut);
                            split.push(mk(chunk));
                            rest = r;
                        }
                        split.push(mk(rest));
                    }
                    other => split.push(other),
                }
            }
            atoms = split;
        }
        let container_lh = parent_style.line_height_px();
        let no_wrap = matches!(
            parent_style.white_space,
            WhiteSpace::Pre | WhiteSpace::NoWrap
        );
        // text-align: (start offset, extra width to distribute
        // over the line's gaps) for a completed line spanning
        // [lx, lx + lw]. The last line of a paragraph (forced
        // break or end of the run) is never justified.
        let align_params =
            |line: &[(Atom, f64)], lx: f64, lw: f64, last: bool| -> (f64, f64) {
                if line.is_empty() {
                    return (0.0, 0.0);
                }
                let content_end = line
                    .iter()
                    .map(|(a, x)| x + a.width())
                    .fold(0.0f64, f64::max);
                let leftover = (lx + lw - content_end).max(0.0);
                let align = match parent_style.text_align {
                    TextAlign::Start => {
                        if parent_style.direction_rtl {
                            TextAlign::Right
                        } else {
                            TextAlign::Left
                        }
                    }
                    TextAlign::End => {
                        if parent_style.direction_rtl {
                            TextAlign::Left
                        } else {
                            TextAlign::Right
                        }
                    }
                    other => other,
                };
                match align {
                    TextAlign::Right => (leftover, 0.0),
                    TextAlign::Center => (leftover / 2.0, 0.0),
                    TextAlign::Justify if !last => (0.0, leftover),
                    _ => (0.0, 0.0),
                }
            };
        let mut boxes: Vec<LayoutBox> = Vec::new();
        let mut line: Vec<(Atom, f64)> = Vec::new();
        let mut line_top = top;
        // Baseline of the last emitted line, offset from `top`.
        let mut last_base: Option<f64> = None;
        let (mut lx, mut lw) = bounds(line_top, container_lh);
        if indent_first {
            // text-indent: shift the first line box (a
            // negative indent shifts it left), shrinking the
            // width available to it by the same amount.
            let ind = parent_style
                .text_indent
                .resolve(parent_style.font_size, Some(width))
                .unwrap_or(0.0);
            if ind != 0.0 {
                if parent_style.direction_rtl {
                    // Indent from the right edge.
                    lw = (lw - ind).max(0.0);
                } else {
                    lx += ind;
                    lw = (lw - ind).max(0.0);
                }
            }
        }
        let mut pen = lx;
        let clamp = parent_style.line_clamp;
        let mut lines_done = 0usize;
        let mut stopped = false;
        let mut atom_iter = atoms.into_iter().peekable();
        while let Some(atom) = atom_iter.next() {
            match atom {
                Atom::Break { line_height: blh } => {
                    let last_allowed = clamp.map_or(false, |c| lines_done + 1 >= c);
                    if last_allowed && atom_iter.peek().is_some() {
                        ellipsize_line(&mut line, lx, lw, parent_style, container_node, true);
                    }
                    let (off, extra) = align_params(&line, lx, lw, true);
                    let lt0 = line_top;
                    let ab = emit_line(
                        &line,
                        &mut boxes,
                        &mut line_top,
                        container_lh.max(blh),
                        parent_style.font_size,
                        off,
                        extra,
                        parent_style.direction_rtl,
                        container_node,
                    );
                    if !line.is_empty() {
                        last_base = Some((lt0 - top) + ab);
                    }
                    lines_done += 1;
                    if last_allowed {
                        stopped = true;
                        break;
                    }
                    line.clear();
                    let b = bounds(line_top, container_lh.max(blh));
                    lx = b.0;
                    lw = b.1;
                    pen = lx;
                }
                Atom::Space { width: sw, .. } => {
                    // Advance over the space when the line has
                    // content (consecutive spaces in pre-wrap all
                    // count); leading spaces at a line start drop.
                    if !line.is_empty() && (no_wrap || pen + sw <= lx + lw) {
                        pen += sw;
                    }
                }
                solid @ (Atom::Word { .. } | Atom::Atomic { .. } | Atom::InlineBlock { .. }) => {
                    let aw = solid.width();
                    if !line.is_empty() && !no_wrap && pen + aw > lx + lw {
                        if clamp.map_or(false, |c| lines_done + 1 >= c) {
                            ellipsize_line(
                                &mut line,
                                lx,
                                lw,
                                parent_style,
                                container_node,
                                true,
                            );
                            let (off, extra) = align_params(&line, lx, lw, true);
                            let lt0 = line_top;
                            let ab = emit_line(
                                &line,
                                &mut boxes,
                                &mut line_top,
                                container_lh,
                                parent_style.font_size,
                                off,
                                extra,
                                parent_style.direction_rtl,
                                container_node,
                            );
                            if !line.is_empty() {
                                last_base = Some((lt0 - top) + ab);
                            }
                            stopped = true;
                            break;
                        }
                        let (off, extra) = align_params(&line, lx, lw, false);
                        let lt0 = line_top;
                        let ab = emit_line(
                            &line,
                            &mut boxes,
                            &mut line_top,
                            container_lh,
                            parent_style.font_size,
                            off,
                            extra,
                            parent_style.direction_rtl,
                            container_node,
                        );
                        last_base = Some((lt0 - top) + ab);
                        lines_done += 1;
                        line.clear();
                        let b = bounds(line_top, container_lh);
                        lx = b.0;
                        lw = b.1;
                        pen = lx;
                    }
                    line.push((solid, pen));
                    pen += aw;
                }
            }
        }
        if !stopped {
        // text-overflow: ellipsis — when a nowrap line in an
        // overflow-clipped container overflows, truncate it
        // and append "…" (single-line only, per spec). A
        // line-clamp of 1 under nowrap does the same.
        if no_wrap
            && ((parent_style.overflow_hidden
                && parent_style.text_overflow == TextOverflow::Ellipsis)
                || clamp == Some(1))
        {
            ellipsize_line(&mut line, lx, lw, parent_style, container_node, false);
        }
        let (off, extra) = align_params(&line, lx, lw, true);
        let lt0 = line_top;
        let ab = emit_line(
                            &line,
                            &mut boxes,
                            &mut line_top,
                            container_lh,
                            parent_style.font_size,
                            off,
                            extra,
                            parent_style.direction_rtl,
                            container_node,
                        );
        if !line.is_empty() {
            last_base = Some((lt0 - top) + ab);
        }
        }
        (boxes, line_top - top, last_base)
    }

    fn flatten(
        &self,
        node: NodeId,
        parent_style: &ComputedStyle,
        owner: Option<NodeId>,
        cb_width: f64,
        cb_height: Option<f64>,
        out: &mut Vec<Atom>,
        space_pending: &mut bool,
        link: &Option<String>,
    ) {
        match self.doc.node(node).kind.clone() {
            NodeKind::Text(text) => {
                if parent_style.white_space == WhiteSpace::Pre
                    || parent_style.white_space == WhiteSpace::PreWrap
                {
                    *space_pending = false;
                    for (i, segment) in text.split('\n').enumerate() {
                        if i > 0 {
                            out.push(Atom::Break {
                                line_height: parent_style.line_height_px(),
                            });
                        }
                        let segment = segment.strip_suffix('\r').unwrap_or(segment);
                        if parent_style.white_space == WhiteSpace::Pre {
                            if !segment.is_empty() {
                                out.push(make_word(
                                    segment.to_string(),
                                    parent_style,
                                    owner,
                                    link,
                                ));
                            }
                        } else {
                            // pre-wrap: preserve every space (leading
                            // ones ride inside the first word of the
                            // segment), wrap between words.
                            let mut word = String::new();
                            let mut spaces = 0usize;
                            let mut first = true;
                            for c in segment.chars() {
                                if c == ' ' || c == '\t' {
                                    if !word.is_empty() {
                                        out.push(make_word(
                                            std::mem::take(&mut word),
                                            parent_style,
                                            owner,
link,
                                        ));
                                    }
                                    spaces += 1;
                                } else {
                                    if spaces > 0 {
                                        if first {
                                            word.push_str(&" ".repeat(spaces));
                                        } else {
                                            for _ in 0..spaces {
                                                out.push(Atom::Space {
                                                    width: parent_style.space_width(),
                                                    owner,
                                                    link: link.clone(),
                                                });
                                            }
                                        }
                                        spaces = 0;
                                    }
                                    word.push(c);
                                    first = false;
                                }
                            }
                            if !word.is_empty() {
                                out.push(make_word(word, parent_style, owner, link));
                            } else if spaces > 0 && !first {
                                for _ in 0..spaces {
                                    out.push(Atom::Space {
                                        width: parent_style.space_width(),
                                        owner,
                                        link: link.clone(),
                                    });
                                }
                            }
                        }
                    }
                } else if parent_style.white_space == WhiteSpace::PreLine {
                    *space_pending = false;
                    for (i, segment) in text.split('\n').enumerate() {
                        if i > 0 {
                            out.push(Atom::Break {
                                line_height: parent_style.line_height_px(),
                            });
                        }
                        let segment = segment.strip_suffix('\r').unwrap_or(segment);
                        let mut word = String::new();
                        let mut pending = false;
                        for c in segment.chars() {
                            if is_collapsible_space(c) {
                                if !word.is_empty() {
                                    out.push(make_word(
                                        std::mem::take(&mut word),
                                        parent_style,
                                        owner,
link,
                                    ));
                                }
                                pending = true;
                            } else {
                                if pending && word.is_empty() {
                                    out.push(Atom::Space {
                                        width: parent_style.space_width(),
                                        owner,
                                        link: link.clone(),
                                    });
                                    pending = false;
                                }
                                word.push(c);
                            }
                        }
                        if !word.is_empty() {
                            out.push(make_word(word, parent_style, owner, link));
                        }
                    }
                } else {
                    let mut word = String::new();
                    let mut prev_cjk = false;
                    for c in text.chars() {
                        if is_collapsible_space(c) {
                            if !word.is_empty() {
                                out.push(make_word(
                                    std::mem::take(&mut word),
                                    parent_style,
                                    owner,
link,
                                ));
                            }
                            *space_pending = true;
                            prev_cjk = false;
                        } else {
                            if *space_pending && word.is_empty() {
                                out.push(Atom::Space {
                                    width: parent_style.space_width(),
                                    owner,
                                    link: link.clone(),
                                });
                                *space_pending = false;
                            }
                            // Break opportunities around CJK
                            // runs: flush at CJK boundaries so
                            // the breaker can wrap between any
                            // two ideographs (suppressed by
                            // word-break: keep-all).
                            let cur_cjk = is_cjk(c);
                            if parent_style.word_break != WordBreak::KeepAll
                                && !word.is_empty()
                                && (cur_cjk || prev_cjk)
                            {
                                out.push(make_word(
                                    std::mem::take(&mut word),
                                    parent_style,
                                    owner,
link,
                                ));
                            }
                            word.push(c);
                            prev_cjk = cur_cjk;
                        }
                    }
                    if !word.is_empty() {
                        out.push(make_word(word, parent_style, owner, link));
                    }
                }
            }
            NodeKind::Element { .. } => {
                let st = self.style_of(node, parent_style);
                if st.display == Display::None {
                    return;
                }
                let tag = self.tag_of(node).to_string();
                // Inline-link context: an <a href> stamps its
                // subtree; nested content keeps the nearest
                // enclosing link.
                let my_link: Option<String> = if tag == "a" {
                    self.doc
                        .get_attribute(node, "href")
                        .filter(|h| !h.is_empty())
                        .map(|h| h.to_string())
                } else {
                    link.clone()
                };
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
                            width: parent_style.space_width(),
                            owner,
                            link: link.clone(),
                        });
                        *space_pending = false;
                    }
                    let (w, h) = self.atomic_size(node, &st, cb_width, cb_height);
                    let is_img = tag == "img";
                    out.push(Atom::Atomic {
                        node,
                        width: w,
                        height: h,
                        font_size: st.font_size,
                        color: st.color,
                        owner,
                        valign: st.vertical_align,
                        hidden: st.visibility_hidden,
                        alt: self.atomic_label(node, &tag),
                        image_fit: st.object_fit,
                        border_width: st.border_width,
                        border_color: st.border_color,
                        image: if is_img {
                            self.pick_picture_src(node, w)
                                .or_else(|| self.pick_src(node, w))
                                .or_else(|| {
                                self.doc
                                    .get_attribute(node, "src")
                                    .filter(|a| !a.is_empty())
                                    .map(|a| a.to_string())
                            })
                        } else if tag == "video" {
                            // Video poster frame (the video
                            // itself does not play natively).
                            self.doc
                                .get_attribute(node, "poster")
                                .filter(|a| !a.is_empty())
                                .map(|a| a.to_string())
                        } else {
                            None
                        },
                        font_weight: st.font_weight,
                        font_italic: st.font_italic,
                        gray_bg: is_img && st.background.is_none(),
                        background: st.background,
                        link: link.clone(),
                    });
                    return;
                }
                if matches!(st.display, Display::InlineBlock | Display::InlineFlex) {
                    if *space_pending {
                        out.push(Atom::Space {
                            width: parent_style.space_width(),
                            owner,
                            link: link.clone(),
                        });
                        *space_pending = false;
                    }
                    // Shrink-to-fit: definite width or preferred
                    // width capped by the containing block; auto
                    // margins compute to 0. The subtree is laid
                    // out at a tentative origin and shifted into
                    // its line position at emit time.
                    let mut fs = st.clone();
                    for m in 0..4 {
                        if fs.margin[m] == Length::Auto {
                            fs.margin[m] = Length::Px(0.0);
                        }
                    }
                    if fs.width == Length::Auto {
                        let pref = self.preferred_width(node, &fs, cb_width);
                        let pad = resolve_edges(fs.padding, fs.font_size, Some(cb_width));
                        let extras = pad[1] + pad[3] + 2.0 * fs.border_width;
                        let ml = fs.margin[3].resolve(fs.font_size, Some(cb_width)).unwrap_or(0.0);
                        let mr = fs.margin[1].resolve(fs.font_size, Some(cb_width)).unwrap_or(0.0);
                        let shrink =
                            (pref - extras - ml - mr).clamp(0.0, cb_width.max(0.0));
                        fs.width = Length::Px(bb_value(shrink, extras, fs.box_sizing_border));
                    }
                    let mut bx = self.layout_block(node, &fs, 0.0, cb_width, 0.0, false, &[], cb_height);
                    if let Some(u) = &my_link {
                        stamp_link(&mut bx, u);
                    }
                    let margin = bx.margin;
                    let (w, h) = (
                        bx.rect.width + margin[1] + margin[3],
                        bx.rect.height + margin[0] + margin[2],
                    );
                    // Content baseline (from the margin-box
                    // top) for spec baseline alignment.
                    let baseline = bx.baseline.map(|b| b + margin[0]);
                    out.push(Atom::InlineBlock {
                        width: w,
                        height: h,
                        margin,
                        owner,
                        valign: st.vertical_align,
                        baseline,
                        bx,
                    });
                    return;
                }
                self.pseudo_content_atoms(
                    node,
                    &st,
                    PseudoElt::Before,
                    Some(node),
                    out,
                    space_pending,
                    &my_link,
                );
                let child_ids: Vec<NodeId> = self.doc.node(node).children.clone();
                for child in child_ids {
                    self.flatten(child, &st, Some(node), cb_width, cb_height, out, space_pending, &my_link);
                }
                self.pseudo_content_atoms(
                    node,
                    &st,
                    PseudoElt::After,
                    Some(node),
                    out,
                    space_pending,
                    &my_link,
                );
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
        valign: VerticalAlign,
        hidden: bool,
        link: Option<String>,
        text_decoration: u8,
        deco_thickness: f64,
        deco_offset: f64,
        deco_style: u8,
        text_shadow: std::rc::Rc<[TextShadow]>,
        font_weight: u16,
        font_italic: bool,
    },
    Space {
        width: f64,
        owner: Option<NodeId>,
        link: Option<String>,
    },
    Atomic {
        node: NodeId,
        width: f64,
        height: f64,
        font_size: f64,
        color: Color,
        owner: Option<NodeId>,
        valign: VerticalAlign,
        hidden: bool,
        /// img alt text for the placeholder (shown until
        /// the host decodes `image`).
        alt: Option<String>,
        /// img `src` as written, if any.
        image: Option<String>,
        /// Draw the light-gray placeholder box behind the
        /// alt text (img without a CSS background).
        gray_bg: bool,
        background: Option<Color>,
        link: Option<String>,
        font_weight: u16,
        font_italic: bool,
        border_width: f64,
        border_color: Color,
        image_fit: u8,
    },
    /// A fully laid-out inline-block subtree (laid out at a
    /// tentative origin, shifted into place at emit time).
    /// width/height are margin-box dimensions.
    InlineBlock {
        width: f64,
        height: f64,
        margin: [f64; 4],
        owner: Option<NodeId>,
        valign: VerticalAlign,
        baseline: Option<f64>,
        bx: LayoutBox,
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
            Atom::InlineBlock { width, .. } => *width,
            Atom::Break { .. } => 0.0,
        }
    }

    fn valign(&self) -> VerticalAlign {
        match self {
            Atom::Word { valign, .. } => *valign,
            Atom::Atomic { valign, .. } => *valign,
            Atom::InlineBlock { valign, .. } => *valign,
            _ => VerticalAlign::Baseline,
        }
    }

    fn owner(&self) -> Option<NodeId> {
        match self {
            Atom::Word { owner, .. } => *owner,
            Atom::Space { owner, .. } => *owner,
            Atom::Atomic { owner, .. } => *owner,
            Atom::InlineBlock { owner, .. } => *owner,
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
    container_font: f64,
    start_offset: f64,
    justify_extra: f64,
    rtl: bool,
    container_node: NodeId,
) -> f64 {
    // Vertical alignment (subset): line box height is the
    // space needed above plus below a shared baseline. Atoms
    // with descent-0 metrics: a baseline-aligned atom's
    // baseline sits at its bottom edge. middle centers on a
    // point half an x-height (0.25em) above the baseline;
    // sub/super shift by 0.2em/0.35em; text-top/text-bottom
    // align to the container em box (0.8em above / 0.2em below
    // the baseline); lengths raise by the given offset
    // (percentages of the atom's line height). top/bottom
    // atoms align to the line box edges and grow it when
    // taller than the baseline content.
    fn offsets(
        va: VerticalAlign,
        h: f64,
        font: f64,
        lh: f64,
        cfont: f64,
        baseline_off: Option<f64>,
    ) -> Option<(f64, f64)> {
        match va {
            VerticalAlign::Baseline => Some(match baseline_off {
                // Inline-block: baseline of its last line box.
                Some(b) => (b, h - b),
                None => (h, 0.0),
            }),
            VerticalAlign::Middle => {
                Some((h / 2.0 + 0.25 * font, h / 2.0 - 0.25 * font))
            }
            VerticalAlign::Sub => Some((h - 0.2 * font, 0.2 * font)),
            VerticalAlign::Super => Some((h + 0.35 * font, -0.35 * font)),
            VerticalAlign::TextTop => {
                let a = 0.8 * cfont;
                Some((a, h - a))
            }
            VerticalAlign::TextBottom => {
                let b = 0.2 * cfont;
                Some((h - b, b))
            }
            VerticalAlign::Length(l) => {
                let o = l.resolve(font, Some(lh)).unwrap_or(0.0);
                Some((h + o, -o))
            }
            VerticalAlign::Top | VerticalAlign::Bottom => None,
        }
    }
    let metrics = |atom: &Atom| -> (f64, f64, f64, Option<f64>) {
        // (height, font size, line height, content baseline)
        match atom {
            Atom::Word {
                line_height,
                font_size,
                ..
            } => (*line_height, *font_size, *line_height, None),
            Atom::Atomic {
                height,
                font_size,
                ..
            } => (*height, *font_size, font_size * 1.2, None),
            Atom::InlineBlock {
                height,
                bx,
                baseline,
                ..
            } => (*height, bx.font_size, bx.font_size * 1.2, *baseline),
            _ => (0.0, 0.0, 0.0, None),
        }
    };
    let mut above = container_line_height;
    let mut below = 0.0f64;
    for (atom, _) in line {
        let (h, font, lh, boff) = metrics(atom);
        if let Some((a, b)) = offsets(atom.valign(), h, font, lh, container_font, boff) {
            above = above.max(a.max(0.0));
            below = below.max(b.max(0.0));
        }
    }
    for (atom, _) in line {
        let (h, _, _, _) = metrics(atom);
        match atom.valign() {
            VerticalAlign::Top => {
                let cur = above + below;
                if h > cur {
                    below += h - cur;
                }
            }
            VerticalAlign::Bottom => {
                let cur = above + below;
                if h > cur {
                    above += h - cur;
                }
            }
            _ => {}
        }
    }
    let height = above + below;
    let lt = *line_top;
    let baseline_y = lt + above;
    let atom_top = |atom: &Atom| -> f64 {
        let (h, font, lh, boff) = metrics(atom);
        match offsets(atom.valign(), h, font, lh, container_font, boff) {
            Some((a, _)) => baseline_y - a,
            None => match atom.valign() {
                VerticalAlign::Top => lt,
                _ => lt + height - h,
            },
        }
    };
    // text-align adjustments: shift the whole line by
    // start_offset, and (justify) stretch the gaps between
    // atoms proportionally so the line fills its bounds.
    let adj: Vec<f64> = {
        let mut gaps: Vec<f64> = vec![0.0; line.len()];
        let mut total_gap = 0.0f64;
        for i in 1..line.len() {
            let g = (line[i].1 - (line[i - 1].1 + line[i - 1].0.width())).max(0.0);
            gaps[i] = g;
            total_gap += g;
        }
        let scale = if justify_extra > 0.0 && total_gap > 0.0 {
            justify_extra / total_gap
        } else {
            0.0
        };
        let mut acc = start_offset;
        let mut v: Vec<f64> = Vec::with_capacity(line.len());
        for i in 0..line.len() {
            acc += gaps[i] * scale;
            v.push(line[i].1 + acc);
        }
        if rtl && !v.is_empty() {
            // RTL: reverse the visual order of atoms within
            // the line extent (word-level bidi; each atom's
            // internal text stays in logical order for the
            // host shaper).
            let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = (0..line.len())
                .map(|i| v[i] + line[i].0.width())
                .fold(f64::NEG_INFINITY, f64::max);
            for i in 0..line.len() {
                v[i] = lo + hi - (v[i] + line[i].0.width());
            }
        }
        v
    };
    let mut i = 0;
    while i < line.len() {
        let owner = line[i].0.owner();
        let mut fragments: Vec<LayoutBox> = Vec::new();
        while i < line.len() && line[i].0.owner() == owner {
            let (atom, _) = &line[i];
            let ax = adj[i];
            match atom {
                Atom::Word {
                    text,
                    width,
                    font_size,
                    line_height,
                    color,
                    hidden,
                    link,
                    text_decoration,
                    deco_thickness,
                    deco_offset,
                    deco_style,
                    text_shadow,
                    font_weight,
                    font_italic,
                    ..
                } => {
                    fragments.push(LayoutBox {
                        node: owner.unwrap_or(container_node),
                        kind: BoxKind::Text,
                        rect: Rect {
                            x: ax,
                            y: atom_top(atom),
                            width: *width,
                            height: *line_height,
                        },
                        margin: [0.0; 4],
                        padding: [0.0; 4],
                        border_width: 0.0,
                        suppress_edges: 0,
                        hidden: *hidden,
                        baseline: None,
                        clip: false,
                        opacity: 1.0,
                        visual_offset: (0.0, 0.0),
                        text_decoration: *text_decoration,
                        deco_thickness: *deco_thickness,
                        deco_offset: *deco_offset,
                        deco_style: *deco_style,
                        text_shadow: text_shadow.clone(),
                        font_weight: *font_weight,
                        font_italic: *font_italic,
                        box_shadow: Default::default(),
                        image: None,
                        background_image: None,
                        image_fit: 0,
                        column_rule_width: 0.0,
                        column_rule_color: Color::BLACK,
                        multi_geometry: (0, 0.0, 0.0),
                        transform_scale: (1.0, 1.0),
                        transform_rotate: 0.0,
                        background_gradient: None,
                        background_fit: 0,
                        background_pos: (Length::Percent(0.0), Length::Percent(0.0)),
                        border_radius: Length::Px(0.0),
                        outline_width: 0.0,
                        outline_offset: 0.0,
                        outline_color: None,
                        link: link.clone(),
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
                    hidden,
                    color,
                    alt,
                    image,
                    gray_bg,
                    background,
                    font_size,
                    link,
                    font_weight,
                    font_italic,
                    border_width,
                    border_color,
                    image_fit,
                    ..
                } => {
                    fragments.push(LayoutBox {
                        node: *node,
                        kind: BoxKind::Atomic,
                        rect: Rect {
                            x: ax,
                            y: atom_top(atom),
                            width: *width,
                            height: *ah,
                        },
                        margin: [0.0; 4],
                        padding: [0.0; 4],
                        border_width: *border_width,
                        suppress_edges: 0,
                        hidden: *hidden,
                        baseline: None,
                        clip: false,
                        opacity: 1.0,
                        visual_offset: (0.0, 0.0),
                        text_decoration: 0,
                        deco_thickness: 0.0,
                        deco_offset: 0.0,
                        deco_style: 0,
                        text_shadow: Default::default(),
                        box_shadow: Default::default(),
                        image: image.clone(),
                        image_fit: *image_fit,
                        font_weight: *font_weight,
                        font_italic: *font_italic,
                        column_rule_width: 0.0,
                        column_rule_color: Color::BLACK,
                        multi_geometry: (0, 0.0, 0.0),
                        transform_scale: (1.0, 1.0),
                        transform_rotate: 0.0,
                        background_gradient: None,
                        background_image: None,
                        background_fit: 0,
                        background_pos: (Length::Percent(0.0), Length::Percent(0.0)),
                        border_radius: Length::Px(0.0),
                        outline_width: 0.0,
                        outline_offset: 0.0,
                        outline_color: None,
                        link: link.clone(),
                        border_color: *border_color,
                        background: if *gray_bg {
                            Some(Color {
                                r: 238,
                                g: 238,
                                b: 238,
                                a: 255,
                            })
                        } else {
                            *background
                        },
                        color: *color,
                        font_size: *font_size,
                        text: alt.clone(),
                        children: Vec::new(),
                    });
                }
                Atom::InlineBlock {
                    bx, margin, ..
                } => {
                    let mut b = bx.clone();
                    let dx = ax + margin[3] - b.rect.x;
                    let dy = atom_top(atom) + margin[0] - b.rect.y;
                    shift_subtree(&mut b, dx, dy);
                    fragments.push(b);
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
                    suppress_edges: 0,
                    hidden: false,
                    baseline: None,
                    clip: false,
                    opacity: 1.0,
                    visual_offset: (0.0, 0.0),
                    text_decoration: 0,
                    deco_thickness: 0.0,
                    deco_offset: 0.0,
                    deco_style: 0,
                    text_shadow: Default::default(),
                    box_shadow: Default::default(),
                    image: None,
                    font_weight: 400,
                    font_italic: false,
                    background_image: None,
                    image_fit: 0,
                    column_rule_width: 0.0,
                    column_rule_color: Color::BLACK,
                    multi_geometry: (0, 0.0, 0.0),
                    transform_scale: (1.0, 1.0),
                    transform_rotate: 0.0,
                    background_gradient: None,
                    background_fit: 0,
                    background_pos: (Length::Percent(0.0), Length::Percent(0.0)),
                    border_radius: Length::Px(0.0),
                    outline_width: 0.0,
                    outline_offset: 0.0,
                    outline_color: None,
                    link: None,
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
    above
}

/// Applies `text-transform` to a text run. Capitalize
/// uppercases the first alphanumeric of each word and leaves
/// the rest untouched (it does not lowercase).
fn apply_text_transform(text: &str, tt: TextTransform) -> String {
    match tt {
        TextTransform::None => text.to_string(),
        TextTransform::Uppercase => text.to_uppercase(),
        TextTransform::Lowercase => text.to_lowercase(),
        TextTransform::Capitalize => {
            let mut out = String::with_capacity(text.len());
            let mut word_start = true;
            for c in text.chars() {
                if c.is_alphanumeric() {
                    if word_start {
                        out.extend(c.to_uppercase());
                    } else {
                        out.push(c);
                    }
                    word_start = false;
                } else {
                    out.push(c);
                    word_start = true;
                }
            }
            out
        }
    }
}

/// Truncates a line to fit beside an ellipsis glyph and
/// appends "\u{2026}". With `force`, truncation happens even
/// if the line fits (line-clamp, where more content follows
/// but must be dropped); otherwise only on overflow
/// (text-overflow).
fn ellipsize_line(
    line: &mut Vec<(Atom, f64)>,
    lx: f64,
    lw: f64,
    style: &ComputedStyle,
    owner: NodeId,
    force: bool,
) {
    if line.is_empty() {
        return;
    }
    let ell_w = style.char_width();
    if lw <= ell_w {
        return;
    }
    let total = line
        .iter()
        .map(|(a, x)| x + a.width())
        .fold(0.0f64, f64::max)
        - lx;
    if !force && total <= lw {
        return;
    }
    let avail = lw - ell_w;
    while let Some((atom, ax)) = line.last().map(|(a, x)| (a, *x)) {
        if ax + atom.width() - lx <= avail {
            break;
        }
        match atom {
            Atom::Word { text, width: ww, .. } => {
                let per = ww / text.chars().count().max(1) as f64;
                let keep = (((avail - (ax - lx)) / per).floor().max(0.0)) as usize;
                if keep == 0 {
                    line.pop();
                    continue;
                }
                let new_text: String = text.chars().take(keep).collect();
                if let Some((a, _)) = line.last_mut() {
                    if let Atom::Word { text: t, width: w, .. } = a {
                        *t = new_text;
                        *w = keep as f64 * per;
                    }
                }
                break;
            }
            _ => {
                line.pop();
            }
        }
    }
    while matches!(line.last(), Some((Atom::Space { .. }, _))) {
        line.pop();
    }
    let ex = line.last().map(|(a, x)| x + a.width()).unwrap_or(lx);
    let ell = make_word("\u{2026}".to_string(), style, Some(owner), &None);
    line.push((ell, ex));
}

/// Whether a character offers line-break opportunities on
/// both sides by default (CJK ideographs, kana, hangul
/// syllables/jamo, fullwidth forms).
fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF
        | 0x2E80..=0x303F
        | 0x3040..=0x30FF
        | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF
        | 0xAC00..=0xD7AF
        | 0xF900..=0xFAFF
        | 0xFF00..=0xFF60
        | 0xFFE0..=0xFFE6)
}

fn make_word(
    text: String,
    style: &ComputedStyle,
    owner: Option<NodeId>,
    link: &Option<String>,
) -> Atom {
    let text = apply_text_transform(&text, style.text_transform);
    Atom::Word {
        width: text.chars().count() as f64 * style.char_width(),
        text,
        font_size: style.font_size,
        line_height: style.line_height_px(),
        color: style.color,
        owner,
        valign: style.vertical_align,
        hidden: style.visibility_hidden,
        link: link.clone(),
        text_decoration: style.text_decoration,
        deco_thickness: style
            .deco_thickness
            .resolve(style.font_size, Some(style.font_size))
            .unwrap_or(0.0),
        deco_offset: style
            .deco_offset
            .resolve(style.font_size, Some(style.font_size))
            .unwrap_or(0.0),
        deco_style: style.deco_style,
        text_shadow: style.text_shadow.clone(),
        font_weight: style.font_weight,
        font_italic: style.font_italic,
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

    fn lay_frag(html: &str, viewport: f64, fragment: &str) -> LayoutBox {
        let doc = Document::parse(html);
        layout_document_fragment(&doc, viewport, Some(fragment))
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
        // Parent/child collapse: max(body 8, p 16) = 16 positions
        // both body and the first p (their border tops coincide).
        assert!(close(ps[0].rect.y, 16.0), "p1 y {}", ps[0].rect.y);
        assert!(close(ps[0].rect.height, 19.2), "p1 h {}", ps[0].rect.height);
        // Sibling margins collapse to max(16, 16), not 32.
        assert!(close(ps[1].rect.y, 51.2), "p2 y {}", ps[1].rect.y);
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
    fn hidden_attribute_hides_until_found_renders() {
        let (_doc, root) = lay(
            "<p hidden>secrettext</p><p>showntext</p>",
            800.0,
        );
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        assert!(!texts.contains("secrettext"), "{texts}");
        assert!(texts.contains("showntext"), "{texts}");

        let (doc, root) = lay(
            "<p hidden=\"until-found\">foundme words</p>",
            800.0,
        );
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        assert!(texts.contains("foundme"), "{texts}");
    }

    #[test]
    fn closed_details_shows_only_summary() {
        let (_doc, root) = lay(
            "<details><summary>mysummary</summary><p>bodysecret</p></details>",
            800.0,
        );
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        assert!(texts.contains("mysummary"), "{texts}");
        assert!(!texts.contains("bodysecret"), "{texts}");

        let (_doc, root) = lay(
            "<details open><summary>mysummary</summary><p>bodytext</p></details>",
            800.0,
        );
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        assert!(texts.contains("mysummary"), "{texts}");
        assert!(texts.contains("bodytext"), "{texts}");
    }

    #[test]
    fn closed_dialog_and_hidden_input_not_rendered() {
        let (_doc, root) = lay(
            "<dialog>dialogsecret</dialog><p>afterwords</p>",
            800.0,
        );
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        assert!(!texts.contains("dialogsecret"), "{texts}");
        assert!(texts.contains("afterwords"), "{texts}");

        let (_doc, root) = lay("<dialog open>openwords</dialog>", 800.0);
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        assert!(texts.contains("openwords"), "{texts}");

        let (_doc, root) = lay(
            "<p>before<input type=\"hidden\" value=\"secretval\">after</p>",
            800.0,
        );
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        assert!(!texts.contains("secretval"), "{texts}");
        assert!(texts.contains("before") && texts.contains("after"), "{texts}");
    }

    #[test]
    fn content_visibility_hidden_skips_subtree() {
        let (_doc, root) = lay(
            "<div style=\"content-visibility: hidden\">cvhidden</div><div>visiblewords</div>",
            800.0,
        );
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        assert!(!texts.contains("cvhidden"), "{texts}");
        assert!(texts.contains("visiblewords"), "{texts}");
    }

    #[test]
    fn checkbox_radio_glyphs_and_small_size() {
        let (doc, root) = lay(
            "<p><input type=\"checkbox\" checked>taskdone <input type=\"checkbox\">tasktodo</p>",
            800.0,
        );
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        assert!(texts.contains("\u{2611}"), "{texts}");
        assert!(texts.contains("\u{2610}"), "{texts}");
        let inputs = named(&doc, &root, "input");
        assert_eq!(inputs.len(), 2);
        assert!(inputs[0].rect.width < 20.0, "{}", inputs[0].rect.width);

        let (_doc, root) = lay(
            "<p><input type=\"radio\" checked>yes <input type=\"radio\">no</p>",
            800.0,
        );
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        assert!(texts.contains("\u{25cf}"), "{texts}");
        assert!(texts.contains("\u{25cb}"), "{texts}");
    }

    #[test]
    fn sub_sup_rt_small_ua_styles() {
        let find = |ops: &[PaintOp], needle: &str| -> (f64, f64) {
            ops.iter()
                .find_map(|op| match op {
                    PaintOp::Text {
                        rect,
                        text,
                        font_size,
                        ..
                    } if text.contains(needle) => {
                        Some((rect.y, *font_size))
                    }
                    _ => None,
                })
                .expect("text op")
        };

        let (_doc, root) = lay("<p>base<sup>suptext</sup>tail</p>", 800.0);
        let ops = paint(&root);
        let (base_y, base_fs) = find(&ops, "base");
        let (sup_y, sup_fs) = find(&ops, "suptext");
        assert!(sup_y < base_y, "sup raised: {sup_y} vs {base_y}");
        assert!(sup_fs < base_fs, "sup smaller font");

        let (_doc, root) = lay("<p>base<sub>subtext</sub>tail</p>", 800.0);
        let ops = paint(&root);
        let (base_y, _) = find(&ops, "base");
        let (sub_y, sub_fs) = find(&ops, "subtext");
        assert!(sub_y > base_y, "sub lowered: {sub_y} vs {base_y}");
        assert!(sub_fs < base_fs, "sub smaller font");

        let (_doc, root) = lay(
            "<p><ruby>baseword<rt>noteword</rt></ruby></p>",
            800.0,
        );
        let ops = paint(&root);
        let (_y, base_fs) = find(&ops, "baseword");
        let (_y, rt_fs) = find(&ops, "noteword");
        assert!(rt_fs < base_fs, "rt smaller: {rt_fs} vs {base_fs}");

        let (_doc, root) = lay("<p>normal<small>smalltext</small></p>", 800.0);
        let ops = paint(&root);
        let (_y, base_fs) = find(&ops, "normal");
        let (_y, sm_fs) = find(&ops, "smalltext");
        assert!(sm_fs < base_fs, "small element smaller font");
    }

    #[test]
    fn target_pseudo_matches_fragment() {
        let html = "<style>#sec:target{background-color:#ff0000}</style>            <p id=\"sec\">targetwords</p><p id=\"other\">otherwords</p>";
        let red = |root: &LayoutBox| {
            paint(root)
                .iter()
                .filter(|op| matches!(op, PaintOp::Fill(_, c) if c.r == 255 && c.g == 0 && c.b == 0))
                .count()
        };
        let root = lay_frag(html, 800.0, "sec");
        assert_eq!(red(&root), 1, ":target fill with fragment");
        let root = lay_frag(html, 800.0, "#sec");
        assert_eq!(red(&root), 1, ":target fill with #fragment");
        let root = lay_frag(html, 800.0, "missing");
        assert_eq!(red(&root), 0, "no fill without matching fragment");
        let (_doc, root) = lay(html, 800.0);
        assert_eq!(red(&root), 0, "no fill without any fragment");
    }

    #[test]
    fn grid_template_areas_place_items() {
        let (doc, root) = lay(
            "<div style=\"display:grid;grid-template-columns:100px 100px 100px;             grid-template-areas:'head head head' 'nav main main'\">             <p style=\"grid-area:head\">headwords</p>             <p style=\"grid-area:nav\">navwords</p>             <p style=\"grid-area:main\">mainwords</p></div>",
            800.0,
        );
        let width_of = |needle: &str| -> f64 {
            for b in named(&doc, &root, "p") {
                let mut t = String::new();
                all_texts(b, &mut t);
                if t.contains(needle) {
                    return b.rect.width;
                }
            }
            panic!("no p containing {needle}");
        };
        assert!((width_of("headwords") - 300.0).abs() < 1.0, "head spans 3 cols");
        assert!((width_of("navwords") - 100.0).abs() < 1.0, "nav 1 col");
        assert!((width_of("mainwords") - 200.0).abs() < 1.0, "main spans 2 cols");

        // Areas alone (no template tracks) still position items
        // side by side.
        let (_doc, root) = lay(
            "<div style=\"display:grid;grid-template-areas:'left right'\">             <p style=\"grid-area:right\">rightwords</p>             <p style=\"grid-area:left\">leftwords</p></div>",
            800.0,
        );
        let ops = paint(&root);
        let x_of = |needle: &str| -> f64 {
            ops.iter()
                .find_map(|op| match op {
                    PaintOp::Text { rect, text, .. } if text.contains(needle) => {
                        Some(rect.x)
                    }
                    _ => None,
                })
                .expect("text op")
        };
        assert!(
            x_of("rightwords") > x_of("leftwords") + 10.0,
            "right area placed after left"
        );
    }

    #[test]
    fn css_counters_in_generated_content() {
        let (_doc, root) = lay(
            "<style>body{counter-reset:sec} h2{counter-increment:sec} \
             h2::before{content:counter(sec) '. '}</style>             <h2>Alpha</h2><h2>Beta</h2><h2>Gamma</h2>",
            800.0,
        );
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        let p1 = texts.find("Alpha").expect("Alpha");
        let p2 = texts.find("Beta").expect("Beta");
        let p3 = texts.find("Gamma").expect("Gamma");
        assert!(texts[..p1].contains('1'), "first h2 numbered 1: {texts}");
        assert!(texts[p1..p2].contains('2'), "second h2 numbered 2: {texts}");
        assert!(texts[p2..p3].contains('3'), "third h2 numbered 3: {texts}");

        // Reset offset and negative increments.
        let (_doc, root) = lay(
            "<style>div{counter-reset:n 4} span{display:block;counter-increment:n -2} \
             span::before{content:'[' counter(n) ']'}</style>             <div><span>first</span><span>second</span></div>",
            800.0,
        );
        let mut texts = String::new();
        all_texts(&root, &mut texts);
        assert!(texts.contains("[2]first"), "4-2=2: {texts}");
        assert!(texts.contains("[0]second"), "2-2=0: {texts}");
    }

    #[test]
    fn multicol_spanner_spans_all_columns() {
        let many = "aaaa ".repeat(24);
        let html = format!(
            "<div style=\"width:400px;column-count:2;column-gap:16px\">{}<h2 style=\"column-span:all\">spanwords here</h2>{}</div>",
            many, many
        );
        let (doc, root) = lay(&html, 800.0);
        let h2 = named(&doc, &root, "h2");
        assert_eq!(h2.len(), 1);
        assert!(
            h2[0].rect.width > 380.0,
            "spanner spans full width: {}",
            h2[0].rect.width
        );
        // The spanner sits below the first balanced segment,
        // and post-spanner text flows back in the first column.
        let ops = paint(&root);
        let text_op = |needle: &str| -> (f64, f64) {
            ops.iter()
                .find_map(|op| match op {
                    PaintOp::Text { rect, text, .. } if text.contains(needle) => {
                        Some((rect.x, rect.y))
                    }
                    _ => None,
                })
                .expect("text op")
        };
        let (_first_x, first_y) = text_op("aaaa");
        let (_span_x, span_y) = text_op("spanwords");
        assert!(span_y > first_y + 10.0, "spanner below first segment");
        let after = ops.iter().filter_map(|op| match op {
            PaintOp::Text { rect, text, .. } if text.contains("aaaa") && rect.y > span_y + 5.0 => {
                Some(rect.x)
            }
            _ => None,
        });
        let mut found_col1 = false;
        for x in after {
            if x < 208.0 {
                found_col1 = true;
            }
        }
        assert!(found_col1, "post-spanner text returns to column 1");
    }

    #[test]
    fn multicol_break_inside_avoid_keeps_box_whole() {
        // 12 words at 4/line in a 192px column = 3 lines * 20px
        // = 60px; the 60px avoid box starts at y=60 (center 90
        // would land in column 2 of the 80px columns).
        let words = "aaaa ".repeat(12);
        let html = format!(
            "<div style=\"width:400px;height:80px;column-count:2;column-gap:16px;line-height:20px\">             <p style=\"margin:0\">{}</p>             <div style=\"break-inside:avoid;height:60px;margin:0\">keepwords</div></div>",
            words
        );
        let (_doc, root) = lay(&html, 800.0);
        let ops = paint(&root);
        let y = ops
            .iter()
            .find_map(|op| match op {
                PaintOp::Text { rect, text, .. } if text.contains("keepwords") => {
                    Some(rect.y)
                }
                _ => None,
            })
            .expect("keepwords op");
        assert!(
            y > 55.0 && y < 80.0,
            "avoid box stays in first column at its top (y={y})"
        );

        // Control: without break-inside the same box keys on
        // its center and lands in the second column.
        let html = format!(
            "<div style=\"width:400px;height:80px;column-count:2;column-gap:16px;line-height:20px\">             <p style=\"margin:0\">{}</p>             <div style=\"height:60px;margin:0\">keepwords</div></div>",
            words
        );
        let (_doc, root) = lay(&html, 800.0);
        let ops = paint(&root);
        let y2 = ops
            .iter()
            .find_map(|op| match op {
                PaintOp::Text { rect, text, .. } if text.contains("keepwords") => {
                    Some(rect.y)
                }
                _ => None,
            })
            .expect("keepwords op");
        assert!(y2 < y - 40.0, "control box moved up into column 2 (y={y2} vs {y})");
    }

    #[test]
    fn legend_is_block_level() {
        let (doc, root) = lay(
            "<fieldset><legend>legtext</legend></fieldset>",
            800.0,
        );
        let legends = named(&doc, &root, "legend");
        assert_eq!(legends.len(), 1);
        assert!(
            legends[0].rect.width > 600.0,
            "legend fills the fieldset content width: {}",
            legends[0].rect.width
        );
    }

    #[test]
    fn first_summary_stamps_details_toggle_marker() {
        let count = |html: &str| {
            let (_doc, root) = lay(html, 800.0);
            paint(&root)
                .iter()
                .filter(|op| matches!(op, PaintOp::Link(_, u) if u == "kimia-details"))
                .count()
        };
        assert!(count("<details><summary>mysummary</summary><p>bodywords</p></details>") >= 1);
        assert!(count("<details open><summary>mysummary</summary><p>bodywords</p></details>") >= 1);
        assert_eq!(
            count("<div><summary>orphan</summary></div>"),
            0,
            "summary outside details gets no marker"
        );
        assert_eq!(
            count("<details open><summary>firstone</summary><summary>secondone</summary></details>"),
            1,
            "only the first summary toggles (one text fragment each)"
        );
    }

    #[test]
    fn grid_baseline_alignment() {
        let (_doc, root) = lay(
            "<div style=\"display:grid;grid-template-columns:100px 100px;align-items:baseline\">             <p style=\"font-size:32px\">bigwords</p><p>smallwords</p></div>",
            800.0,
        );
        let ops = paint(&root);
        let y_of = |needle: &str| -> f64 {
            ops.iter()
                .find_map(|op| match op {
                    PaintOp::Text { rect, text, .. } if text.contains(needle) => {
                        Some(rect.y)
                    }
                    _ => None,
                })
                .expect("text op")
        };
        let big_y = y_of("bigwords");
        let small_y = y_of("smallwords");
        assert!(
            small_y > big_y + 5.0,
            "small text drops so baselines coincide: big {big_y}, small {small_y}"
        );
    }

    #[test]
    fn text_decoration_thickness_offset_style() {
        let fills = |html: &str| -> Vec<Rect> {
            let (_doc, root) = lay(html, 800.0);
            paint(&root)
                .into_iter()
                .filter_map(|op| match op {
                    PaintOp::Fill(r, _) => Some(r),
                    _ => None,
                })
                .collect()
        };
        // Thickness longhand drives the underline strip height.
        let thick = fills(
            "<p style=\"text-decoration: underline; text-decoration-thickness: 4px\">words here</p>",
        );
        assert!(
            thick.iter().any(|r| (r.height - 4.0).abs() < 0.01),
            "4px underline: {thick:?}"
        );
        // Shorthand carries the dotted style too.
        let dotted = fills(
            "<p style=\"text-decoration: underline dotted\">words here more words</p>",
        );
        assert!(
            dotted.len() > 3,
            "dotted underline tiles into segments: {}",
            dotted.len()
        );
        // Offset shifts the underline down by the given amount.
        let plain_y = fills("<p style=\"text-decoration: underline\">words</p>")[0].y;
        let offset_y = fills(
            "<p style=\"text-decoration: underline; text-underline-offset: 6px\">words</p>",
        )[0]
            .y;
        assert!(
            (offset_y - plain_y - 6.0).abs() < 0.5,
            "offset moves underline: {plain_y} -> {offset_y}"
        );
    }

    #[test]
    fn background_position_reaches_paint_op() {
        let pos_of = |html: &str| -> (i32, i32) {
            let (_doc, root) = lay(html, 800.0);
            paint(&root)
                .into_iter()
                .find_map(|op| match op {
                    PaintOp::Image(_, _, _, pos) => Some(pos),
                    _ => None,
                })
                .expect("image op")
        };
        // Default position is 0% 0%.
        assert_eq!(
            pos_of("<div style=\"background-image:url(bg.png);width:100px;height:50px\">words</div>"),
            (0, 0)
        );
        // right bottom = 100% 100%.
        assert_eq!(
            pos_of("<div style=\"background-image:url(bg.png);background-position:right bottom;width:100px;height:50px\">words</div>"),
            (10000, 10000)
        );
        // center alone centers both axes.
        assert_eq!(
            pos_of("<div style=\"background-image:url(bg.png);background-position:center;width:100px;height:50px\">words</div>"),
            (5000, 5000)
        );
        // <img> defaults to the CSS 50% 50% object position.
        assert_eq!(
            pos_of("<img src=\"pic.png\" alt=\"x\">"),
            (5000, 5000)
        );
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
        // p1's 40px top margin collapses through div (0) and body
        // (8): collapsed margin 40 places all three border tops at 40.
        assert!(close(ps[0].rect.y, 40.0), "p1 y {}", ps[0].rect.y);
        // p1 bottom margin (16) collapses out of div (height stays
        // 19.2) and with p2's top margin (16): p2.y = 40+19.2+16.
        assert!(close(ps[1].rect.y, 75.2), "p2 y {}", ps[1].rect.y);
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
        // Top margin collapses with body's 8px: max = 21.44.
        assert!(close(h1.font_size, 32.0), "h1 font {}", h1.font_size);
        assert!(close(h1.rect.y, 21.44), "{}", h1.rect.y);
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
            PaintOp::Fill(r, c) if *c == Color { r: 255, g: 0, b: 0, a: 255 } && close(r.width, 10.0)
        )));
        assert!(ops.iter().any(|op| matches!(
            op,
            PaintOp::Text { text, color, .. }
                if text == "hi" && *color == Color { r: 0, g: 0, b: 255, a: 255 }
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
    fn parent_child_margin_collapsing() {
        // Border on the parent separates margins: no collapse.
        let (doc, root) = lay(
            "<div style=\"border: 1px solid black; margin-top: 10px\"><p>x</p></div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        let p = named(&doc, &root, "p")[0];
        // Body mt 8 collapses with div mt 10 -> 10; p sits 16 below
        // the div's content top (10 + 1 border + 16).
        assert!(close(div.rect.y, 10.0), "div y {}", div.rect.y);
        assert!(close(p.rect.y, 27.0), "p y {}", p.rect.y);

        // Padding separates too.
        let (doc, root) = lay(
            "<div style=\"padding-top: 5px; margin-top: 10px\"><p>x</p></div>",
            800.0,
        );
        let p = named(&doc, &root, "p")[0];
        assert!(close(p.rect.y, 31.0), "padded p y {}", p.rect.y);

        // Bottom: last child's margin collapses out of an
        // auto-height parent (parent height excludes it, and it
        // collapses with the following sibling's top margin).
        let (doc, root) = lay(
            "<div><p style=\"margin-bottom: 30px\">x</p></div><p>y</p>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        let ps = named(&doc, &root, "p");
        assert!(close(div.rect.height, 19.2), "div h {}", div.rect.height);
        // Gap after div: collapse(30, 16) = 30 below div bottom (16+19.2).
        assert!(close(ps[1].rect.y, 16.0 + 19.2 + 30.0), "p2 y {}", ps[1].rect.y);

        // Negative margins: mixed signs sum.
        let (doc, root) = lay(
            "<p style=\"margin-bottom: -10px\">a</p><p style=\"margin-top: 25px\">b</p>",
            800.0,
        );
        let ps = named(&doc, &root, "p");
        // p1 at 16 (collapse body 8 / p1 mt 16), gap = 25 + (-10) = 15.
        assert!(close(ps[1].rect.y, 16.0 + 19.2 + 15.0), "neg p2 y {}", ps[1].rect.y);
    }

    fn text_fragments<'a>(b: &'a LayoutBox, out: &mut Vec<&'a LayoutBox>) {
        if b.kind == BoxKind::Text {
            out.push(b);
        }
        for c in &b.children {
            text_fragments(c, out);
        }
    }

    #[test]
    fn float_left_shortens_lines() {
        let (doc, root) = lay(
            "<div style=\"width: 200px\">
               <div style=\"float: left; width: 60px; height: 38.4px\"></div>
               <p>aaaa bbbb cccc dddd eeee ffff</p>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        let float_box = divs[1];
        assert!(close(float_box.rect.x, 8.0) && close(float_box.rect.y, 16.0),
            "float at {},{}", float_box.rect.x, float_box.rect.y);
        let p = named(&doc, &root, "p")[0];
        assert!(close(p.rect.height, 38.4), "p h {}", p.rect.height);
        let mut frags = Vec::new();
        text_fragments(p, &mut frags);
        // Lines beside the float start at x = 8 + 60.
        assert!(close(frags[0].rect.x, 68.0), "text x {}", frags[0].rect.x);
        assert!(close(frags[0].rect.y, 16.0), "text y {}", frags[0].rect.y);
    }

    #[test]
    fn float_right_and_clear() {
        let (doc, root) = lay(
            "<div style=\"width: 200px\">
               <div style=\"float: right; width: 50px; height: 20px\"></div>
               <p style=\"clear: right\">hello</p>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        let float_box = divs[1];
        assert!(close(float_box.rect.x, 158.0) && close(float_box.rect.y, 16.0),
            "float at {},{}", float_box.rect.x, float_box.rect.y);
        let p = named(&doc, &root, "p")[0];
        // Float bottom margin edge 36 + p margin-top 16 = 52.
        assert!(close(p.rect.y, 52.0), "cleared p y {}", p.rect.y);
    }

    #[test]
    fn floats_stack_and_drop() {
        let (doc, root) = lay(
            "<div style=\"width: 150px\">
               <div style=\"float: left; width: 100px; height: 10px\"></div>
               <div style=\"float: left; width: 100px; height: 10px\"></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert_eq!(divs.len(), 3);
        // Container height is 0 (floats overflow a non-BFC parent).
        assert!(close(divs[0].rect.y, 8.0) && close(divs[0].rect.height, 0.0),
            "outer y {} h {}", divs[0].rect.y, divs[0].rect.height);
        assert!(close(divs[1].rect.y, 8.0), "f1 y {}", divs[1].rect.y);
        // 100px float does not fit beside the first in 150px: drops.
        assert!(close(divs[2].rect.x, 8.0) && close(divs[2].rect.y, 18.0),
            "f2 at {},{}", divs[2].rect.x, divs[2].rect.y);
    }

    #[test]
    fn bfc_contains_floats_and_float_margins_dont_collapse() {
        let (doc, root) = lay(
            "<div style=\"float: left; width: 300px\">
               <div style=\"float: left; width: 50px; height: 44px\"></div>
             </div>
             <div>
               <div style=\"float: left; margin-top: 20px; width: 10px; height: 10px\"></div>
               <p>x</p>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert_eq!(divs.len(), 4);
        // The floated (BFC) outer box grows to contain its float.
        assert!(close(divs[0].rect.height, 44.0), "bfc h {}", divs[0].rect.height);
        // Second container: only p's margin collapses with it (16),
        // the float's 20px margin does not: float y = 16 + 20 = 36.
        let floated = divs[3];
        assert!(close(floated.rect.y, 36.0), "float y {}", floated.rect.y);
    }

    #[test]
    fn relative_offset_is_visual_only() {
        let (doc, root) = lay(
            "<div style=\"position: relative; top: 5px; left: 7px; width: 10px; height: 10px\"></div><p>x</p>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        // Normal position (8, 8) shifted by (7, 5).
        assert!(close(div.rect.x, 15.0) && close(div.rect.y, 13.0),
            "div at {},{}", div.rect.x, div.rect.y);
        // The following paragraph is laid out as if unshifted:
        // cursor 18 + collapsed top margin 16 = 34.
        let p = named(&doc, &root, "p")[0];
        assert!(close(p.rect.y, 34.0), "p y {}", p.rect.y);
    }

    #[test]
    fn absolute_against_relative_parent() {
        let (doc, root) = lay(
            "<div style=\"position: relative; width: 200px; height: 100px; margin-top: 20px\">
               <div style=\"position: absolute; right: 10px; bottom: 5px; width: 50px; height: 30px\"></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert_eq!(divs.len(), 2);
        let parent = divs[0];
        assert!(close(parent.rect.x, 8.0) && close(parent.rect.y, 20.0),
            "parent {},{}", parent.rect.x, parent.rect.y);
        let abs = divs[1];
        // Right margin edge: 8+200-10=198 -> x=148.
        // Bottom margin edge: 20+100-5=115 -> y=85.
        assert!(close(abs.rect.x, 148.0) && close(abs.rect.y, 85.0),
            "abs {},{}", abs.rect.x, abs.rect.y);
        assert!(close(abs.rect.width, 50.0) && close(abs.rect.height, 30.0));
    }

    #[test]
    fn absolute_stretch_and_out_of_flow() {
        let (doc, root) = lay(
            "<div style=\"position: relative; width: 200px; height: 100px\">
               <div style=\"position: absolute; left: 10px; right: 10px; top: 10px; height: 20px\"></div>
             </div>
             <div>
               <div style=\"position: absolute; left: 3px; top: 4px; width: 10px; height: 10px\"></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert_eq!(divs.len(), 4);
        // Stretched between left/right offsets.
        let stretched = divs[1];
        assert!(close(stretched.rect.x, 18.0) && close(stretched.rect.width, 180.0),
            "stretched x {} w {}", stretched.rect.x, stretched.rect.width);
        // Second container has no in-flow content (height 0) and
        // the abs box falls back to the initial containing block.
        assert!(close(divs[2].rect.height, 0.0), "outer h {}", divs[2].rect.height);
        let icb_abs = divs[3];
        assert!(close(icb_abs.rect.x, 3.0) && close(icb_abs.rect.y, 4.0),
            "icb abs {},{}", icb_abs.rect.x, icb_abs.rect.y);
    }

    #[test]
    fn fixed_against_initial_containing_block() {
        let (doc, root) = lay(
            "<div style=\"position: relative; width: 100px; height: 100px\">
               <div style=\"position: fixed; right: 0px; bottom: 0px; width: 10px; height: 10px\"></div>
             </div>",
            800.0,
        );
        let fixed = named(&doc, &root, "div")[1];
        assert!(close(fixed.rect.x, 790.0), "fixed x {}", fixed.rect.x);
        // ICB height = root height: body margin 8 top + 100 + 8
        // bottom (collapsed through) = 116, so y = 116 - 10 = 106.
        assert!(close(fixed.rect.y, 106.0), "fixed y {}", fixed.rect.y);
        let _ = &root;
    }

    #[test]
    fn table_grid_basic() {
        let (doc, root) = lay(
            "<table style=\"width: 200px\">
               <tr><td>aaaa</td><td>bbbb</td></tr>
               <tr><td>cccc</td><td>dddd</td></tr>
             </table>",
            800.0,
        );
        let table = named(&doc, &root, "table")[0];
        assert!(close(table.rect.width, 200.0) && close(table.rect.height, 42.4),
            "table {}x{}", table.rect.width, table.rect.height);
        let tds = named(&doc, &root, "td");
        assert_eq!(tds.len(), 4);
        // Columns distribute the definite 200px proportionally: 100/100.
        assert!(close(tds[0].rect.x, 8.0) && close(tds[0].rect.y, 8.0)
            && close(tds[0].rect.width, 100.0) && close(tds[0].rect.height, 21.2),
            "td0 {},{} {}x{}", tds[0].rect.x, tds[0].rect.y, tds[0].rect.width, tds[0].rect.height);
        assert!(close(tds[1].rect.x, 108.0), "td1 x {}", tds[1].rect.x);
        assert!(close(tds[2].rect.y, 29.2), "td2 y {}", tds[2].rect.y);
    }

    #[test]
    fn table_auto_width_shrinks_to_columns() {
        let (doc, root) = lay(
            "<table><tr><td>aa</td><td>bbbb</td></tr></table>",
            800.0,
        );
        let table = named(&doc, &root, "table")[0];
        // Preferred widths: 2 chars + padding = 21.2, 4 chars + padding = 40.4.
        assert!(close(table.rect.width, 61.6), "table w {}", table.rect.width);
        let tds = named(&doc, &root, "td");
        assert!(close(tds[0].rect.width, 21.2) && close(tds[1].rect.x, 29.2)
            && close(tds[1].rect.width, 40.4),
            "td1 x {} w {}", tds[1].rect.x, tds[1].rect.width);
    }

    #[test]
    fn table_row_height_stretches_cells() {
        let (doc, root) = lay(
            "<table style=\"width: 100px\"><tr><td>a<br>b</td><td>c</td></tr></table>",
            800.0,
        );
        let tds = named(&doc, &root, "td");
        assert_eq!(tds.len(), 2);
        // Two text lines (38.4) + cell padding (2) = 40.4 for both.
        assert!(close(tds[0].rect.height, 40.4), "td0 h {}", tds[0].rect.height);
        assert!(close(tds[1].rect.height, 40.4), "td1 h {}", tds[1].rect.height);
    }

    #[test]
    fn table_col_widths() {
        let cells = |html: &str| -> Vec<Rect> {
            let (doc, root) = lay(html, 800.0);
            let tds = named(&doc, &root, "td");
            tds.iter().map(|b| b.rect).collect()
        };
        // <col style width=200px> widens column 1.
        let rs = cells("<table><col style=\"width:200px\"><tr><td>a</td><td>bb</td></tr></table>");
        assert_eq!(rs.len(), 2);
        assert!(close(rs[0].width, 200.0), "col width: {:?}", rs[0]);
        assert!(rs[1].x >= rs[0].x + 200.0, "second after col: {:?}", rs[1]);
        // colgroup with span=2 applies to both columns.
        let rs = cells("<table><colgroup span=\"2\" style=\"width:150px\"></colgroup><tr><td>a</td><td>b</td><td>c</td></tr></table>");
        assert!(close(rs[0].width, 150.0), "group col1: {:?}", rs[0]);
        assert!(close(rs[1].width, 150.0), "group col2: {:?}", rs[1]);
        // Explicit <col> children inside a colgroup.
        let rs = cells("<table><colgroup><col style=\"width:120px\"><col></colgroup><tr><td>a</td><td>b</td></tr></table>");
        assert!(close(rs[0].width, 120.0), "child col: {:?}", rs[0]);
        // No col elements: content widths as before (small).
        let rs = cells("<table><tr><td>a</td><td>b</td></tr></table>");
        assert!(rs[0].width < 100.0, "auto narrow: {:?}", rs[0]);
    }

    #[test]
    fn multicol_balances_inline_text() {
        let words = "aaaa ".repeat(48);
        let text_ops = |html: &str| -> Vec<(f64, f64, String)> {
            let (_, root) = lay(html, 800.0);
            paint(&root)
                .iter()
                .filter_map(|op| match op {
                    PaintOp::Text { rect, text, .. } => {
                        Some((rect.x, rect.y, text.clone()))
                    }
                    _ => None,
                })
                .collect()
        };
        // Single column baseline: full width, many lines.
        let plain = text_ops(&format!("<div style=\"width:400px\">{words}</div>"));
        let multi = text_ops(&format!("<div style=\"width:400px;column-count:2\">{words}</div>"));
        assert!(!plain.is_empty() && !multi.is_empty());
        let plain_lines = plain.iter().map(|(_, y, _)| y).fold(
            (0usize, f64::NEG_INFINITY),
            |(n, last), y| if *y > last + 1.0 { (n + 1, *y) } else { (n, last) },
        ).0;
        let multi_ys: Vec<f64> = multi.iter().map(|(_, y, _)| *y).collect();
        let multi_lines = multi_ys.iter().fold(
            (0usize, f64::NEG_INFINITY),
            |(n, last), y| if *y > last + 1.0 { (n + 1, *y) } else { (n, last) },
        ).0;
        // Balanced multicol keeps roughly the full-width
        // single-column height (content flows down column 1,
        // then column 2) — unlike a lone narrow column.
        let plain_h = plain.iter().map(|(_, y, _)| *y).fold(0.0f64, f64::max);
        let multi_h = multi_ys.iter().copied().fold(0.0f64, f64::max);
        assert!(
            (multi_h - plain_h).abs() < 40.0,
            "balanced height ~ full width: {multi_h} vs {plain_h}"
        );
        let (doc1, root1) = lay(&format!("<div style=\"width:192px\">{words}</div>"), 800.0);
        let narrow_h = named(&doc1, &root1, "div")[0].rect.height;
        assert!(narrow_h > multi_h + 40.0, "narrow single column taller: {narrow_h}");
        // Both columns are used (some text starts right of halfway).
        let max_x = multi.iter().map(|(x, _, _)| *x).fold(0.0f64, f64::max);
        assert!(max_x > 200.0, "second column used: max_x={max_x}");
        // Wrap happens at column width: no word crosses the
        // column gap (centered at content_x + col_w + gap/2
        // = 8 + 192 + 8 = 208), while the plain full-width
        // layout has words crossing it.
        let rects_of = |html: &str| -> Vec<Rect> {
            let (_, root) = lay(html, 800.0);
            paint(&root)
                .iter()
                .filter_map(|op| match op {
                    PaintOp::Text { rect, .. } => Some(*rect),
                    _ => None,
                })
                .collect()
        };
        let crosses = |html: &str| -> bool {
            rects_of(html)
                .iter()
                .any(|r| r.x < 208.0 && r.right() > 208.0)
        };
        assert!(
            crosses(&format!("<div style=\"width:400px\">{words}</div>")),
            "plain words cross 208"
        );
        assert!(
            !crosses(&format!("<div style=\"width:400px;column-count:2\">{words}</div>")),
            "multicol words avoid the gap"
        );
        let _ = (plain_lines, multi_lines);
        // Block children lay out at column width and flow
        // into columns (second <p> starts in column 2 once
        // column 1 fills).
        let many_words = "aaaa ".repeat(30);
        let (doc, root) = lay(
            &format!("<div style=\"width:400px;columns:2\"><p>{many_words}</p><p>second</p></div>"),
            800.0,
        );
        let ps = named(&doc, &root, "p");
        assert_eq!(ps.len(), 2, "two paragraphs");
        assert!(ps[0].rect.width <= 200.0, "p at column width: {:?}", ps[0].rect);
        assert!(ps[1].rect.x > ps[0].rect.x + 100.0, "second p in column 2: {:?}", ps[1].rect);
        // column-rule paints a line in the gap (x ~ 208).
        let os = {
            let (_, root) = lay(
                "<div style=\"width:400px;column-count:2;column-rule:2px solid #ff0000\">aaaa aaaa aaaa aaaa aaaa aaaa aaaa aaaa aaaa aaaa aaaa aaaa</div>",
                800.0,
            );
            paint(&root)
        };
        let rules: Vec<&Rect> = os
            .iter()
            .filter_map(|op| match op {
                PaintOp::Fill(r, c) if c.r == 255 && c.g == 0 && c.b == 0 => Some(r),
                _ => None,
            })
            .collect();
        assert_eq!(rules.len(), 1, "one rule line: {os:?}");
        assert!(close(rules[0].x + rules[0].width / 2.0, 208.0), "rule centered in gap: {:?}", rules[0]);
        assert!(close(rules[0].width, 2.0), "rule width: {:?}", rules[0]);
    }

    #[test]
    fn table_colspan_and_caption() {
        let (doc, root) = lay(
            "<table style=\"width: 200px\">
               <caption>cap</caption>
               <tbody>
                 <tr><td colspan=\"2\">wide</td></tr>
                 <tr><td>a</td><td>b</td></tr>
               </tbody>
             </table>",
            800.0,
        );
        let caption = named(&doc, &root, "caption")[0];
        assert!(close(caption.rect.y, 8.0) && close(caption.rect.height, 19.2),
            "caption y {} h {}", caption.rect.y, caption.rect.height);
        let tds = named(&doc, &root, "td");
        assert_eq!(tds.len(), 3);
        // Spanning cell covers both 100px columns, below the caption.
        assert!(close(tds[0].rect.x, 8.0) && close(tds[0].rect.y, 27.2)
            && close(tds[0].rect.width, 200.0),
            "wide {},{} w {}", tds[0].rect.x, tds[0].rect.y, tds[0].rect.width);
        assert!(close(tds[1].rect.width, 100.0) && close(tds[2].rect.x, 108.0),
            "row2 {} {}", tds[1].rect.width, tds[2].rect.x);
        // caption-side: bottom puts the caption below the grid.
        let (doc, root) = lay(
            "<table style=\"width:200px\"><caption style=\"caption-side:bottom\">cap</caption><tbody><tr><td>wide</td></tr></tbody></table>",
            800.0,
        );
        let caption = named(&doc, &root, "caption")[0];
        let td = named(&doc, &root, "td")[0];
        assert!(close(td.rect.y, 8.0), "cell first: {:?}", td.rect);
        assert!(
            close(caption.rect.y, td.rect.y + td.rect.height),
            "caption below grid: {:?} vs {:?}", caption.rect, td.rect
        );
    }

    #[test]
    fn table_cell_vertical_align() {
        fn find_text(b: &LayoutBox, t: &str) -> Option<(f64, f64)> {
            if b.text.as_deref() == Some(t) {
                return Some((b.rect.y, b.rect.height));
            }
            for c in &b.children {
                if let Some(yh) = find_text(c, t) {
                    return Some(yh);
                }
            }
            None
        }
        fn inner(b: &LayoutBox) -> (f64, f64) {
            (
                b.rect.y + b.border_width + b.padding[0],
                b.rect.y + b.rect.height - b.border_width - b.padding[2],
            )
        }
        // Tall neighbor stretches the row; the short cell's line
        // is centered (horizontal gaps above/below equal). Note
        // the fragment height itself varies with the inherited
        // vertical-align, so assert on gaps, not absolutes.
        let (doc, root) = lay(
            "<table><tr><td style=\"vertical-align:middle\">m</td><td><div style=\"height:60px\">tall</div></td></tr></table>",
            800.0,
        );
        let tds = named(&doc, &root, "td");
        let (my, mh) = find_text(&tds[0], "m").unwrap();
        let (itop, ibot) = inner(&tds[0]);
        assert!(ibot - itop > mh + 10.0, "cell stretched: {:?}", tds[0].rect);
        assert!(
            close(my - itop, ibot - (my + mh)),
            "middle centered: top gap {} bottom gap {}",
            my - itop,
            ibot - (my + mh)
        );
        // Bottom: fragment bottom flush with the inner bottom.
        let (doc, root) = lay(
            "<table><tr><td style=\"vertical-align:bottom\">b</td><td><div style=\"height:60px\">tall</div></td></tr></table>",
            800.0,
        );
        let tds = named(&doc, &root, "td");
        let (by, bh) = find_text(&tds[0], "b").unwrap();
        let (_, ibot) = inner(&tds[0]);
        assert!(close(by + bh, ibot), "bottom flush: {} vs {ibot}", by + bh);
        // Default: fragment at the inner top (no shift).
        let (doc, root) = lay(
            "<table><tr><td>d</td><td><div style=\"height:60px\">tall</div></td></tr></table>",
            800.0,
        );
        let tds = named(&doc, &root, "td");
        let (dy, _) = find_text(&tds[0], "d").unwrap();
        let (itop, _) = inner(&tds[0]);
        assert!(close(dy, itop), "default top: {dy} vs {itop}");
    }

    #[test]
    fn flex_baseline_alignment() {
        let (doc, root) = lay(
            "<div style=\"display:flex;align-items:baseline;width:300px\"><div style=\"font-size:10px\">a</div><div style=\"font-size:30px\">b</div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        let by_text = |t: &str| {
            divs.iter()
                .find(|b| b.children.iter().any(|c| c.text.as_deref() == Some(t)))
                .unwrap()
        };
        let a = by_text("a");
        let b = by_text("b");
        // Baselines coincide; the small item sits lower.
        assert!(
            close(a.rect.y + a.baseline.unwrap(), b.rect.y + b.baseline.unwrap()),
            "baselines align: a {:?} b {:?}",
            a.rect, b.rect
        );
        assert!(a.rect.y > b.rect.y, "small item lower: {:?} vs {:?}", a.rect, b.rect);
        assert!(close(b.rect.y, 8.0), "big item at line top: {:?}", b.rect);
    }

    #[test]
    fn css_custom_properties() {
        // Variable defined on :root, used by descendants.
        let (doc, root) = lay(
            "<style>:root{--c:#ff0000} p{color:var(--c)}</style><p>x</p>",
            800.0,
        );
        let p = named(&doc, &root, "p")[0];
        assert_eq!((p.color.r, p.color.g, p.color.b), (255, 0, 0), "var from :root");
        // Fallback when undefined.
        let (doc, root) = lay(
            "<style>p{color:var(--missing,#00ff00)}</style><p>x</p>",
            800.0,
        );
        let p = named(&doc, &root, "p")[0];
        assert_eq!((p.color.r, p.color.g, p.color.b), (0, 255, 0), "var fallback");
        // Local definition shadows the inherited value.
        let (doc, root) = lay(
            "<style>:root{--c:#ff0000} div{--c:#0000ff} p{color:var(--c)}</style><div><p>x</p></div>",
            800.0,
        );
        let p = named(&doc, &root, "p")[0];
        assert_eq!((p.color.r, p.color.g, p.color.b), (0, 0, 255), "local override");
        // Lengths flow through variables too.
        let (doc, root) = lay(
            "<style>:root{--w:120px} div{width:var(--w);height:10px}</style><div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[0].rect.width, 120.0), "var width: {:?}", divs[0].rect);
        // Nested var() inside a fallback.
        let (doc, root) = lay(
            "<style>:root{--b:#0000ff} p{color:var(--a,var(--b))}</style><p>x</p>",
            800.0,
        );
        let p = named(&doc, &root, "p")[0];
        assert_eq!((p.color.r, p.color.g, p.color.b), (0, 0, 255), "nested var fallback");
        // Undefined without fallback: declaration dropped,
        // color stays inherited black.
        let (doc, root) = lay("<style>p{color:var(--nope)}</style><p>x</p>", 800.0);
        let p = named(&doc, &root, "p")[0];
        assert_eq!((p.color.r, p.color.g, p.color.b), (0, 0, 0), "unresolved var dropped");
    }

    #[test]
    fn calc_lengths() {
        // Mixed units: 100px + 2em (16px font) = 132.
        let (doc, root) = lay("<div style=\"width:calc(100px + 2em);height:10px\"></div>", 800.0);
        let divs = named(&doc, &root, "div");
        assert!(close(divs[0].rect.width, 132.0), "calc em: {:?}", divs[0].rect);
        // Percent of the containing block: 50% of 200 - 10 = 90.
        let (doc, root) = lay(
            "<div style=\"width:200px\"><div style=\"width:calc(50% - 10px);height:10px\"></div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[1].rect.width, 90.0), "calc pct: {:?}", divs[1].rect);
        // Scalar mul/div and nested calc: 2*10 + 100/4 = 45.
        let (doc, root) = lay(
            "<div style=\"width:calc(calc(2 * 10px) + 100px / 4);height:10px\"></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[0].rect.width, 45.0), "calc ops: {:?}", divs[0].rect);
        // var() inside calc (substituted before parsing).
        let (doc, root) = lay(
            "<style>:root{--w:50px}</style><div style=\"width:calc(var(--w) + 10px);height:10px\"></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[0].rect.width, 60.0), "calc var: {:?}", divs[0].rect);
    }

    #[test]
    fn math_functions_min_max_clamp() {
        // min picks the smaller resolved value.
        let (doc, root) = lay(
            "<div style=\"width:min(50%, 80px);height:10px\"></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // 50% of body content (784) = 392 -> min is 80.
        assert!(close(divs[0].rect.width, 80.0), "min: {:?}", divs[0].rect);
        // max picks the larger: max(10px, 2em=32) = 32.
        let (doc, root) = lay("<div style=\"width:max(10px, 2em);height:10px\"></div>", 800.0);
        let divs = named(&doc, &root, "div");
        assert!(close(divs[0].rect.width, 32.0), "max: {:?}", divs[0].rect);
        // clamp(20px, 50%, 100px) at 50% of 784 = 392 -> capped 100.
        let (doc, root) = lay(
            "<div style=\"width:clamp(20px, 50%, 100px);height:10px\"></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[0].rect.width, 100.0), "clamp hi: {:?}", divs[0].rect);
        // clamp floor: mid 5% of 784 = 39.2 within [40, 100] -> 40.
        let (doc, root) = lay(
            "<div style=\"width:clamp(40px, 5%, 100px);height:10px\"></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[0].rect.width, 40.0), "clamp lo: {:?}", divs[0].rect);
    }

    #[test]
    fn text_shadow_paints_offset_copies() {
        let texts = |ops: &[PaintOp]| -> Vec<(Rect, Color, String)> {
            ops.iter()
                .filter_map(|op| match op {
                    PaintOp::Text { rect, text, color, .. } => {
                        Some((*rect, *color, text.clone()))
                    }
                    _ => None,
                })
                .collect()
        };
        let (_, root) = lay("<p style=\"text-shadow:2px 3px #ff0000\">hi</p>", 800.0);
        let ts = texts(&paint(&root));
        assert_eq!(ts.len(), 2, "shadow under main: {ts:?}");
        assert!(
            close(ts[0].0.x - ts[1].0.x, 2.0) && close(ts[0].0.y - ts[1].0.y, 3.0),
            "shadow offset: {ts:?}"
        );
        assert_eq!((ts[0].1.r, ts[0].1.g, ts[0].1.b), (255, 0, 0), "shadow color");
        assert_eq!((ts[1].1.r, ts[1].1.g, ts[1].1.b), (0, 0, 0), "main color");
        // Inherited through inline children.
        let (_, root) = lay(
            "<p style=\"text-shadow:1px 1px #0000ff\"><span>deep</span></p>",
            800.0,
        );
        let ts = texts(&paint(&root));
        assert_eq!(ts.len(), 2, "inherited shadow: {ts:?}");
        assert_eq!(ts[0].2, "deep");
        // No shadow: a single text op.
        let (_, root) = lay("<p>plain</p>", 800.0);
        assert_eq!(texts(&paint(&root)).len(), 1);
    }

    #[test]
    fn grid_auto_flow_dense_fills_holes() {
        let by_text = |doc: &kimia_dom::Document, root: &LayoutBox, t: &str| {
            named(doc, root, "div")
                .iter()
                .find(|b| b.children.iter().any(|c| c.text.as_deref() == Some(t)))
                .unwrap()
                .rect
                .y
        };
        // Sparse (default): c lands on row 2, below a.
        let (doc, root) = lay(
            "<div style=\"display:grid;grid-template-columns:50px 50px 50px;width:150px\"><div style=\"grid-column:span 2\">a</div><div style=\"grid-column:span 2\">b</div><div>c</div></div>",
            800.0,
        );
        assert!(by_text(&doc, &root, "c") > by_text(&doc, &root, "a"), "sparse leaves hole");
        // Dense: c backfills the row-1 hole next to a.
        let (doc, root) = lay(
            "<div style=\"display:grid;grid-template-columns:50px 50px 50px;width:150px;grid-auto-flow:dense\"><div style=\"grid-column:span 2\">a</div><div style=\"grid-column:span 2\">b</div><div>c</div></div>",
            800.0,
        );
        assert!(close(by_text(&doc, &root, "c"), by_text(&doc, &root, "a")), "dense fills hole");
    }

    #[test]
    fn outline_paints_ring_outside_border_box() {
        let fills = |ops: &[PaintOp]| -> Vec<(Rect, Color)> {
            ops.iter()
                .filter_map(|op| match op {
                    PaintOp::Fill(r, c) => Some((*r, *c)),
                    _ => None,
                })
                .collect()
        };
        let (doc, root) = lay(
            "<div style=\"width:100px;height:50px;margin:10px;outline:2px solid #ff0000;outline-offset:3px\">x</div>",
            800.0,
        );
        let fs = fills(&paint(&root));
        let reds: Vec<&Rect> = fs
            .iter()
            .filter(|(_, c)| c.r == 255 && c.g == 0 && c.b == 0)
            .map(|(r, _)| r)
            .collect();
        assert_eq!(reds.len(), 4, "outline strips: {fs:?}");
        let divs = named(&doc, &root, "div");
        let top = reds.iter().map(|r| r.y).fold(f64::INFINITY, f64::min);
        // Top strip: border-box top - offset(3) - width(2).
        assert!(close(top, divs[0].rect.y - 5.0), "ring top {top} box {:?}", divs[0].rect);
        // outline:none paints nothing.
        let (_, root) = lay("<div style=\"width:100px;outline:none\">x</div>", 800.0);
        let fs = fills(&paint(&root));
        assert!(fs.is_empty(), "none paints nothing: {fs:?}");
        // currentColor default: no color token -> element color.
        let (_, root) = lay(
            "<div style=\"width:100px;height:20px;color:#00ff00;outline:1px solid\">x</div>",
            800.0,
        );
        let fs = fills(&paint(&root));
        let greens = fs.iter().filter(|(_, c)| c.g == 255 && c.r == 0 && c.b == 0).count();
        assert_eq!(greens, 4, "currentColor outline: {fs:?}");
    }

    #[test]
    fn box_shadow_paints_offset_rect_under_box() {
        let fills = |ops: &[PaintOp]| -> Vec<(Rect, Color)> {
            ops.iter()
                .filter_map(|op| match op {
                    PaintOp::Fill(r, c) => Some((*r, *c)),
                    _ => None,
                })
                .collect()
        };
        let (doc, root) = lay(
            "<div style=\"width:100px;height:50px;margin:10px;background:#0000ff;box-shadow:5px 6px 0 2px #ff0000\">x</div>",
            800.0,
        );
        let fs = fills(&paint(&root));
        assert_eq!(fs.len(), 2, "shadow then bg: {fs:?}");
        let divs = named(&doc, &root, "div");
        // Shadow: offset 5/6, spread 2 expands the border box.
        assert!(close(fs[0].0.x, divs[0].rect.x + 3.0), "shadow x: {:?}", fs[0].0);
        assert!(close(fs[0].0.y, divs[0].rect.y + 4.0), "shadow y: {:?}", fs[0].0);
        assert!(close(fs[0].0.width, 104.0) && close(fs[0].0.height, 54.0), "spread: {:?}", fs[0].0);
        assert_eq!((fs[0].1.r, fs[0].1.g, fs[0].1.b), (255, 0, 0), "shadow color");
        assert_eq!((fs[1].1.r, fs[1].1.g, fs[1].1.b), (0, 0, 255), "bg after shadow");
        // currentColor + inset paints inside over the background.
        let (_, root) = lay(
            "<div style=\"width:100px;height:20px;color:#00ff00;background:#ffffff;box-shadow:inset 0 0\">x</div>",
            800.0,
        );
        let fs = fills(&paint(&root));
        assert_eq!(fs.len(), 2, "inset over bg: {fs:?}");
        assert_eq!((fs[1].1.r, fs[1].1.g, fs[1].1.b), (0, 255, 0), "inset currentColor");
    }

    #[test]
    fn direction_rtl_mirrors_words_and_start_aligns_right() {
        let words = |root: &LayoutBox| -> Vec<(String, Rect)> {
            paint(root)
                .iter()
                .filter_map(|op| match op {
                    PaintOp::Text { rect, text, .. } => Some((text.clone(), *rect)),
                    _ => None,
                })
                .collect()
        };
        // dir=rtl attribute: first word rightmost, flush right.
        let (doc, root) = lay("<p dir=\"rtl\">one two three</p>", 800.0);
        let ws = words(&root);
        assert_eq!(ws.len(), 3, "words: {ws:?}");
        assert!(ws[0].1.x > ws[2].1.x, "rtl order: {ws:?}");
        let p = named(&doc, &root, "p")[0];
        assert!(
            close(ws[0].1.right(), p.rect.right() - p.padding[1]),
            "flush right: {ws:?} p={:?}",
            p.rect
        );
        // direction property works the same.
        let (_, root) = lay("<p style=\"direction:rtl\">one two</p>", 800.0);
        let ws = words(&root);
        assert!(ws[0].1.x > ws[1].1.x, "rtl prop: {ws:?}");
        // text-align:start in rtl = right.
        let (doc, root) = lay("<p style=\"direction:rtl;text-align:start\">hi</p>", 800.0);
        let ws = words(&root);
        let p = named(&doc, &root, "p")[0];
        assert!(close(ws[0].1.right(), p.rect.right() - p.padding[1]), "start=right: {ws:?}");
        // Explicit left in rtl stays left.
        let (doc, root) = lay("<p style=\"direction:rtl;text-align:left\">hi</p>", 800.0);
        let ws = words(&root);
        let p = named(&doc, &root, "p")[0];
        assert!(close(ws[0].1.x, p.rect.x + p.padding[3]), "explicit left: {ws:?}");
        // LTR unaffected.
        let (_, root) = lay("<p>one two three</p>", 800.0);
        let ws = words(&root);
        assert!(ws[0].1.x < ws[2].1.x, "ltr order: {ws:?}");
    }

    #[test]
    fn border_radius_rounds_background_fill() {
        let ops = |html: &str| {
            let (_, root) = lay(html, 800.0);
            paint(&root)
        };
        // px radius -> RoundFill with that radius.
        let os = ops("<div style=\"width:100px;height:50px;background:#ff0000;border-radius:10px\">x</div>");
        let rf: Vec<&PaintOp> = os.iter().filter(|o| matches!(o, PaintOp::RoundFill(..))).collect();
        assert_eq!(rf.len(), 1, "one round fill: {os:?}");
        match rf[0] {
            PaintOp::RoundFill(_, r, _) => assert!(close(*r, 10.0), "radius {r}"),
            _ => unreachable!(),
        }
        assert!(!os.iter().any(|o| matches!(o, PaintOp::Fill(..))), "no square fill: {os:?}");
        // Percent: 50% of width 100 = 50, clamped to h/2 = 25.
        let os = ops("<div style=\"width:100px;height:50px;background:#ff0000;border-radius:50%\">x</div>");
        match os.iter().find(|o| matches!(o, PaintOp::RoundFill(..))) {
            Some(PaintOp::RoundFill(_, r, _)) => assert!(close(*r, 25.0), "pct clamp {r}"),
            other => panic!("percent radius: {other:?}"),
        }
        // No radius -> square fill (unchanged).
        let os = ops("<div style=\"width:100px;height:50px;background:#ff0000\">x</div>");
        assert!(os.iter().any(|o| matches!(o, PaintOp::Fill(..))), "square: {os:?}");
        assert!(!os.iter().any(|o| matches!(o, PaintOp::RoundFill(..))), "no round: {os:?}");
    }

    #[test]
    fn img_src_emits_image_op_over_placeholder() {
        let ops_of = |html: &str| {
            let (_, root) = lay(html, 800.0);
            paint(&root)
        };
        // Inline img with src: Image op after alt text.
        let os = ops_of("<p><img src=\"pic.png\" alt=\"a cat\"></p>");
        let img_at = os.iter().position(|o| matches!(o, PaintOp::Image(..)));
        let alt_at = os.iter().position(|o| matches!(o, PaintOp::Text { text, .. } if text == "a cat"));
        assert!(img_at.is_some(), "image op: {os:?}");
        assert!(alt_at.is_some() && alt_at < img_at, "alt under image: {os:?}");
        match &os[img_at.unwrap()] {
            PaintOp::Image(_, url, fit, _) => {
                assert_eq!(url, "pic.png");
                assert_eq!(*fit, 0, "default fill");
            }
            _ => unreachable!(),
        }
        // No src: no Image op (placeholder only).
        let os = ops_of("<p><img alt=\"a cat\"></p>");
        assert!(!os.iter().any(|o| matches!(o, PaintOp::Image(..))), "no src: {os:?}");
        // Block-level img also carries the src.
        let os = ops_of("<div><img src=\"big.jpg\" style=\"display:block\"></div>");
        assert!(
            os.iter().any(|o| matches!(o, PaintOp::Image(_, u, _, _) if u == "big.jpg")),
            "block img: {os:?}"
        );
    }

    #[test]
    fn font_weight_and_style_reach_paint() {
        let weights = |html: &str| -> Vec<(String, u16, bool)> {
            let (_, root) = lay(html, 800.0);
            paint(&root)
                .iter()
                .filter_map(|op| match op {
                    PaintOp::Text { text, weight, italic, .. } => {
                        Some((text.clone(), *weight, *italic))
                    }
                    _ => None,
                })
                .collect()
        };
        // UA: <b>/<strong> bold, <i>/<em> italic.
        let ws = weights("<p><b>bold</b> <strong>strong</strong> <i>it</i> <em>em</em> plain</p>");
        let get = |t: &str| ws.iter().find(|(x, _, _)| x == t).unwrap();
        assert_eq!(get("bold").1, 700, "b: {ws:?}");
        assert_eq!(get("strong").1, 700, "strong: {ws:?}");
        assert!(get("it").2 && get("em").2, "italic: {ws:?}");
        assert_eq!(get("plain").1, 400);
        assert!(!get("plain").2);
        // Numeric weight + bolder (300 -> 400).
        let ws = weights("<p style=\"font-weight:300\">light <span style=\"font-weight:bolder\">heavier</span></p>");
        assert_eq!(ws[0].1, 300, "numeric: {ws:?}");
        assert_eq!(ws[1].1, 400, "bolder of 300: {ws:?}");
        // font shorthand carries weight/style before size.
        let ws = weights("<p style=\"font:italic bold 20px serif\">styled</p>");
        assert_eq!(ws[0].1, 700, "shorthand weight: {ws:?}");
        assert!(ws[0].2, "shorthand italic: {ws:?}");
    }

    #[test]
    fn form_control_labels_paint() {
        let texts = |html: &str| -> Vec<String> {
            let (_, root) = lay(html, 800.0);
            paint(&root)
                .iter()
                .filter_map(|op| match op {
                    PaintOp::Text { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        assert!(texts("<input value=\"hello\">").contains(&"hello".to_string()), "input value");
        assert!(texts("<input placeholder=\"type here\">").iter().any(|t| t.contains("type here")), "placeholder");
        assert!(texts("<button>Click me</button>").contains(&"Click me".to_string()), "button");
        assert!(texts("<select><option>First</option><option>Second</option></select>").contains(&"First".to_string()), "select first option");
        // UA chrome: an unstyled input paints the light
        // background and a 1px border in some gray.
        let (_, root) = lay("<input value=\"x\">", 800.0);
        let os = paint(&root);
        let fills: Vec<&PaintOp> = os.iter().filter(|o| matches!(o, PaintOp::Fill(..))).collect();
        assert!(!fills.is_empty(), "UA control chrome: {os:?}");
    }

    #[test]
    fn background_image_emits_image_op() {
        let imgs = |html: &str| -> Vec<String> {
            let (_, root) = lay(html, 800.0);
            paint(&root)
                .iter()
                .filter_map(|op| match op {
                    PaintOp::Image(_, u, _, _) => Some(u.clone()),
                    _ => None,
                })
                .collect()
        };
        assert!(imgs("<div style=\"background-image:url(bg.png);width:10px;height:10px\"></div>").contains(&"bg.png".to_string()), "longhand");
        assert!(imgs("<div style=\"background:url(\'hero.jpg\') no-repeat;width:10px;height:10px\"></div>").contains(&"hero.jpg".to_string()), "shorthand quoted");
        assert!(imgs("<div style=\"background:#ff0000 url(x.png);width:10px;height:10px\"></div>").contains(&"x.png".to_string()), "shorthand color+url");
        assert!(imgs("<div style=\"background-image:none;width:10px;height:10px\"></div>").is_empty(), "none");
        // Gradients paint as LinearGradient, not Image.
        let os = {
            let (_, root) = lay("<div style=\"background-image:linear-gradient(red,blue);width:10px;height:10px\"></div>", 800.0);
            paint(&root)
        };
        assert!(os.iter().any(|o| matches!(o, PaintOp::LinearGradient(..))), "gradient op: {os:?}");
        assert!(!os.iter().any(|o| matches!(o, PaintOp::Image(..))), "no image op: {os:?}");
        // background-size cover reaches the op.
        let (_, root) = lay("<div style=\"background-image:url(bg.png);background-size:cover;width:10px;height:10px\"></div>", 800.0);
        let os = paint(&root);
        assert!(
            os.iter().any(|o| matches!(o, PaintOp::Image(_, _, 2, _))),
            "bg cover: {os:?}"
        );
        // object-fit on inline img.
        let (_, root) = lay("<img src=\"a.png\" style=\"object-fit:cover\">", 800.0);
        let os = paint(&root);
        assert!(
            os.iter().any(|o| matches!(o, PaintOp::Image(_, _, 2, _))),
            "object-fit cover: {os:?}"
        );
        // Linear-gradient parsing: direction + stops.
        let grads = |html: &str| -> Option<(f64, Vec<(f64, u8, u8, u8)>)> {
            let (_, root) = lay(html, 800.0);
            paint(&root).iter().find_map(|op| match op {
                PaintOp::LinearGradient(_, a, stops) => Some((
                    *a,
                    stops.iter().map(|(p, c)| (*p, c.r, c.g, c.b)).collect(),
                )),
                _ => None,
            })
        };
        // Default is to bottom (180), stops spread 0..1.
        let (a, stops) = grads("<div style=\"background:linear-gradient(red,green,blue);width:10px;height:10px\"></div>").unwrap();
        assert!(close(a, 180.0), "default angle {a}");
        assert_eq!(stops.len(), 3);
        assert!(close(stops[0].0, 0.0) && close(stops[1].0, 0.5) && close(stops[2].0, 1.0), "spread: {stops:?}");
        assert_eq!((stops[0].1, stops[0].2, stops[0].3), (255, 0, 0), "red first");
        // Explicit direction and positions.
        let (a, stops) = grads("<div style=\"background:linear-gradient(to right,#000 20%,#fff 80%);width:10px;height:10px\"></div>").unwrap();
        assert!(close(a, 90.0), "to right {a}");
        assert!(close(stops[0].0, 0.2) && close(stops[1].0, 0.8), "positions: {stops:?}");
        // Degree angle.
        let (a, _) = grads("<div style=\"background:linear-gradient(45deg,#000,#fff);width:10px;height:10px\"></div>").unwrap();
        assert!(close(a, 45.0), "45deg {a}");
        // srcset picks the smallest candidate covering the slot.
        let pick = |html: &str| -> Option<String> {
            let (_, root) = lay(html, 800.0);
            paint(&root).iter().find_map(|op| match op {
                PaintOp::Image(_, u, _, _) => Some(u.clone()),
                _ => None,
            })
        };
        let ss = "srcset=\"s.jpg 400w, m.jpg 800w, l.jpg 1600w\"";
        assert_eq!(
            pick(&format!("<img {ss} style=\"width:300px\">")).as_deref(),
            Some("s.jpg"),
            "300px slot -> 400w"
        );
        assert_eq!(
            pick(&format!("<img {ss} style=\"width:900px\">")).as_deref(),
            Some("l.jpg"),
            "900px slot -> 1600w"
        );
        assert_eq!(
            pick(&format!("<img {ss} src=\"fallback.jpg\" style=\"width:5000px\">")).as_deref(),
            Some("l.jpg"),
            "oversized slot -> largest candidate"
        );
        // No slot width (default 300) still picks by width.
        assert_eq!(pick(&format!("<img {ss}>")).as_deref(), Some("s.jpg"), "default slot");
        // <picture>: media-matched source wins over img src.
        let pic = "<picture><source media=\"(max-width: 600px)\" srcset=\"small.jpg\"><source srcset=\"big.jpg\"><img src=\"fallback.jpg\" style=\"width:100px\"></picture>";
        let pick_at = |w: f64| -> Option<String> {
            let (_, root) = lay(pic, w);
            paint(&root).iter().find_map(|op| match op {
                PaintOp::Image(_, u, _, _) => Some(u.clone()),
                _ => None,
            })
        };
        assert_eq!(pick_at(400.0).as_deref(), Some("small.jpg"), "narrow viewport");
        assert_eq!(pick_at(1200.0).as_deref(), Some("big.jpg"), "wide viewport");
        // SVG-typed source skipped even when media matches.
        let pic2 = "<picture><source type=\"image/svg+xml\" srcset=\"vec.svg\"><img src=\"raster.jpg\"></picture>";
        let (_, root) = lay(pic2, 800.0);
        let got = paint(&root).iter().find_map(|op| match op {
            PaintOp::Image(_, u, _, _) => Some(u.clone()),
            _ => None,
        });
        assert_eq!(got.as_deref(), Some("raster.jpg"), "svg skipped");
        // Density-only list.
        assert_eq!(
            pick("<img srcset=\"a.jpg 1x, b.jpg 3x\">").as_deref(),
            Some("a.jpg"),
            "density <=2"
        );
        // Video poster paints as an image slot.
        let os = {
            let (_, root) = lay("<video poster=\"thumb.jpg\" width=\"320\" height=\"180\"></video>", 800.0);
            paint(&root)
        };
        assert!(
            os.iter().any(|o| matches!(o, PaintOp::Image(_, u, _, _) if u == "thumb.jpg")),
            "video poster: {os:?}"
        );
    }

    #[test]
    fn transform_scale_rotate_wrap_paint() {
        let forms = |html: &str| -> Vec<(f64, f64, f64, f64, f64)> {
            let (_, root) = lay(html, 800.0);
            paint(&root)
                .iter()
                .filter_map(|op| match op {
                    PaintOp::Transform { cx, cy, sx, sy, deg } => {
                        Some((*cx, *cy, *sx, *sy, *deg))
                    }
                    _ => None,
                })
                .collect()
        };
        // scale(2): one transform about the div center.
        let (doc, root) = lay(
            "<div style=\"width:100px;height:50px;margin:10px;transform:scale(2)\">x</div>",
            800.0,
        );
        let fs = forms("<div style=\"width:100px;height:50px;margin:10px;transform:scale(2)\">x</div>");
        assert_eq!(fs.len(), 1, "scale forms: {fs:?}");
        let divs = named(&doc, &root, "div");
        assert!(close(fs[0].2, 2.0) && close(fs[0].3, 2.0), "scale factors: {fs:?}");
        assert!(
            close(fs[0].0, divs[0].rect.x + 50.0) && close(fs[0].1, divs[0].rect.y + 25.0),
            "center: {fs:?} box {:?}",
            divs[0].rect
        );
        // Save/Restore balance around the transform.
        let os = paint(&root);
        let saves = os.iter().filter(|o| matches!(o, PaintOp::Save)).count();
        let restores = os.iter().filter(|o| matches!(o, PaintOp::Restore)).count();
        assert_eq!(saves, restores, "balanced: saves={saves} restores={restores}");
        // rotate + non-uniform scale.
        let fs = forms("<div style=\"width:10px;height:10px;transform:rotate(90deg) scale(2, 0.5)\">x</div>");
        assert_eq!(fs.len(), 1);
        assert!(close(fs[0].4, 90.0), "rotate: {fs:?}");
        assert!(close(fs[0].2, 2.0) && close(fs[0].3, 0.5), "scale xy: {fs:?}");
        // No transform -> no op.
        assert!(forms("<div style=\"width:10px;height:10px\">x</div>").is_empty());
    }

    #[test]
    fn rounded_border_paints_stroke_not_strips() {
        let ops = |html: &str| {
            let (_, root) = lay(html, 800.0);
            paint(&root)
        };
        let os = ops("<div style=\"width:100px;height:50px;border:3px solid #ff0000;border-radius:10px\">x</div>");
        let strokes: Vec<&PaintOp> = os.iter().filter(|o| matches!(o, PaintOp::RoundStroke(..))).collect();
        assert_eq!(strokes.len(), 1, "one stroke: {os:?}");
        match strokes[0] {
            PaintOp::RoundStroke(_, rad, w, c) => {
                assert!(close(*rad, 10.0) && close(*w, 3.0), "stroke params");
                assert_eq!((c.r, c.g, c.b), (255, 0, 0));
            }
            _ => unreachable!(),
        }
        // Square border still paints four strips.
        let os = ops("<div style=\"width:100px;height:50px;border:3px solid #ff0000\">x</div>");
        let strips = os.iter().filter(|o| matches!(o, PaintOp::Fill(r, c) if c.r == 255 && c.g == 0)).count();
        assert_eq!(strips, 4, "square strips: {os:?}");
        assert!(!os.iter().any(|o| matches!(o, PaintOp::RoundStroke(..))), "no stroke: {os:?}");
    }

    #[test]
    fn percent_height_against_definite_parent() {
        let (doc, root) = lay(
            "<div style=\"height: 100px\"><div style=\"height: 50%\">x</div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[1].rect.height, 50.0), "h50 h {}", divs[1].rect.height);

        // Percentage chains through definite ancestors.
        let (doc, root) = lay(
            "<div style=\"height: 200px\"><div style=\"height: 50%\"><div style=\"height: 50%\">x</div></div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[2].rect.height, 50.0), "chain h {}", divs[2].rect.height);
    }

    #[test]
    fn percent_height_against_auto_parent_is_auto() {
        let (doc, root) = lay(
            "<div><div style=\"height: 50%\">x</div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // Parent height is indefinite: percentage computes to auto
        // (one text line).
        assert!(close(divs[1].rect.height, 19.2), "auto h {}", divs[1].rect.height);
    }

    #[test]
    fn percent_height_on_replaced_element() {
        let (doc, root) = lay(
            "<div style=\"height: 80px\"><img style=\"height: 25%\" src=\"x\"></div>",
            800.0,
        );
        let img = named(&doc, &root, "img")[0];
        assert!(close(img.rect.height, 20.0), "img h {}", img.rect.height);
    }

    #[test]
    fn inline_block_shrink_to_fit_in_line() {
        let (doc, root) = lay(
            "<div style=\"width: 200px\"><span style=\"display: inline-block\">hello</span> world</div>",
            800.0,
        );
        let spans = named(&doc, &root, "span");
        assert_eq!(spans.len(), 1);
        let ib = spans[0];
        // Shrink-to-fit: 5 chars * 9.6 = 48 wide, one line tall.
        assert!(close(ib.rect.width, 48.0) && close(ib.rect.height, 19.2),
            "ib {}x{}", ib.rect.width, ib.rect.height);
        assert!(close(ib.rect.x, 8.0) && close(ib.rect.y, 8.0),
            "ib {},{}", ib.rect.x, ib.rect.y);
        // Following text flows after it on the same line.
        let div = named(&doc, &root, "div")[0];
        let mut frags = Vec::new();
        text_fragments(div, &mut frags);
        let world = frags.iter().find(|f| f.text.as_deref() == Some("world"))
            .expect("world fragment");
        assert!(close(world.rect.x, 65.6), "world x {}", world.rect.x);
    }

    #[test]
    fn inline_block_wraps_and_stacks_children() {
        let (doc, root) = lay(
            "<div style=\"width: 100px\">
               <span style=\"display: inline-block; width: 60px\">a</span>
               <span style=\"display: inline-block; width: 60px\">b</span>
             </div>
             <div>
               <span style=\"display: inline-block\"><span style=\"display: block\">aa</span><span style=\"display: block\">b</span></span>
             </div>",
            800.0,
        );
        let spans = named(&doc, &root, "span");
        // The two 60px inline-blocks (inner block spans also have
        // kind Block, hence the width filter).
        let wide: Vec<_> = spans
            .iter()
            .filter(|b| b.kind == BoxKind::Block && close(b.rect.width, 60.0))
            .collect();
        assert_eq!(wide.len(), 2);
        // Second 60px box wraps below the first in the 100px div.
        assert!(close(wide[1].rect.y, wide[0].rect.y + 19.2),
            "wrap {} -> {}", wide[0].rect.y, wide[1].rect.y);
        // Third: block children stack; width = widest child.
        let stacked = spans
            .iter()
            .find(|b| b.kind == BoxKind::Block && close(b.rect.height, 38.4))
            .expect("stacked inline-block");
        assert!(close(stacked.rect.width, 19.2), "stacked w {}", stacked.rect.width);
    }

    #[test]
    fn flex_row_grow_and_shrink() {
        let (doc, root) = lay(
            "<div style=\"display: flex; width: 300px\">
               <div style=\"flex-grow: 1\">a</div><div style=\"flex-grow: 1\">b</div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[1].rect.width, 150.0) && close(divs[2].rect.width, 150.0),
            "grown {} {}", divs[1].rect.width, divs[2].rect.width);
        assert!(close(divs[2].rect.x, 158.0), "second x {}", divs[2].rect.x);
        assert!(close(divs[0].rect.height, 19.2), "container h {}", divs[0].rect.height);

        let (doc, root) = lay(
            "<div style=\"display: flex; width: 100px\">
               <div style=\"width: 80px; flex-shrink: 1\">a</div>
               <div style=\"width: 80px; flex-shrink: 1\">b</div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[1].rect.width, 50.0) && close(divs[2].rect.width, 50.0),
            "shrunk {} {}", divs[1].rect.width, divs[2].rect.width);
    }

    #[test]
    fn flex_justify_and_align() {
        let (doc, root) = lay(
            "<div style=\"display: flex; width: 300px; justify-content: space-between\">
               <div style=\"width: 50px; height: 10px\"></div>
               <div style=\"width: 50px; height: 30px\"></div>
               <div style=\"width: 50px; height: 10px\"></div>
             </div>
             <div style=\"display: flex; align-items: center\">
               <div style=\"width: 50px; height: 10px\"></div>
               <div style=\"width: 50px; height: 30px\"></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // space-between: leftover 150 over 2 gaps = 75.
        assert!(close(divs[1].rect.x, 8.0) && close(divs[2].rect.x, 133.0)
            && close(divs[3].rect.x, 258.0),
            "xs {} {} {}", divs[1].rect.x, divs[2].rect.x, divs[3].rect.x);
        // Second container at y=38 (8+30). Centered short item:
        // dy = (30-10)/2 = 10 -> y = 48.
        assert!(close(divs[5].rect.y, 48.0), "centered y {}", divs[5].rect.y);
        assert!(close(divs[6].rect.y, 38.0), "tall y {}", divs[6].rect.y);
    }

    #[test]
    fn flex_wrap_and_gap() {
        let (doc, root) = lay(
            "<div style=\"display: flex; flex-wrap: wrap; width: 100px\">
               <div style=\"width: 60px; height: 10px\"></div>
               <div style=\"width: 60px; height: 10px\"></div>
               <div style=\"width: 60px; height: 10px\"></div>
             </div>
             <div style=\"display: flex; width: 300px; gap: 10px\">
               <div style=\"width: 50px; height: 10px\"></div>
               <div style=\"width: 50px; height: 10px\"></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[0].rect.height, 30.0), "wrap h {}", divs[0].rect.height);
        assert!(close(divs[2].rect.y, 18.0) && close(divs[3].rect.y, 28.0),
            "wrapped ys {} {}", divs[2].rect.y, divs[3].rect.y);
        // Second container y = 8 + 30 = 38; gap puts its second
        // item (divs[6]) at x = 8 + 50 + 10.
        assert!(close(divs[6].rect.x, 68.0) && close(divs[6].rect.y, 38.0),
            "gap item {},{}", divs[6].rect.x, divs[6].rect.y);
    }

    #[test]
    fn flex_column_wrap_breaks_into_columns() {
        let (doc, root) = lay(
            "<div style=\"display: flex; flex-direction: column; flex-wrap: wrap; height: 60px; width: 200px\">
               <div style=\"height: 30px; width: 50px\"></div>
               <div style=\"height: 30px; width: 50px\"></div>
               <div style=\"height: 30px; width: 70px\"></div>
             </div>",
            800.0,
        );
        let outer = named(&doc, &root, "div")[0];
        let mut items = Vec::new();
        for c in &outer.children {
            if c.kind == BoxKind::Block {
                items.push(c);
            }
        }
        assert_eq!(items.len(), 3);
        // Items 0,1 fill column 1 (height 60); item 2 wraps to a
        // second column starting after column 1's 50px width.
        assert!(close(items[0].rect.y, 8.0) && close(items[1].rect.y, 38.0),
            "ys {} {}", items[0].rect.y, items[1].rect.y);
        assert!(close(items[2].rect.x, 58.0) && close(items[2].rect.y, 8.0),
            "item2 {},{}", items[2].rect.x, items[2].rect.y);
        assert!(close(items[2].rect.width, 70.0));
    }

    #[test]
    fn flex_column_stretch_and_grow() {
        let (doc, root) = lay(
            "<div style=\"display: flex; flex-direction: column; width: 200px\">
               <div style=\"height: 10px\"></div>
               <div style=\"height: 20px; width: 50px; align-self: flex-start\"></div>
             </div>
             <div style=\"display: flex; flex-direction: column; height: 100px; width: 200px\">
               <div style=\"height: 10px; flex-grow: 1\"></div>
               <div style=\"height: 10px; flex-grow: 1\"></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // Stretch fills the container width; definite width does not.
        assert!(close(divs[1].rect.width, 200.0), "stretch w {}", divs[1].rect.width);
        assert!(close(divs[2].rect.width, 50.0) && close(divs[2].rect.y, 18.0),
            "second {}x@{}", divs[2].rect.width, divs[2].rect.y);
        assert!(close(divs[0].rect.height, 30.0), "col h {}", divs[0].rect.height);
        // definite-height column: free 80 split evenly -> 50px each.
        assert!(close(divs[4].rect.height, 50.0) && close(divs[5].rect.height, 50.0),
            "grown heights {} {}", divs[4].rect.height, divs[5].rect.height);
    }

    #[test]
    fn grid_template_fr_tracks() {
        let (doc, root) = lay(
            "<div style=\"display: grid; grid-template-columns: 50px 1fr 2fr; width: 350px\">
               <div style=\"height: 10px\"></div>
               <div style=\"height: 10px\"></div>
               <div style=\"height: 10px\"></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // Leftover 300 split 1fr:2fr over the fixed 50px track.
        assert!(close(divs[1].rect.width, 50.0) && close(divs[2].rect.width, 100.0)
            && close(divs[3].rect.width, 200.0),
            "widths {} {} {}", divs[1].rect.width, divs[2].rect.width, divs[3].rect.width);
        assert!(close(divs[1].rect.x, 8.0) && close(divs[2].rect.x, 58.0)
            && close(divs[3].rect.x, 158.0),
            "xs {} {} {}", divs[1].rect.x, divs[2].rect.x, divs[3].rect.x);
        assert!(close(divs[0].rect.height, 10.0), "grid h {}", divs[0].rect.height);
    }

    #[test]
    fn grid_repeat_and_minmax_tracks() {
        let (doc, root) = lay(
            "<div style=\"display: grid; grid-template-columns: repeat(2, 40px) minmax(0, 1fr); width: 200px\">
               <div style=\"height: 10px\"></div>
               <div style=\"height: 10px\"></div>
               <div style=\"height: 10px\"></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[1].rect.width, 40.0) && close(divs[2].rect.width, 40.0)
            && close(divs[3].rect.width, 120.0),
            "widths {} {} {}", divs[1].rect.width, divs[2].rect.width, divs[3].rect.width);
        assert!(close(divs[3].rect.x, 88.0), "x3 {}", divs[3].rect.x);
    }

    #[test]
    fn grid_auto_placement_and_spans() {
        let (doc, root) = lay(
            "<div style=\"display: grid; grid-template-columns: 100px 100px; width: 200px\">
               <div style=\"height: 10px\"></div>
               <div style=\"height: 10px; grid-column: 2\"></div>
               <div style=\"height: 10px; grid-column: span 2\"></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // Definite-column item lands in column 2 of row 1; the
        // auto item takes the free (row 1, col 1) cell; the
        // span-2 item wraps to row 2 covering both columns.
        assert!(close(divs[1].rect.x, 8.0) && close(divs[1].rect.y, 8.0),
            "auto {},{}", divs[1].rect.x, divs[1].rect.y);
        assert!(close(divs[2].rect.x, 108.0) && close(divs[2].rect.y, 8.0),
            "placed {},{}", divs[2].rect.x, divs[2].rect.y);
        assert!(close(divs[3].rect.width, 200.0) && close(divs[3].rect.y, 18.0),
            "span {}@{}", divs[3].rect.width, divs[3].rect.y);
    }

    #[test]
    fn grid_auto_rows_stretch_and_gap() {
        let (doc, root) = lay(
            "<div style=\"display: grid; grid-template-columns: 100px 100px; gap: 10px; width: 210px\">
               <div>a<br>b</div>
               <div>c</div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // Row height from the two-line item; the other stretches.
        assert!(close(divs[1].rect.height, 38.4) && close(divs[2].rect.height, 38.4),
            "heights {} {}", divs[1].rect.height, divs[2].rect.height);
        // Column gap: second column starts at 8 + 100 + 10.
        assert!(close(divs[2].rect.x, 118.0), "second x {}", divs[2].rect.x);
    }

    #[test]
    fn table_rowspan_stretches_across_rows() {
        let (doc, root) = lay(
            "<table style=\"width: 200px\">
               <tr><td rowspan=\"2\">a</td><td style=\"height: 30px\">b</td></tr>
               <tr><td>c</td></tr>
             </table>",
            800.0,
        );
        let tds = named(&doc, &root, "td");
        assert_eq!(tds.len(), 3);
        // Row0 height: b's 30px content + 2px padding = 32 (its
        // style height is content-box). Row1: c's line 19.2 + 2.
        // The rowspan cell stretches over 32 + 21.2 = 53.2.
        assert!(close(tds[0].rect.height, 53.2), "span h {}", tds[0].rect.height);
        assert!(close(tds[2].rect.y, 40.0), "c y {}", tds[2].rect.y);
        assert!(close(tds[2].rect.x, 108.0), "c x {}", tds[2].rect.x);
        let table = named(&doc, &root, "table")[0];
        assert!(close(table.rect.height, 53.2), "table h {}", table.rect.height);
    }

    #[test]
    fn table_border_spacing() {
        let (doc, root) = lay(
            "<table style=\"border-spacing: 10px 5px; width: 230px\">
               <tr><td>a</td><td>b</td></tr>
             </table>",
            800.0,
        );
        let tds = named(&doc, &root, "td");
        assert_eq!(tds.len(), 2);
        // Horizontal spacing 10px around/between: columns get
        // (230 - 30) / 2 = 100 each, starting after 10px.
        assert!(close(tds[0].rect.x, 18.0) && close(tds[0].rect.y, 13.0)
            && close(tds[0].rect.width, 100.0),
            "td0 {},{} w{}", tds[0].rect.x, tds[0].rect.y, tds[0].rect.width);
        assert!(close(tds[1].rect.x, 128.0), "td1 x {}", tds[1].rect.x);
        // Height: 5 + row 21.2 + 5.
        let table = named(&doc, &root, "table")[0];
        assert!(close(table.rect.height, 31.2), "table h {}", table.rect.height);
    }

    #[test]
    fn inline_flex_shrink_to_fit() {
        let (doc, root) = lay(
            "<div style=\"width: 300px\"><span style=\"display: inline-flex\"><span style=\"width: 30px; height: 10px\"></span><span style=\"width: 20px; height: 14px\"></span></span> tail</div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        let mut frags = Vec::new();
        text_fragments(div, &mut frags);
        let tail = frags.iter().find(|f| f.text.as_deref() == Some("tail"))
            .expect("tail fragment");
        // inline-flex shrink-wraps its items (30 + 20 = 50), then
        // a space, then "tail" at 8 + 50 + 9.6.
        assert!(close(tail.rect.x, 67.6), "tail x {}", tail.rect.x);
        let spans = named(&doc, &root, "span");
        let container = spans
            .iter()
            .find(|b| b.kind == BoxKind::Block && close(b.rect.width, 50.0))
            .expect("inline-flex container box");
        assert!(close(container.rect.height, 14.0), "h {}", container.rect.height);
    }

    #[test]
    fn table_border_collapse_suppresses_shared_edges() {
        let (doc, root) = lay(
            "<table style=\"border-collapse: collapse; width: 200px; border: 1px solid #000\">
               <tr><td style=\"border: 1px solid #000\">a</td>
                   <td style=\"border: 1px solid #000\">b</td></tr>
             </table>",
            800.0,
        );
        // Two cells share one edge visual with one strip.
        let paint = paint(&root);
        let borders = paint
            .iter()
            .filter(|op| matches!(op, PaintOp::Fill(r, _) if close(r.height, 1.0)
                && (close(r.width, 100.0) || close(r.width, 98.0))))
            .count();
        assert!(borders >= 3, "top strips + bottom: {borders}");
        // Count only the vertical strips that span the cells'
        // inner height (table-level outer strips also have
        // width 1 but are the full table size).
        let tds = named(&doc, &root, "td");
        let inner_h = tds[0].rect.height - 2.0;
        let strips = paint
            .iter()
            .filter(|op| matches!(op, PaintOp::Fill(r, _) if close(r.width, 1.0)
                && close(r.height, inner_h)))
            .count();
        assert_eq!(strips, 3, "shared vertical drawn once, strips {strips}");
        let _ = (&doc, named(&doc, &root, "td"));
    }

    #[test]
    fn sticky_top_clamped_within_container() {
        let (doc, root) = lay(
            "<div style=\"height: 200px\">
               <div style=\"position: sticky; top: 20px; height: 30px\"></div>
               <div style=\"height: 10px\"></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // Natural y=8; the top:20px constraint pushes it to 20.
        // The sibling keeps its natural place (visual-only shift).
        assert!(close(divs[1].rect.y, 20.0), "sticky y {}", divs[1].rect.y);
        assert!(close(divs[2].rect.y, 38.0), "sibling y {}", divs[2].rect.y);
    }

    #[test]
    fn sticky_clamped_to_container_bottom_and_left() {
        let (doc, root) = lay(
            "<div style=\"height: 200px\">
               <div style=\"position: sticky; top: 500px; left: 30px; height: 30px; width: 50px\"></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // top:500 would leave the 200px container: clamped to
        // its bottom edge (8 + 200 - 30). left:30 applies.
        assert!(close(divs[1].rect.y, 178.0), "y {}", divs[1].rect.y);
        assert!(close(divs[1].rect.x, 30.0), "x {}", divs[1].rect.x);
    }

    #[test]
    fn sticky_without_insets_stays_put() {
        let (doc, root) = lay(
            "<div style=\"height: 200px\">
               <div style=\"position: sticky; height: 30px\"></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[1].rect.y, 8.0) && close(divs[1].rect.x, 8.0),
            "pos {},{}", divs[1].rect.x, divs[1].rect.y);
    }

    #[test]
    fn vertical_align_sub_and_super() {
        let (doc, root) = lay(
            "<div style=\"font-size: 20px\">a<span style=\"vertical-align: sub\">b</span>c<span style=\"vertical-align: super\">d</span></div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        let mut frags = Vec::new();
        text_fragments(div, &mut frags);
        let yof = |ch: &str| {
            frags
                .iter()
                .find(|f| f.text.as_deref() == Some(ch))
                .unwrap_or_else(|| panic!("fragment {ch}"))
                .rect
                .y
        };
        // Line height 24px atoms (font 20). super rises 0.35em=7
        // above the baseline: above = 24+7 = 31, below = sub 4.
        // Baseline at 8+31 = 39: a at 15, sub b at 19, super d at 8.
        assert!(close(yof("a"), 15.0), "a y {}", yof("a"));
        assert!(close(yof("b"), 19.0), "b y {}", yof("b"));
        assert!(close(yof("d"), 8.0), "d y {}", yof("d"));
        assert!(close(div.rect.height, 35.0), "div h {}", div.rect.height);
    }

    #[test]
    fn vertical_align_top_and_length_offset() {
        let (doc, root) = lay(
            "<div style=\"font-size: 20px\">x<span style=\"display: inline-block; vertical-align: top; width: 10px; height: 50px\"></span>y</div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        // The 50px top-aligned box grows the line box to 50.
        assert!(close(div.rect.height, 50.0), "div h {}", div.rect.height);
        let span = named(&doc, &root, "span")[0];
        assert!(close(span.rect.y, 8.0) && close(span.rect.height, 50.0),
            "span y{} h{}", span.rect.y, span.rect.height);

        let (doc, root) = lay(
            "<div style=\"font-size: 20px\">a<span style=\"vertical-align: 10px\">b</span></div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        let mut frags = Vec::new();
        text_fragments(div, &mut frags);
        let yof = |ch: &str| {
            frags
                .iter()
                .find(|f| f.text.as_deref() == Some(ch))
                .unwrap_or_else(|| panic!("fragment {ch}"))
                .rect
                .y
        };
        // b raised 10px: above = 34, so a drops to 18, b at 8.
        assert!(close(yof("a"), 18.0), "a y {}", yof("a"));
        assert!(close(yof("b"), 8.0), "b y {}", yof("b"));
    }

    #[test]
    fn float_shrink_to_fit_beside_float() {
        let (doc, root) = lay(
            "<div style=\"width: 200px\">
               <div style=\"float: left; width: 120px; height: 20px\"></div>
               <div style=\"float: left\"><div style=\"width: 150px; height: 10px\"></div></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // Second float prefers 150px but only 80px remain beside
        // the first float: it shrinks to 80 and stays on the row.
        assert!(close(divs[2].rect.width, 80.0), "w {}", divs[2].rect.width);
        assert!(close(divs[2].rect.x, 128.0) && close(divs[2].rect.y, 8.0),
            "pos {},{}", divs[2].rect.x, divs[2].rect.y);
    }

    #[test]
    fn flex_percentage_gap_definite_vs_indefinite() {
        // Indefinite container height: % row-gap computes to 0.
        let (doc, root) = lay(
            "<div style=\"display: flex; flex-direction: column; gap: 10%\">
               <div style=\"height: 10px\"></div>
               <div style=\"height: 10px\"></div>
             </div>",
            800.0,
        );
        let outer = named(&doc, &root, "div")[0];
        let items: Vec<_> = outer.children.iter().filter(|c| c.kind == BoxKind::Block).collect();
        assert!(close(items[1].rect.y, 18.0), "y {}", items[1].rect.y);
        // Definite height 100px: 10% gap = 10px.
        let (doc, root) = lay(
            "<div style=\"display: flex; flex-direction: column; gap: 10%; height: 100px\">
               <div style=\"height: 10px\"></div>
               <div style=\"height: 10px\"></div>
             </div>",
            800.0,
        );
        let outer = named(&doc, &root, "div")[0];
        let items: Vec<_> = outer.children.iter().filter(|c| c.kind == BoxKind::Block).collect();
        assert!(close(items[1].rect.y, 28.0), "y {}", items[1].rect.y);
    }

    #[test]
    fn text_align_center_right_justify() {
        // font 20px -> char width 12; "ab" is 24 wide.
        let (doc, root) = lay(
            "<div style=\"width: 200px; font-size: 20px; text-align: center\">ab</div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        let mut frags = Vec::new();
        text_fragments(div, &mut frags);
        assert!(close(frags[0].rect.x, 96.0), "center x {}", frags[0].rect.x);

        let (doc, root) = lay(
            "<div style=\"width: 200px; font-size: 20px; text-align: right\">ab</div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        let mut frags = Vec::new();
        text_fragments(div, &mut frags);
        assert!(close(frags[0].rect.x, 184.0), "right x {}", frags[0].rect.x);

        // Justify: first line stretches its single gap by the
        // 52px leftover; the last line stays left-aligned.
        let (doc, root) = lay(
            "<div style=\"width: 160px; font-size: 20px; text-align: justify\">aaaa bbbb cccc dddd</div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        let mut frags = Vec::new();
        text_fragments(div, &mut frags);
        let xof = |w: &str| {
            frags
                .iter()
                .find(|f| f.text.as_deref() == Some(w))
                .unwrap_or_else(|| panic!("word {w}"))
                .rect
                .x
        };
        assert!(close(xof("aaaa"), 8.0), "aaaa {}", xof("aaaa"));
        assert!(close(xof("bbbb"), 120.0), "bbbb {}", xof("bbbb"));
        assert!(close(xof("cccc"), 8.0), "cccc {}", xof("cccc"));
        assert!(close(xof("dddd"), 68.0), "dddd {}", xof("dddd"));
    }

    #[test]
    fn center_element_centers_text() {
        let (doc, root) = lay("<center style=\"font-size: 20px\">ab</center>", 800.0);
        let c = named(&doc, &root, "center")[0];
        let mut frags = Vec::new();
        text_fragments(c, &mut frags);
        // Full-width line (784): x = 8 + (784-24)/2 = 388.
        assert!(close(frags[0].rect.x, 388.0), "x {}", frags[0].rect.x);
    }

    #[test]
    fn visibility_hidden_skips_paint_but_keeps_space() {
        let (doc, root) = lay(
            "<p style=\"visibility: hidden; background: #ff0000\">secret</p><p>shown</p>",
            800.0,
        );
        let ps = named(&doc, &root, "p");
        assert!(ps[1].rect.y > ps[0].rect.y, "hidden box keeps its space");
        let ops = paint(&root);
        assert!(
            !ops.iter().any(|op| matches!(op, PaintOp::Fill(_, c) if c.r == 255 && c.g == 0 && c.b == 0)),
            "hidden background painted"
        );
        assert!(
            !ops.iter().any(|op| matches!(op, PaintOp::Text { text, .. } if text == "secret")),
            "hidden text painted"
        );
        assert!(
            ops.iter().any(|op| matches!(op, PaintOp::Text { text, .. } if text == "shown")),
            "visible text missing"
        );
        // A visible child of a hidden parent still paints.
        let (doc, root) = lay(
            "<div style=\"visibility: hidden\"><p style=\"visibility: visible\">kid</p></div>",
            800.0,
        );
        let ops = paint(&root);
        assert!(
            ops.iter().any(|op| matches!(op, PaintOp::Text { text, .. } if text == "kid")),
            "visible child of hidden parent not painted"
        );
    }

    #[test]
    fn line_height_percentage_uses_font_size() {
        let (doc, root) = lay(
            "<p style=\"font-size: 20px; line-height: 150%\">x</p>",
            800.0,
        );
        let p = named(&doc, &root, "p")[0];
        assert!(close(p.rect.height, 30.0), "h {}", p.rect.height);
    }

    #[test]
    fn white_space_nowrap_prewrap_preline() {
        // nowrap: one line despite the narrow container.
        let (doc, root) = lay(
            "<div style=\"width: 60px; white-space: nowrap; font-size: 20px\">aaaa bbbb</div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        assert!(close(div.rect.height, 24.0), "h {}", div.rect.height);
        let mut frags = Vec::new();
        text_fragments(div, &mut frags);
        let bbbb = frags.iter().find(|f| f.text.as_deref() == Some("bbbb")).unwrap();
        assert!(close(bbbb.rect.x, 68.0) && close(bbbb.rect.y, 8.0),
            "bbbb {},{}", bbbb.rect.x, bbbb.rect.y);

        // pre-wrap: spaces preserved (two spaces), wrapping allowed.
        let (doc, root) = lay(
            "<div style=\"white-space: pre-wrap; font-size: 20px\">aa  bb</div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        let mut frags = Vec::new();
        text_fragments(div, &mut frags);
        let bb = frags.iter().find(|f| f.text.as_deref() == Some("bb")).unwrap();
        assert!(close(bb.rect.x, 56.0), "bb x {}", bb.rect.x);

        // pre-line: newline breaks, spaces still collapse.
        let (doc, root) = lay(
            "<div style=\"white-space: pre-line; font-size: 20px\">aa\nbb   cc</div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        assert!(close(div.rect.height, 48.0), "h {}", div.rect.height);
        let mut frags = Vec::new();
        text_fragments(div, &mut frags);
        let bb = frags.iter().find(|f| f.text.as_deref() == Some("bb")).unwrap();
        let cc = frags.iter().find(|f| f.text.as_deref() == Some("cc")).unwrap();
        assert!(close(bb.rect.y, 32.0) && close(cc.rect.y, bb.rect.y),
            "bb y {} cc y {}", bb.rect.y, cc.rect.y);
    }

    #[test]
    fn pre_preferred_width_uses_longest_line() {
        let (doc, root) = lay(
            "<div style=\"float: left\"><pre style=\"margin: 0\">ab\nabcd</pre></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // Shrink-to-fit: 4 chars * 9.6 (font 16).
        assert!(close(divs[0].rect.width, 38.4), "w {}", divs[0].rect.width);
    }

    #[test]
    fn replaced_element_ratio_and_minmax() {
        // width/height attributes give a 2:1 ratio; a CSS width
        // scales the height to preserve it.
        let (doc, root) = lay(
            "<div><img width=\"200\" height=\"100\" style=\"width: 400px\"></div>",
            800.0,
        );
        let img = named(&doc, &root, "img")[0];
        assert!(close(img.rect.width, 400.0) && close(img.rect.height, 200.0),
            "scaled {}x{}", img.rect.width, img.rect.height);
        // CSS height only: width derives from the ratio.
        let (doc, root) = lay(
            "<div><img width=\"200\" height=\"100\" style=\"height: 50px\"></div>",
            800.0,
        );
        let img = named(&doc, &root, "img")[0];
        assert!(close(img.rect.width, 100.0) && close(img.rect.height, 50.0),
            "h-derived {}x{}", img.rect.width, img.rect.height);
        // min/max clamping applies to replaced elements too.
        let (doc, root) = lay(
            "<div><img style=\"width: 400px; max-width: 200px; height: 90px\"></div>",
            800.0,
        );
        let img = named(&doc, &root, "img")[0];
        assert!(close(img.rect.width, 200.0), "clamped w {}", img.rect.width);
    }

    #[test]
    fn inline_block_aligns_by_content_baseline() {
        // Inside the inline-block (font 20): "b" is sub, so its
        // line box is 28 tall with the baseline 24 from the top
        // (4px of descent below). Beside 40px text (line-height
        // 48), baseline alignment puts the inline-block at
        // y=32; bottom-margin alignment would put it at y=28.
        let (doc, root) = lay(
            "<div style=\"font-size: 40px\">x<span style=\"display: inline-block; font-size: 20px\">a<span style=\"vertical-align: sub\">b</span></span>y</div>",
            800.0,
        );
        let div = named(&doc, &root, "div")[0];
        let spans = named(&doc, &root, "span");
        assert!(close(spans[0].rect.y, 32.0), "ib y {}", spans[0].rect.y);
        assert!(close(spans[0].rect.height, 28.0), "ib h {}", spans[0].rect.height);
        assert!(close(div.rect.height, 52.0), "div h {}", div.rect.height);
    }

    #[test]
    fn flex_align_content_row() {
        // Three 30px lines in a 200px container: space-between
        // puts 55px between lines.
        let (doc, root) = lay(
            "<div style=\"display: flex; flex-wrap: wrap; align-content: space-between; width: 200px; height: 200px\">
               <div style=\"width: 120px; height: 30px\"></div>
               <div style=\"width: 120px; height: 30px\"></div>
               <div style=\"width: 120px; height: 30px\"></div>
             </div>",
            800.0,
        );
        let outer = named(&doc, &root, "div")[0];
        let items: Vec<_> = outer.children.iter().filter(|c| c.kind == BoxKind::Block).collect();
        assert!(close(items[0].rect.y, 8.0) && close(items[1].rect.y, 93.0)
            && close(items[2].rect.y, 178.0),
            "ys {} {} {}", items[0].rect.y, items[1].rect.y, items[2].rect.y);

        // Stretch: lines grow equally (30 + 110/3) and an
        // auto-height item stretches to its line cross size.
        let (doc, root) = lay(
            "<div style=\"display: flex; flex-wrap: wrap; align-content: stretch; width: 200px; height: 200px\">
               <div style=\"width: 120px\"><div style=\"height: 30px\"></div></div>
               <div style=\"width: 120px\"><div style=\"height: 30px\"></div></div>
               <div style=\"width: 120px\"><div style=\"height: 30px\"></div></div>
             </div>",
            800.0,
        );
        let outer = named(&doc, &root, "div")[0];
        let items: Vec<_> = outer.children.iter().filter(|c| c.kind == BoxKind::Block).collect();
        assert!(close(items[1].rect.y, 74.6667), "y1 {}", items[1].rect.y);
        assert!(close(items[0].rect.height, 66.6667), "h0 {}", items[0].rect.height);

        // Single-line container: the line takes the container
        // cross size, so a stretched item fills the height.
        let (doc, root) = lay(
            "<div style=\"display: flex; height: 200px\">
               <div style=\"width: 50px\"><div style=\"height: 30px\"></div></div>
             </div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[1].rect.height, 200.0), "single-line h {}", divs[1].rect.height);
    }

    #[test]
    fn flex_align_content_column_wrap() {
        let (doc, root) = lay(
            "<div style=\"display: flex; flex-direction: column; flex-wrap: wrap; align-content: space-between; height: 60px; width: 200px\">
               <div style=\"height: 30px; width: 50px\"></div>
               <div style=\"height: 30px; width: 50px\"></div>
               <div style=\"height: 30px; width: 70px\"></div>
             </div>",
            800.0,
        );
        let outer = named(&doc, &root, "div")[0];
        let items: Vec<_> = outer.children.iter().filter(|c| c.kind == BoxKind::Block).collect();
        // Columns are 50 + 70 wide; the 80px leftover goes
        // between them, so column 2 starts at 8 + 50 + 80.
        assert!(close(items[2].rect.x, 138.0), "x2 {}", items[2].rect.x);
    }

    #[test]
    fn grid_auto_fill_repeat() {
        let items = "<div style=\"height: 10px\"></div>".repeat(6);
        let (doc, root) = lay(
            &format!(
                "<div style=\"display: grid; grid-template-columns: repeat(auto-fill, 40px); width: 200px\">{items}</div>"
            ),
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // floor(200/40) = 5 tracks: item 5 (index 5) wraps to row 2.
        assert!(close(divs[5].rect.x, 168.0) && close(divs[5].rect.y, 8.0),
            "item4 {},{}", divs[5].rect.x, divs[5].rect.y);
        assert!(close(divs[6].rect.x, 8.0) && close(divs[6].rect.y, 18.0),
            "item5 {},{}", divs[6].rect.x, divs[6].rect.y);

        // minmax(min, fr): count from the minimum, fr shares leftover.
        let (doc, root) = lay(
            &format!(
                "<div style=\"display: grid; grid-template-columns: repeat(auto-fill, minmax(40px, 1fr)); width: 200px\">{items}</div>"
            ),
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[5].rect.width, 40.0), "fr w {}", divs[5].rect.width);
        assert!(close(divs[6].rect.y, 18.0), "fr wrap y {}", divs[6].rect.y);
    }

    #[test]
    fn table_border_collapse_thicker_border_wins() {
        // Vertical edge: 4px red (left) beats 1px blue (right).
        let (doc, root) = lay(
            "<table style=\"border-collapse: collapse; width: 200px\">
               <tr><td style=\"border: 4px solid #ff0000\">a</td>
                   <td style=\"border: 1px solid #0000ff\">b</td></tr>
             </table>",
            800.0,
        );
        let ops = paint(&root);
        let is_red = |c: &Color| c.r == 255 && c.g == 0 && c.b == 0;
        let is_blue = |c: &Color| c.r == 0 && c.g == 0 && c.b == 255;
        assert!(
            ops.iter().any(|op| matches!(op, PaintOp::Fill(r, c) if close(r.width, 4.0) && r.height > 10.0 && is_red(c))),
            "thick red shared strip missing"
        );
        let tds = named(&doc, &root, "td");
        assert!(
            !ops.iter().any(|op| matches!(op, PaintOp::Fill(r, c) if close(r.width, 1.0) && r.height > 10.0 && is_blue(c) && close(r.x, tds[1].rect.x))),
            "thin blue shared strip drawn despite losing"
        );
        // Horizontal edge: 3px red (top row) beats 1px blue.
        let (doc, root) = lay(
            "<table style=\"border-collapse: collapse; width: 100px\">
               <tr><td style=\"border: 3px solid #ff0000\">a</td></tr>
               <tr><td style=\"border: 1px solid #0000ff\">b</td></tr>
             </table>",
            800.0,
        );
        let ops = paint(&root);
        let red_strips = ops
            .iter()
            .filter(|op| matches!(op, PaintOp::Fill(r, c) if r.height <= 3.01 && r.width > 50.0 && is_red(c)))
            .count();
        assert_eq!(red_strips, 2, "top + shared red strips, ops {ops:?}");
    }

    #[test]
    fn list_markers_bullets_and_numbering() {
        let (doc, root) = lay("<ul><li>one</li><li>two</li></ul>", 800.0);
        let ops = paint(&root);
        let bullet = |op: &PaintOp| matches!(op, PaintOp::Text { text, .. } if text == "\u{2022}");
        assert_eq!(ops.iter().filter(|op| bullet(op)).count(), 2, "bullets: {ops:?}");
        let lis = named(&doc, &root, "li");
        // Content unaffected: li box starts after ul's 40px padding.
        assert!(close(lis[0].rect.x, 48.0), "li x {}", lis[0].rect.x);
        // Marker sits left of the content box (48 - 9.6 - 5.6).
        let mx = ops.iter().find_map(|op| match op {
            PaintOp::Text { rect, text, .. } if text == "\u{2022}" => Some(rect.x),
            _ => None,
        }).unwrap();
        assert!(close(mx, 32.8), "marker x {mx}");

        let (doc, root) = lay("<ol><li>a</li><li>b</li><li>c</li></ol>", 800.0);
        let ops = paint(&root);
        for label in ["1.", "2.", "3."] {
            assert!(
                ops.iter().any(|op| matches!(op, PaintOp::Text { text, .. } if text == label)),
                "missing label {label}"
            );
        }

        let (doc, root) = lay(
            "<ul style=\"list-style: none\"><li>x</li></ul><ol style=\"list-style-type: lower-alpha\"><li>a</li><li>b</li></ol>",
            800.0,
        );
        let ops = paint(&root);
        assert!(
            !ops.iter().any(|op| bullet(op)),
            "list-style:none still drew a bullet"
        );
        assert!(ops.iter().any(|op| matches!(op, PaintOp::Text { text, .. } if text == "b.")));
    }

    #[test]
    fn overflow_hidden_clips_descendants() {
        let (doc, root) = lay(
            "<div style=\"overflow: hidden; width: 100px; height: 50px; background: #00ff00\"><div style=\"height: 300px; background: #ff0000\"></div></div>",
            800.0,
        );
        let ops = paint(&root);
        let save_i = ops.iter().position(|op| matches!(op, PaintOp::Save)).expect("save");
        let clip_i = ops.iter().position(|op| matches!(op, PaintOp::Clip(_))).expect("clip");
        let restore_i = ops.iter().position(|op| matches!(op, PaintOp::Restore)).expect("restore");
        assert!(save_i < clip_i && clip_i < restore_i, "S C R order: {ops:?}");
        let red_between = ops[clip_i + 1..restore_i]
            .iter()
            .any(|op| matches!(op, PaintOp::Fill(_, c) if c.r == 255));
        assert!(red_between, "child fill inside clip: {ops:?}");
        match &ops[clip_i] {
            PaintOp::Clip(r) => assert!(
                close(r.x, 8.0) && close(r.y, 8.0) && close(r.width, 100.0) && close(r.height, 50.0),
                "clip rect {r:?}"
            ),
            _ => unreachable!(),
        }
    }

    #[test]
    fn box_sizing_border_box() {
        // Border-box: width includes padding+border.
        let (doc, root) = lay(
            "<div style=\"box-sizing: border-box; width: 200px; padding: 10px; border-width: 5px; background: #ff0000\">x</div>",
            800.0,
        );
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.width, 200.0), "bb width {}", d.rect.width);
        // Content-box control: 200 + 20 padding + 10 border.
        let (doc, root) = lay(
            "<div style=\"width: 200px; padding: 10px; border-width: 5px; background: #ff0000\">x</div>",
            800.0,
        );
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.width, 230.0), "cb width {}", d.rect.width);

        // Border-box height; a 50% child resolves against the
        // content height (100 - 20 - 10 = 70 -> 35).
        let (doc, root) = lay(
            "<div style=\"box-sizing: border-box; height: 100px; padding: 10px; border-width: 5px\"><div style=\"height: 50%; background: #00ff00\"></div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[0].rect.height, 100.0), "bb height {}", divs[0].rect.height);
        assert!(close(divs[1].rect.height, 35.0), "pct child height {}", divs[1].rect.height);

        // min-height in border-box space.
        let (doc, root) = lay(
            "<div style=\"box-sizing: border-box; min-height: 80px; padding: 10px; border-width: 5px\"></div>",
            800.0,
        );
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.height, 80.0), "bb min-height {}", d.rect.height);

        // Flex items: border-box width is the basis size.
        let (doc, root) = lay(
            "<div style=\"display: flex\"><div style=\"box-sizing: border-box; width: 100px; padding: 10px; border-width: 5px; background: #ff0000\">a</div><div style=\"width: 50px\">b</div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[1].rect.width, 100.0), "flex bb item width {}", divs[1].rect.width);
        assert!(close(divs[2].rect.x, 108.0), "flex second item x {}", divs[2].rect.x);

        // Grid items: specified border-box width stays 60.
        let (doc, root) = lay(
            "<div style=\"display: grid; grid-template-columns: 100px 100px\"><div style=\"box-sizing: border-box; width: 60px; padding: 10px; background: #ff0000\">a</div><div>b</div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[1].rect.width, 60.0), "grid bb item width {}", divs[1].rect.width);
    }

    #[test]
    fn text_transform_and_spacing() {
        let text_of = |ops: &[PaintOp]| -> Vec<String> {
            ops.iter()
                .filter_map(|op| match op {
                    PaintOp::Text { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let (_, root) = lay("<p style=\"text-transform: uppercase\">hello World</p>", 800.0);
        let texts = text_of(&paint(&root));
        assert!(texts.contains(&"HELLO".to_string()), "upper: {texts:?}");
        assert!(texts.contains(&"WORLD".to_string()), "upper: {texts:?}");

        let (_, root) = lay("<p style=\"text-transform: capitalize\">hello world</p>", 800.0);
        let texts = text_of(&paint(&root));
        assert!(texts.contains(&"Hello".to_string()), "cap: {texts:?}");
        assert!(texts.contains(&"World".to_string()), "cap: {texts:?}");

        let (_, root) = lay("<p style=\"text-transform: lowercase\">ABC Def</p>", 800.0);
        let texts = text_of(&paint(&root));
        assert!(texts.contains(&"abc".to_string()), "lower: {texts:?}");
        assert!(texts.contains(&"def".to_string()), "lower: {texts:?}");

        // letter-spacing 10px: char advance 9.6 + 10 = 19.6;
        // "ab" ends at 8 + 39.2, space 19.6, so "cd" starts 66.8.
        let (_, root) = lay("<p style=\"letter-spacing: 10px\">ab cd</p>", 800.0);
        let ops = paint(&root);
        let cd_x = ops.iter().find_map(|op| match op {
            PaintOp::Text { rect, text, .. } if text == "cd" => Some(rect.x),
            _ => None,
        }).expect("cd op");
        assert!(close(cd_x, 66.8), "letter-spacing cd x {cd_x}");

        // word-spacing 20px: space advance 9.6 + 20 = 29.6;
        // "b" starts at 8 + 9.6 + 29.6 = 47.2.
        let (_, root) = lay("<p style=\"word-spacing: 20px\">a b</p>", 800.0);
        let ops = paint(&root);
        let b_x = ops.iter().find_map(|op| match op {
            PaintOp::Text { rect, text, .. } if text == "b" => Some(rect.x),
            _ => None,
        }).expect("b op");
        assert!(close(b_x, 47.2), "word-spacing b x {b_x}");
    }

    #[test]
    fn text_indent_first_line_only() {
        let word_x = |ops: &[PaintOp], word: &str| -> f64 {
            ops.iter()
                .find_map(|op| match op {
                    PaintOp::Text { rect, text, .. } if text == word => Some(rect.x),
                    _ => None,
                })
                .unwrap_or(-1.0)
        };
        // 30px indent in a 100px box: line 1 starts at 8+30;
        // "aaaa bbbb" no longer fits (38.4+9.6+38.4 > 70), so
        // "bbbb" wraps to an unindented second line at x=8.
        let (_, root) = lay(
            "<div style=\"width: 100px; text-indent: 30px\">aaaa bbbb cccc</div>",
            800.0,
        );
        let ops = paint(&root);
        assert!(close(word_x(&ops, "aaaa"), 38.0), "aaaa x {}", word_x(&ops, "aaaa"));
        assert!(close(word_x(&ops, "bbbb"), 8.0), "bbbb x {}", word_x(&ops, "bbbb"));

        // Percentage indent resolves against the containing
        // block width (25% of 200 = 50 -> x 58).
        let (_, root) = lay(
            "<div style=\"width: 200px; text-indent: 25%\">x</div>",
            800.0,
        );
        let ops = paint(&root);
        assert!(close(word_x(&ops, "x"), 58.0), "pct indent x {}", word_x(&ops, "x"));

        // A preceding block child consumes the first-line
        // indent: the later run starts flush.
        let (_, root) = lay(
            "<div style=\"text-indent: 40px\"><p>block</p>tail</div>",
            800.0,
        );
        let ops = paint(&root);
        assert!(close(word_x(&ops, "tail"), 8.0), "tail x {}", word_x(&ops, "tail"));
    }

    #[test]
    fn overflow_wrap_breaks_long_words() {
        let texts = |ops: &[PaintOp]| -> Vec<(String, f64)> {
            ops.iter()
                .filter_map(|op| match op {
                    PaintOp::Text { rect, text, .. } => Some((text.clone(), rect.y)),
                    _ => None,
                })
                .collect()
        };
        // 20 chars at 9.6px = 192px in a 100px box: chunks of
        // 10 chars (96px) on two lines.
        let (_, root) = lay(
            "<div style=\"width: 100px; overflow-wrap: break-word\">aaaaaaaaaaaaaaaaaaaa</div>",
            800.0,
        );
        let ts = texts(&paint(&root));
        let chunks: Vec<&(String, f64)> = ts.iter().filter(|(t, _)| t.starts_with('a')).collect();
        assert_eq!(chunks.len(), 2, "chunks: {ts:?}");
        assert!(chunks.iter().all(|(t, _)| t.chars().count() == 10), "chunk sizes: {ts:?}");
        assert!(close(chunks[1].1 - chunks[0].1, 19.2), "line gap: {ts:?}");

        // Control: without overflow-wrap the word stays whole
        // and overflows on one line.
        let (_, root) = lay("<div style=\"width: 100px\">aaaaaaaaaaaaaaaaaaaa</div>", 800.0);
        let ts = texts(&paint(&root));
        assert_eq!(
            ts.iter().filter(|(t, _)| t.chars().count() == 20).count(),
            1,
            "unbroken word: {ts:?}"
        );

        // word-break: break-all behaves the same here.
        let (_, root) = lay(
            "<div style=\"width: 100px; word-break: break-all\">aaaaaaaaaaaaaaaaaaaa</div>",
            800.0,
        );
        let ts = texts(&paint(&root));
        assert_eq!(
            ts.iter().filter(|(t, _)| t.chars().count() == 10).count(),
            2,
            "break-all chunks: {ts:?}"
        );
    }

    #[test]
    fn text_overflow_ellipsis() {
        let texts = |ops: &[PaintOp]| -> Vec<String> {
            ops.iter()
                .filter_map(|op| match op {
                    PaintOp::Text { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        // 20 chars (192px) in a 100px clipped nowrap box:
        // 9 chars (86.4px) fit beside the ellipsis (9.6px).
        let (_, root) = lay(
            "<div style=\"width: 100px; overflow: hidden; white-space: nowrap; text-overflow: ellipsis\">aaaaaaaaaaaaaaaaaaaa</div>",
            800.0,
        );
        let ts = texts(&paint(&root));
        assert!(ts.contains(&"aaaaaaaaa".to_string()), "truncated: {ts:?}");
        assert!(ts.contains(&"\u{2026}".to_string()), "ellipsis: {ts:?}");
        assert!(!ts.iter().any(|t| t.chars().count() == 20), "full word: {ts:?}");

        // Without overflow:hidden there is no ellipsis (the
        // text simply overflows visibly).
        let (_, root) = lay(
            "<div style=\"width: 100px; white-space: nowrap; text-overflow: ellipsis\">aaaaaaaaaaaaaaaaaaaa</div>",
            800.0,
        );
        let ts = texts(&paint(&root));
        assert!(ts.iter().any(|t| t.chars().count() == 20), "visible overflow: {ts:?}");
        assert!(!ts.contains(&"\u{2026}".to_string()), "no ellipsis: {ts:?}");
    }

    #[test]
    fn opacity_accumulates_as_group_alpha() {
        let (_, root) = lay(
            "<div style=\"opacity: 0.5; background: #ff0000\">x</div>",
            800.0,
        );
        let ops = paint(&root);
        assert!(
            ops.iter().any(|op| matches!(op, PaintOp::Fill(_, c) if c.r == 255 && c.a == 128)),
            "bg alpha: {ops:?}"
        );
        assert!(
            ops.iter().any(|op| matches!(op, PaintOp::Text { color, .. } if color.a == 128)),
            "text alpha: {ops:?}"
        );
        // Nested groups multiply: 0.5 * 0.5 = 0.25 -> 64.
        let (_, root) = lay(
            "<div style=\"opacity: 0.5\"><div style=\"opacity: 0.5; background: #00ff00\">y</div></div>",
            800.0,
        );
        let ops = paint(&root);
        assert!(
            ops.iter().any(|op| matches!(op, PaintOp::Fill(_, c) if c.g == 255 && c.a == 64)),
            "nested alpha: {ops:?}"
        );
        // Default is fully opaque.
        let (_, root) = lay("<div style=\"background: #ff0000\">z</div>", 800.0);
        let ops = paint(&root);
        assert!(
            ops.iter().all(|op| match op {
                PaintOp::Fill(_, c) => c.a == 255,
                PaintOp::Text { color, .. } => color.a == 255,
                _ => true,
            }),
            "default opaque: {ops:?}"
        );
    }

    #[test]
    fn aspect_ratio_transfers_width_to_height() {
        let (doc, root) = lay("<div style=\"width: 200px; aspect-ratio: 2\"></div>", 800.0);
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.width, 200.0) && close(d.rect.height, 100.0), "ratio 2: {d:?}");

        // Ratio is in box-sizing space: border-box width 220
        // -> border-box height 110 (padding included).
        let (doc, root) = lay(
            "<div style=\"box-sizing: border-box; width: 220px; padding: 10px; aspect-ratio: 2\"></div>",
            800.0,
        );
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.width, 220.0) && close(d.rect.height, 110.0), "bb ratio: {d:?}");

        // `auto 16/9`: 160 wide -> 90 high.
        let (doc, root) = lay("<div style=\"width: 160px; aspect-ratio: auto 16/9\"></div>", 800.0);
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.height, 90.0), "auto 16/9 height {}", d.rect.height);

        // The derived height is definite for percentage
        // children (50% of 100 = 50).
        let (doc, root) = lay(
            "<div style=\"width: 200px; aspect-ratio: 2\"><div style=\"height: 50%; background: #00ff00\"></div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[1].rect.height, 50.0), "pct child {}", divs[1].rect.height);

        // Definite height + auto width: block width still
        // fills the container (ratio does not shrink it).
        let (doc, root) = lay("<div style=\"height: 50px; aspect-ratio: 2\"></div>", 800.0);
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.width, 784.0) && close(d.rect.height, 50.0), "fill width: {d:?}");
    }

    #[test]
    fn flex_base_clamped_by_min_max() {
        // min-width 90 widens each 60px basis, so the third
        // item wraps to a second line in a 200px container.
        let (doc, root) = lay(
            "<div style=\"display: flex; flex-wrap: wrap; width: 200px\"><div style=\"width: 60px; min-width: 90px; background: #ff0000\">a</div><div style=\"width: 60px; min-width: 90px\">b</div><div style=\"width: 60px; min-width: 90px\">c</div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[1].rect.width, 90.0), "item1 w {}", divs[1].rect.width);
        assert!(close(divs[3].rect.width, 90.0), "item3 w {}", divs[3].rect.width);
        assert!(divs[3].rect.y > divs[1].rect.y + 1.0, "item3 wrapped: y {} vs {}", divs[3].rect.y, divs[1].rect.y);

        // Column direction: min-height clamps the base.
        let (doc, root) = lay(
            "<div style=\"display: flex; flex-direction: column; height: 200px\"><div style=\"height: 50px; min-height: 120px\">a</div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[1].rect.height, 120.0), "col min-height {}", divs[1].rect.height);
    }

    #[test]
    fn line_clamp_limits_lines_with_ellipsis() {
        let texts = |ops: &[PaintOp]| -> Vec<String> {
            ops.iter()
                .filter_map(|op| match op {
                    PaintOp::Text { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        // 100px box, 38.4px words: two words per line.
        let (doc, root) = lay(
            "<div style=\"width: 100px; line-clamp: 2\">aaaa bbbb cccc dddd eeee ffff</div>",
            800.0,
        );
        let ops = paint(&root);
        let ts = texts(&ops);
        assert!(ts.contains(&"dddd".to_string()), "clamp2 words: {ts:?}");
        assert!(ts.contains(&"\u{2026}".to_string()), "clamp2 ellipsis: {ts:?}");
        assert!(!ts.contains(&"eeee".to_string()), "clamped away: {ts:?}");
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.height, 38.4), "clamp2 height {}", d.rect.height);

        // Clamp 1: only the first line, ellipsized.
        let (doc, root) = lay(
            "<div style=\"width: 100px; line-clamp: 1\">aaaa bbbb cccc dddd</div>",
            800.0,
        );
        let ts = texts(&paint(&root));
        assert!(ts.contains(&"bbbb".to_string()), "clamp1 words: {ts:?}");
        assert!(ts.contains(&"\u{2026}".to_string()), "clamp1 ellipsis: {ts:?}");
        assert!(!ts.contains(&"cccc".to_string()), "clamped away: {ts:?}");
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.height, 19.2), "clamp1 height {}", d.rect.height);

        // Content that fits within the clamp: no ellipsis.
        let (_, root) = lay(
            "<div style=\"width: 100px; line-clamp: 2\">aaaa bbbb</div>",
            800.0,
        );
        let ts = texts(&paint(&root));
        assert!(!ts.contains(&"\u{2026}".to_string()), "fits: {ts:?}");

        // Unclamped control: three lines, no ellipsis.
        let (doc, root) = lay(
            "<div style=\"width: 100px\">aaaa bbbb cccc dddd eeee ffff</div>",
            800.0,
        );
        let ts = texts(&paint(&root));
        assert!(ts.contains(&"ffff".to_string()), "control words: {ts:?}");
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.height, 57.6), "control height {}", d.rect.height);
    }

    #[test]
    fn generated_content_before_after() {
        let texts = |ops: &[PaintOp]| -> Vec<String> {
            ops.iter()
                .filter_map(|op| match op {
                    PaintOp::Text { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let word_x = |ops: &[PaintOp], word: &str| -> f64 {
            ops.iter()
                .find_map(|op| match op {
                    PaintOp::Text { rect, text, .. } if text == word => Some(rect.x),
                    _ => None,
                })
                .unwrap_or(-1.0)
        };
        // Inline element: ::before/::after wrap the text.
        let (_, root) = lay(
            "<style>.q::before { content: \"\u{ab} \" } .q::after { content: \" \u{bb}\" }</style><p><span class=\"q\">word</span></p>",
            800.0,
        );
        let ops = paint(&root);
        let ts = texts(&ops);
        assert!(ts.contains(&"\u{ab}".to_string()), "before: {ts:?}");
        assert!(ts.contains(&"\u{bb}".to_string()), "after: {ts:?}");
        assert!(
            word_x(&ops, "\u{ab}") < word_x(&ops, "word")
                && word_x(&ops, "word") < word_x(&ops, "\u{bb}"),
            "order around word"
        );

        // Block container ::before precedes its first run.
        let (_, root) = lay(
            "<style>.b::before { content: \"B \" }</style><p class=\"b\">text</p>",
            800.0,
        );
        let ops = paint(&root);
        assert!(word_x(&ops, "B") < word_x(&ops, "text"), "block before order");

        // Empty container still generates content.
        let (doc, root) = lay(
            "<style>.e::before { content: \"hi\" }</style><p class=\"e\"></p>",
            800.0,
        );
        let ts = texts(&paint(&root));
        assert!(ts.contains(&"hi".to_string()), "empty container: {ts:?}");
        let p = named(&doc, &root, "p")[0];
        assert!(close(p.rect.height, 19.2), "empty p height {}", p.rect.height);

        // attr() and the legacy single-colon spelling.
        let (_, root) = lay(
            "<style>.a:after { content: attr(data-x) }</style><p><span class=\"a\" data-x=\"42\">v</span></p>",
            800.0,
        );
        let ts = texts(&paint(&root));
        assert!(ts.contains(&"42".to_string()), "attr: {ts:?}");

        // Semicolons inside strings survive declaration parsing.
        let (_, root) = lay(
            "<style>.s::before { content: \";\" }</style><p><span class=\"s\">x</span></p>",
            800.0,
        );
        let ts = texts(&paint(&root));
        assert!(ts.contains(&";".to_string()), "semicolon: {ts:?}");

        // content: none and display: none suppress generation.
        let (_, root) = lay(
            "<style>.n::before { content: none } .d::before { content: \"X\"; display: none }</style><p><span class=\"n d\">x</span></p>",
            800.0,
        );
        let ts = texts(&paint(&root));
        assert!(!ts.contains(&"X".to_string()), "suppressed: {ts:?}");

        // Specificity: p.t::before beats .t::before.
        let (_, root) = lay(
            "<style>.t::before { content: \"low\" } p.t::before { content: \"high\" }</style><p class=\"t\">x</p>",
            800.0,
        );
        let ts = texts(&paint(&root));
        assert!(
            ts.contains(&"high".to_string()) && !ts.contains(&"low".to_string()),
            "specificity: {ts:?}"
        );
    }

    #[test]
    fn transform_translate_shifts_paint_only() {
        // Layout position is unchanged (visual offset only):
        // the following sibling does not move.
        let (doc, root) = lay(
            "<div style=\"width: 100px; height: 50px; background: #ff0000; transform: translate(10px, 20px)\"></div><div style=\"height: 10px; background: #00ff00\"></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        assert!(close(divs[0].rect.x, 8.0) && close(divs[0].rect.y, 8.0), "layout rect stays: {divs:?}");
        assert!(close(divs[1].rect.y, 58.0), "sibling unaffected y {}", divs[1].rect.y);
        let ops = paint(&root);
        assert!(
            ops.iter().any(|op| matches!(op, PaintOp::Fill(r, c) if c.r == 255 && close(r.x, 18.0) && close(r.y, 28.0))),
            "painted shifted: {ops:?}"
        );

        // Percentages resolve against the border box
        // (50% of 200 = 100), and offsets accumulate through
        // nesting (parent 5 + child 5 = 10).
        let (doc, root) = lay(
            "<div style=\"width: 200px\"><div style=\"transform: translate(50%, 0)\"><div style=\"height: 10px; background: #ff0000\"></div></div></div>",
            800.0,
        );
        let ops = paint(&root);
        assert!(
            ops.iter().any(|op| matches!(op, PaintOp::Fill(r, c) if c.r == 255 && close(r.x, 108.0))),
            "pct translate paint x: {ops:?}"
        );
        let _ = doc;

        let (_, root) = lay(
            "<div style=\"transform: translateX(5px)\"><div style=\"transform: translateX(5px); height: 10px; background: #ff0000\"></div></div>",
            800.0,
        );
        let ops = paint(&root);
        assert!(
            ops.iter().any(|op| matches!(op, PaintOp::Fill(r, c) if c.r == 255 && close(r.x, 18.0))),
            "nested translate accumulate: {ops:?}"
        );
    }

    #[test]
    fn cjk_text_breaks_between_characters() {
        let texts = |ops: &[PaintOp]| -> Vec<String> {
            ops.iter()
                .filter_map(|op| match op {
                    PaintOp::Text { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        // Six ideographs at 9.6px in a 30px box: three per
        // line (28.8px), so the div is two lines tall with
        // one paint op per character.
        let (doc, root) = lay("<div style=\"width: 30px\">\u{4f60}\u{597d}\u{4e16}\u{754c}\u{670b}\u{53cb}</div>", 800.0);
        let ops = paint(&root);
        let ts = texts(&ops);
        assert_eq!(ts.len(), 6, "per-char ops: {ts:?}");
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.height, 38.4), "cjk height {}", d.rect.height);

        // Mixed script: breaks at the latin/CJK boundaries
        // ("ab" | CJK | CJK | "cd").
        let (doc, root) = lay("<div style=\"width: 30px\">ab\u{4f60}\u{597d}cd</div>", 800.0);
        let ts = texts(&paint(&root));
        assert!(ts.contains(&"ab".to_string()), "mixed: {ts:?}");
        assert!(ts.contains(&"cd".to_string()), "mixed: {ts:?}");
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.height, 38.4), "mixed height {}", d.rect.height);

        // word-break: keep-all suppresses the breaks.
        let (doc, root) = lay(
            "<div style=\"width: 30px; word-break: keep-all\">\u{4f60}\u{597d}\u{4e16}\u{754c}\u{670b}\u{53cb}</div>",
            800.0,
        );
        let ops = paint(&root);
        let ts = texts(&ops);
        assert_eq!(ts.len(), 1, "keep-all single word: {ts:?}");
        let d = named(&doc, &root, "div")[0];
        assert!(close(d.rect.height, 19.2), "keep-all height {}", d.rect.height);
    }

    #[test]
    fn img_placeholder_paints_alt_and_gray_box() {
        let (_, root) = lay("<img alt=\"cat\" width=\"100\" height=\"50\">", 800.0);
        let ops = paint(&root);
        assert!(
            ops.iter().any(|op| matches!(op, PaintOp::Text { text, .. } if text == "cat")),
            "alt text: {ops:?}"
        );
        assert!(
            ops.iter().any(|op| matches!(op, PaintOp::Fill(r, c) if c.r == 238 && close(r.width, 100.0) && close(r.height, 50.0))),
            "gray placeholder: {ops:?}"
        );

        // An explicit CSS background wins over the placeholder.
        let (_, root) = lay(
            "<img alt=\"cat\" width=\"100\" height=\"50\" style=\"background: #ff0000\">",
            800.0,
        );
        let ops = paint(&root);
        assert!(
            ops.iter().any(|op| matches!(op, PaintOp::Fill(_, c) if c.r == 255 && c.g == 0)),
            "css bg kept: {ops:?}"
        );
        assert!(
            !ops.iter().any(|op| matches!(op, PaintOp::Fill(_, c) if c.r == 238)),
            "no gray override: {ops:?}"
        );

        // No alt: placeholder box only, no text op.
        let (_, root) = lay("<img width=\"10\" height=\"10\">", 800.0);
        let ops = paint(&root);
        assert!(
            !ops.iter().any(|op| matches!(op, PaintOp::Text { .. })),
            "no alt text: {ops:?}"
        );
    }

    #[test]
    fn link_paint_ops_carry_href() {
        let links = |ops: &[PaintOp]| -> Vec<(Rect, String)> {
            ops.iter()
                .filter_map(|op| match op {
                    PaintOp::Link(r, u) => Some((*r, u.clone())),
                    _ => None,
                })
                .collect()
        };
        let (_, root) = lay("<p><a href=\"https://example.com/x\">link</a> plain</p>", 800.0);
        let ls = links(&paint(&root));
        assert_eq!(ls.len(), 1, "one link: {ls:?}");
        assert_eq!(ls[0].1, "https://example.com/x");
        assert!(close(ls[0].0.x, 8.0) && close(ls[0].0.width, 38.4), "link rect: {ls:?}");

        // Nested inline elements inherit the link.
        let (_, root) = lay("<p><a href=\"/in\"><span>nested</span></a></p>", 800.0);
        let ls = links(&paint(&root));
        assert_eq!(ls.len(), 1, "nested link: {ls:?}");
        assert_eq!(ls[0].1, "/in");

        // Linked image (no alt) still gets a clickable area.
        let (_, root) = lay("<p><a href=\"https://example.com/i\"><img width=\"10\" height=\"10\"></a></p>", 800.0);
        let ls = links(&paint(&root));
        assert_eq!(ls.len(), 1, "img link: {ls:?}");

        // Block-level anchor (display:block): the laid-out
        // subtree is stamped with the href.
        let (_, root) = lay(
            "<p><a href=\"https://example.com/b\" style=\"display:block\">blocky</a></p>",
            800.0,
        );
        let ls = links(&paint(&root));
        assert_eq!(ls.len(), 1, "block link: {ls:?}");
        assert_eq!(ls[0].1, "https://example.com/b");

        // Inline-block inside an inline anchor inherits it.
        let (_, root) = lay(
            "<p><a href=\"https://example.com/c\"><span style=\"display:inline-block\">ib</span></a></p>",
            800.0,
        );
        let ls = links(&paint(&root));
        assert_eq!(ls.len(), 1, "inline-block link: {ls:?}");
        assert_eq!(ls[0].1, "https://example.com/c");

        // Plain text: no link ops.
        let (_, root) = lay("<p>plain</p>", 800.0);
        assert!(links(&paint(&root)).is_empty());
    }

    #[test]
    fn text_decoration_paints_lines() {
        let fills = |ops: &[PaintOp]| -> Vec<Rect> {
            ops.iter()
                .filter_map(|op| match op {
                    PaintOp::Fill(r, _) => Some(*r),
                    _ => None,
                })
                .collect()
        };
        let thin = |rs: &[Rect], w: f64| {
            rs.iter().any(|r| r.height <= 2.0 && r.height > 0.0 && close(r.width, w))
        };
        // UA default: hyperlinks are underlined ("go" = 19.2px).
        let (_, root) = lay("<p><a href=\"https://example.com/x\">go</a></p>", 800.0);
        let fs = fills(&paint(&root));
        assert!(thin(&fs, 19.2), "underline: {fs:?}");
        // Author text-decoration:none removes it.
        let (_, root) = lay(
            "<style>a{text-decoration:none}</style><p><a href=\"https://example.com/x\">go</a></p>",
            800.0,
        );
        let fs = fills(&paint(&root));
        assert!(!thin(&fs, 19.2), "none removes: {fs:?}");
        // line-through on a span ("cut" = 28.8px).
        let (_, root) = lay("<p><span style=\"text-decoration:line-through\">cut</span></p>", 800.0);
        let fs = fills(&paint(&root));
        assert!(thin(&fs, 28.8), "line-through: {fs:?}");
        // Inherited through nested inlines.
        let (_, root) = lay("<p style=\"text-decoration:underline\"><span><b>bold</b></span></p>", 800.0);
        let fs = fills(&paint(&root));
        assert!(thin(&fs, 38.4), "inherited underline: {fs:?}");
        // Plain text: no thin fills at all.
        let (_, root) = lay("<p>plain</p>", 800.0);
        let fs = fills(&paint(&root));
        assert!(fs.iter().all(|r| r.height > 2.0), "plain: {fs:?}");
    }

    #[test]
    fn inset_shorthand_positions_absolute() {
        // inset: <top> <right> — two-value form.
        let (doc, root) = lay(
            "<div style=\"position:relative;width:200px;height:100px\"><div style=\"position:absolute;width:30px;height:40px;inset:10px 20px\"></div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        let inner = divs.last().unwrap();
        assert!(close(inner.rect.x, 28.0) && close(inner.rect.y, 18.0), "inset 2v: {:?}", inner.rect);
        // inset: <v> — one-value form.
        let (doc, root) = lay(
            "<div style=\"position:relative;width:200px;height:100px\"><div style=\"position:absolute;width:30px;height:40px;inset:5px\"></div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        let inner = divs.last().unwrap();
        assert!(close(inner.rect.x, 13.0) && close(inner.rect.y, 13.0), "inset 1v: {:?}", inner.rect);
        // inset: t r b l — four-value form (left/bottom drive it here).
        let (doc, root) = lay(
            "<div style=\"position:relative;width:200px;height:100px\"><div style=\"position:absolute;width:30px;height:40px;right:15px;bottom:25px\"></div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        let inner = divs.last().unwrap();
        // x = 8 + 200 - 15 - 30 = 163; y = 8 + 100 - 25 - 40 = 43.
        assert!(close(inner.rect.x, 163.0) && close(inner.rect.y, 43.0), "right/bottom: {:?}", inner.rect);
    }

    #[test]
    fn not_selector_matches_and_specificity() {
        // :not(.skip) styles only the non-skipped paragraph.
        let (doc, root) = lay(
            "<style>p:not(.skip){color:#ff0000}</style><p>one</p><p class=\"skip\">two</p>",
            800.0,
        );
        let ps = named(&doc, &root, "p");
        assert_eq!((ps[0].color.r, ps[0].color.g, ps[0].color.b), (255, 0, 0), "first p red");
        assert_eq!((ps[1].color.r, ps[1].color.g, ps[1].color.b), (0, 0, 0), "skipped p black");
        // Specificity: p:not(.skip) (0,1,1) beats p (0,0,1)
        // even when the plain rule comes later.
        let (doc, root) = lay(
            "<style>p:not(.skip){color:#ff0000} p{color:#0000ff}</style><p>one</p>",
            800.0,
        );
        let ps = named(&doc, &root, "p");
        assert_eq!((ps[0].color.r, ps[0].color.g, ps[0].color.b), (255, 0, 0), ":not specificity wins");
        // Nested functional pseudo inside :not.
        let (doc, root) = lay(
            "<style>p:not(:nth-child(2)){color:#00ff00}</style><div><p>a</p><p>b</p><p>c</p></div>",
            800.0,
        );
        let ps = named(&doc, &root, "p");
        assert_eq!((ps[0].color.r, ps[0].color.g, ps[0].color.b), (0, 255, 0), "1st not nth-child(2)");
        assert_eq!((ps[1].color.r, ps[1].color.g, ps[1].color.b), (0, 0, 0), "2nd is nth-child(2)");
        assert_eq!((ps[2].color.r, ps[2].color.g, ps[2].color.b), (0, 255, 0), "3rd not nth-child(2)");
    }

    #[test]
    fn is_and_where_selectors() {
        // :is matches any argument.
        let (doc, root) = lay(
            "<style>:is(h1, .pick){color:#ff0000}</style><h1>t</h1><p class=\"pick\">x</p><p>y</p>",
            800.0,
        );
        let h1 = named(&doc, &root, "h1")[0];
        assert_eq!((h1.color.r, h1.color.g, h1.color.b), (255, 0, 0), "h1 via :is");
        let ps = named(&doc, &root, "p");
        assert_eq!((ps[0].color.r, ps[0].color.g, ps[0].color.b), (255, 0, 0), ".pick via :is");
        assert_eq!((ps[1].color.r, ps[1].color.g, ps[1].color.b), (0, 0, 0), "plain p unstyled");
        // :is specificity = max argument: (1,0,0) from #hero
        // beats a later plain #hero-less class rule (0,1,0)
        // only via the id argument... here: :is(#hero) vs .x
        // both match; id wins regardless of order.
        let (doc, root) = lay(
            "<style>:is(#hero.x){color:#ff0000} .x{color:#0000ff}</style><p id=\"hero\" class=\"x\">t</p>",
            800.0,
        );
        let p = named(&doc, &root, "p")[0];
        assert_eq!((p.color.r, p.color.g, p.color.b), (255, 0, 0), ":is id specificity wins");
        // :where adds zero specificity: a later type selector
        // (0,0,1) beats :where(#hero) (0,0,0).
        let (doc, root) = lay(
            "<style>:where(#hero){color:#ff0000} p{color:#0000ff}</style><p id=\"hero\">t</p>",
            800.0,
        );
        let p = named(&doc, &root, "p")[0];
        assert_eq!((p.color.r, p.color.g, p.color.b), (0, 0, 255), ":where zero specificity loses");
    }

    #[test]
    fn order_property_reorders_flex_and_grid_items() {
        // Flex: c(order 0) first, then a(1), then b(2).
        let (doc, root) = lay(
            "<div style=\"display:flex;width:300px\"><div style=\"order:2;width:50px\">b</div><div style=\"order:1;width:50px\">a</div><div style=\"width:50px\">c</div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        // Identify items by their text (named() walks the laid
        // out tree, whose order here is the visual one).
        let by_text = |t: &str| {
            divs.iter()
                .find(|b| b.children.iter().any(|c| c.text.as_deref() == Some(t)))
                .unwrap()
        };
        assert!(close(by_text("c").rect.x, 8.0), "c first: {:?}", by_text("c").rect);
        assert!(close(by_text("a").rect.x, 58.0), "a second: {:?}", by_text("a").rect);
        assert!(close(by_text("b").rect.x, 108.0), "b third: {:?}", by_text("b").rect);
        // Grid auto-placement follows the same ordering.
        let (doc, root) = lay(
            "<div style=\"display:grid;grid-template-columns:50px 50px 50px;width:150px\"><div style=\"order:3\">c</div><div style=\"order:1\">a</div><div style=\"order:2\">b</div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        let by_text = |t: &str| {
            divs.iter()
                .find(|b| b.children.iter().any(|c| c.text.as_deref() == Some(t)))
                .unwrap()
        };
        assert!(close(by_text("a").rect.x, 8.0), "grid a col0: {:?}", by_text("a").rect);
        assert!(close(by_text("b").rect.x, 58.0), "grid b col1: {:?}", by_text("b").rect);
        assert!(close(by_text("c").rect.x, 108.0), "grid c col2: {:?}", by_text("c").rect);
    }

    #[test]
    fn flex_flow_place_and_match_parent() {
        // flex-flow: column wrap-reverse (wrap-reverse maps to
        // wrap in our subset): items stack vertically.
        let (doc, root) = lay(
            "<div style=\"display:flex;flex-flow:column;height:100px;width:200px\"><div style=\"width:50px;height:10px\">a</div><div style=\"width:50px;height:10px\">b</div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        let by_text = |t: &str| {
            divs.iter()
                .find(|b| b.children.iter().any(|c| c.text.as_deref() == Some(t)))
                .unwrap()
        };
        assert!(close(by_text("a").rect.y, 8.0), "a top: {:?}", by_text("a").rect);
        assert!(close(by_text("b").rect.y, 18.0), "b below a: {:?}", by_text("b").rect);
        // place-content: center — single row item centered
        // horizontally in a flex row container.
        let (doc, root) = lay(
            "<div style=\"display:flex;place-content:center;width:208px\"><div style=\"width:50px\">x</div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        let x = divs
            .iter()
            .find(|b| b.children.iter().any(|c| c.text.as_deref() == Some("x")))
            .unwrap();
        // container content x=8 w=208; item 50 centered -> 8+(208-50)/2=87.
        assert!(close(x.rect.x, 87.0), "place-content center: {:?}", x.rect);
        // text-align: match-parent inherits the parent's alignment.
        let (doc, root) = lay(
            "<div style=\"text-align:right;width:208px\"><p style=\"text-align:match-parent\">hi</p></div>",
            800.0,
        );
        let ps = named(&doc, &root, "p");
        let hi = ps[0]
            .children
            .iter()
            .find(|c| c.text.as_deref() == Some("hi"))
            .unwrap();
        // right-aligned within p (content width 208 at x=8):
        // "hi" = 19.2 wide -> x = 8 + 208 - 19.2 = 196.8.
        assert!(close(hi.rect.x, 196.8), "match-parent right: {:?}", hi.rect);
    }

    #[test]
    fn font_shorthand_size_and_line_height() {
        // font: <size>/<line-height>: style/weight/family tokens
        // before the size are skipped.
        let (doc, root) = lay("<p style=\"font:italic bold 20px/1.5 serif\">tall</p>", 800.0);
        let ps = named(&doc, &root, "p");
        assert!(close(ps[0].font_size, 20.0), "size: {}", ps[0].font_size);
        assert!(close(ps[0].rect.height, 30.0), "lh 1.5*20: {:?}", ps[0].rect);
        // No slash part: line-height resets to normal (1.2).
        let (doc, root) = lay("<p style=\"font:10px serif\">s</p>", 800.0);
        let ps = named(&doc, &root, "p");
        assert!(close(ps[0].font_size, 10.0), "size10: {}", ps[0].font_size);
        assert!(close(ps[0].rect.height, 12.0), "lh normal: {:?}", ps[0].rect);
        // Absolute-size keyword.
        let (doc, root) = lay("<p style=\"font:small serif\">s</p>", 800.0);
        let ps = named(&doc, &root, "p");
        assert!(close(ps[0].font_size, 13.0), "small=13: {}", ps[0].font_size);
    }

    #[test]
    fn logical_properties_map_to_physical() {
        // margin-inline-start -> margin-left (LTR).
        let (doc, root) = lay(
            "<div style=\"width:100px\"><p style=\"margin-inline-start:20px\">x</p></div>",
            800.0,
        );
        let ps = named(&doc, &root, "p");
        assert!(close(ps[0].rect.x, 28.0), "inline-start margin: {:?}", ps[0].rect);
        // margin-block-start -> margin-top.
        let (doc, root) = lay(
            "<div style=\"width:100px\"><p style=\"margin-block-start:10px\">x</p></div>",
            800.0,
        );
        let ps = named(&doc, &root, "p");
        // The 10px top margin collapses through body/div
        // (max of adjoining margins 8/0/10 wins over body 8).
        assert!(close(ps[0].rect.y, 10.0), "block-start margin: {:?}", ps[0].rect);
        // inset-inline-start / inset-block-start on abs boxes.
        let (doc, root) = lay(
            "<div style=\"position:relative;width:200px;height:100px\"><div style=\"position:absolute;width:30px;height:40px;inset-inline-start:7px;inset-block-start:9px\"></div></div>",
            800.0,
        );
        let divs = named(&doc, &root, "div");
        let inner = divs.last().unwrap();
        assert!(
            close(inner.rect.x, 15.0) && close(inner.rect.y, 17.0),
            "inset logical: {:?}",
            inner.rect
        );
    }

    #[test]
    fn stylesheet_margin_override() {
        let (doc, root) = lay("<style>p{margin-top:0}</style><p>x</p>", 800.0);
        let p = named(&doc, &root, "p")[0];
        assert!(close(p.rect.y, 8.0), "p y {}", p.rect.y);
    }
}
