//! CSS subset: stylesheet parsing, selector matching, cascade and
//! computed styles.
//!
//! Supported: `*`, tag, `.class`, `#id`, compound selectors,
//! descendant combinator, comma-separated selector lists; properties
//! `display`, `width`, `height`, `margin`/`padding` (shorthands and
//! longhands), `border-width`, `border`, `font-size`, `line-height`,
//! `color`, `background`, `background-color`, `white-space`.
//! Cascade order: UA defaults < author rules (specificity, then
//! source order) < inline `style` attribute. Inherited properties:
//! `font-size`, `color`, `line-height`, `white-space`.
//!
//! Deliberate gaps: at-rules (@media etc.), child/sibling
//! combinators, pseudo-classes/elements, `!important`, shorthand
//! `border` side properties, and the full named-color table (a
//! basic subset is included).

use kimia_dom::{Document, NodeId};

/// An sRGB color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const BLACK: Color = Color { r: 0, g: 0, b: 0 };
    pub const WHITE: Color = Color {
        r: 255,
        g: 255,
        b: 255,
    };
}

/// A CSS length before resolution against font size / percentages.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    Px(f64),
    /// em, resolved against the element's own font size (the parent's
    /// for `font-size` itself — that one is resolved eagerly below).
    Em(f64),
    Percent(f64),
    Auto,
}

impl Length {
    /// Resolves to pixels. `percent_base` is the containing block's
    /// content width (CSS resolves margin/padding/width percentages
    /// against it). `Auto` and percentage-without-base give `None`.
    pub fn resolve(self, font_size: f64, percent_base: Option<f64>) -> Option<f64> {
        match self {
            Length::Px(v) => Some(v),
            Length::Em(v) => Some(v * font_size),
            Length::Percent(v) => percent_base.map(|base| v / 100.0 * base),
            Length::Auto => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
    Block,
    Inline,
    None,
}

/// Fully computed style for one element (percentages unresolved).
#[derive(Debug, Clone)]
pub struct ComputedStyle {
    pub display: Display,
    pub width: Length,
    pub height: Length,
    /// [top, right, bottom, left]
    pub margin: [Length; 4],
    pub padding: [Length; 4],
    pub border_width: f64,
    pub border_color: Color,
    pub font_size: f64,
    pub line_height: f64, // factor of font_size
    pub color: Color,
    pub background: Option<Color>,
    pub white_space_pre: bool,
}

impl ComputedStyle {
    /// The style above the root element (initial values that
    /// inherit): 16px font, black text, normal line height.
    pub fn initial() -> ComputedStyle {
        ComputedStyle {
            display: Display::Block,
            width: Length::Auto,
            height: Length::Auto,
            margin: [Length::Px(0.0); 4],
            padding: [Length::Px(0.0); 4],
            border_width: 0.0,
            border_color: Color::BLACK,
            font_size: 16.0,
            line_height: 1.2,
            color: Color::BLACK,
            background: None,
            white_space_pre: false,
        }
    }

    pub fn line_height_px(&self) -> f64 {
        self.font_size * self.line_height
    }

    /// Character advance width in our text metric (0.6 em).
    pub fn char_width(&self) -> f64 {
        self.font_size * 0.6
    }
}

/// UA stylesheet defaults (subset), layered over inheritance from
/// the parent style. Margins for text elements are in em of the
/// element's own font size, per the usual UA sheet values.
fn ua_style(tag: &str, parent: &ComputedStyle) -> ComputedStyle {
    let mut st = ComputedStyle {
        display: Display::Inline,
        width: Length::Auto,
        height: Length::Auto,
        margin: [Length::Px(0.0); 4],
        padding: [Length::Px(0.0); 4],
        border_width: 0.0,
        border_color: Color::BLACK,
        font_size: parent.font_size,
        line_height: parent.line_height,
        color: parent.color,
        background: None,
        white_space_pre: parent.white_space_pre,
    };
    let em = |v: f64| Length::Em(v);
    match tag {
        "head" | "title" | "meta" | "link" | "style" | "script" | "base" | "template" => {
            st.display = Display::None;
        }
        "html" | "body" | "address" | "article" | "aside" | "blockquote" | "div" | "dl"
        | "dt" | "dd" | "fieldset" | "figure" | "figcaption" | "footer" | "form" | "header"
        | "hr" | "li" | "main" | "nav" | "ol" | "p" | "pre" | "section" | "table" | "ul"
        | "thead" | "tbody" | "tfoot" | "tr" | "td" | "th" | "caption" | "hgroup" | "menu"
        | "center" | "listing" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            st.display = Display::Block;
        }
        _ => {}
    }
    match tag {
        "body" => {
            st.margin = [Length::Px(8.0); 4];
        }
        "p" | "listing" => {
            st.margin[0] = em(1.0);
            st.margin[2] = em(1.0);
        }
        "h1" => {
            st.font_size = parent.font_size * 2.0;
            st.margin[0] = em(0.67);
            st.margin[2] = em(0.67);
        }
        "h2" => {
            st.font_size = parent.font_size * 1.5;
            st.margin[0] = em(0.83);
            st.margin[2] = em(0.83);
        }
        "h3" => {
            st.font_size = parent.font_size * 1.17;
            st.margin[0] = em(1.0);
            st.margin[2] = em(1.0);
        }
        "h4" => {
            st.font_size = parent.font_size;
            st.margin[0] = em(1.33);
            st.margin[2] = em(1.33);
        }
        "h5" => {
            st.font_size = parent.font_size * 0.83;
            st.margin[0] = em(1.67);
            st.margin[2] = em(1.67);
        }
        "h6" => {
            st.font_size = parent.font_size * 0.67;
            st.margin[0] = em(2.33);
            st.margin[2] = em(2.33);
        }
        "ul" | "ol" | "menu" => {
            st.margin[0] = em(1.0);
            st.margin[2] = em(1.0);
            st.padding[3] = Length::Px(40.0);
        }
        "blockquote" => {
            st.margin = [em(1.0), Length::Px(40.0), em(1.0), Length::Px(40.0)];
        }
        "figure" => {
            st.margin = [em(1.0), Length::Px(40.0), em(1.0), Length::Px(40.0)];
        }
        "pre" => {
            st.margin[0] = em(1.0);
            st.margin[2] = em(1.0);
            st.white_space_pre = true;
        }
        "hr" => {
            st.margin[0] = em(0.5);
            st.margin[2] = em(0.5);
            st.height = Length::Px(2.0);
        }
        "fieldset" => {
            st.margin = [Length::Px(2.0); 4];
            st.padding = [Length::Px(12.0), Length::Px(8.0), Length::Px(12.0), Length::Px(8.0)];
            st.border_width = 2.0;
        }
        "td" | "th" => {
            st.padding = [Length::Px(1.0); 4];
        }
        _ => {}
    }
    st
}

// ---------------------------------------------------------------------
// Stylesheet parsing

#[derive(Debug, Clone)]
struct Compound {
    tag: Option<String>, // None or "*" = any
    id: Option<String>,
    classes: Vec<String>,
}

#[derive(Debug, Clone)]
struct Selector {
    /// Compounds left-to-right; the last matches the element itself.
    parts: Vec<Compound>,
    /// (id count, class count, tag count)
    specificity: (u32, u32, u32),
}

#[derive(Debug, Clone)]
pub(crate) struct Rule {
    selectors: Vec<Selector>,
    declarations: Vec<(String, String)>,
}

fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut chars = css.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut closed = false;
            while let Some(c2) = chars.next() {
                if c2 == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    closed = true;
                    break;
                }
            }
            if !closed {
                break;
            }
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_compound(text: &str) -> Option<Compound> {
    let mut tag: Option<String> = None;
    let mut id: Option<String> = None;
    let mut classes = Vec::new();
    let mut rest = text;
    if let Some(stripped) = rest.strip_prefix('*') {
        rest = stripped;
    } else {
        let end = rest
            .find(|c: char| c == '.' || c == '#')
            .unwrap_or(rest.len());
        if end > 0 {
            tag = Some(rest[..end].to_ascii_lowercase());
            rest = &rest[end..];
        }
    }
    while !rest.is_empty() {
        let marker = rest.chars().next()?;
        if marker != '.' && marker != '#' {
            return None;
        }
        let body = &rest[1..];
        let end = body
            .find(|c: char| c == '.' || c == '#')
            .unwrap_or(body.len());
        let name = &body[..end];
        if name.is_empty() {
            return None;
        }
        if marker == '.' {
            classes.push(name.to_string());
        } else {
            id = Some(name.to_string());
        }
        rest = &body[end..];
    }
    Some(Compound { tag, id, classes })
}

fn parse_selector(text: &str) -> Option<Selector> {
    let mut parts = Vec::new();
    let mut specificity = (0u32, 0u32, 0u32);
    for chunk in text.split_whitespace() {
        let compound = parse_compound(chunk)?;
        if compound.id.is_some() {
            specificity.0 += 1;
        }
        specificity.1 += compound.classes.len() as u32;
        if compound.tag.is_some() {
            specificity.2 += 1;
        }
        parts.push(compound);
    }
    if parts.is_empty() {
        None
    } else {
        Some(Selector { parts, specificity })
    }
}

fn parse_declarations(block: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for decl in block.split(';') {
        if let Some((name, value)) = decl.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim().to_string();
            if !name.is_empty() && !value.is_empty() {
                out.push((name, value));
            }
        }
    }
    out
}

/// Parses a stylesheet into rules, in source order. At-rules and
/// malformed chunks are skipped.
pub(crate) fn parse_stylesheet(css: &str) -> Vec<Rule> {
    let css = strip_comments(css);
    let mut rules = Vec::new();
    let mut rest = css.as_str();
    loop {
        let Some(open) = rest.find('{') else {
            break;
        };
        let selector_text = rest[..open].trim();
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            break;
        };
        let block = &after_open[..close];
        rest = &after_open[close + 1..];
        if selector_text.is_empty() || selector_text.starts_with('@') {
            continue;
        }
        let mut selectors = Vec::new();
        for part in selector_text.split(',') {
            if let Some(sel) = parse_selector(part.trim()) {
                selectors.push(sel);
            }
        }
        if !selectors.is_empty() {
            rules.push(Rule {
                selectors,
                declarations: parse_declarations(block),
            });
        }
    }
    rules
}

// ---------------------------------------------------------------------
// Selector matching

fn element_classes(doc: &Document, node: NodeId) -> Vec<String> {
    doc.get_attribute(node, "class")
        .map(|v| v.split_whitespace().map(|s| s.to_string()).collect())
        .unwrap_or_default()
}

fn compound_matches(doc: &Document, node: NodeId, compound: &Compound) -> bool {
    if let Some(tag) = &compound.tag {
        if doc.element_name(node) != Some(tag.as_str()) {
            return false;
        }
    }
    if let Some(id) = &compound.id {
        if doc.get_attribute(node, "id") != Some(id.as_str()) {
            return false;
        }
    }
    if !compound.classes.is_empty() {
        let classes = element_classes(doc, node);
        for wanted in &compound.classes {
            if !classes.iter().any(|c| c == wanted) {
                return false;
            }
        }
    }
    true
}

fn selector_matches(doc: &Document, node: NodeId, selector: &Selector) -> bool {
    let last = selector.parts.len() - 1;
    if !compound_matches(doc, node, &selector.parts[last]) {
        return false;
    }
    // Descendant combinators: walk ancestors for earlier compounds.
    let mut ancestor = doc.node(node).parent;
    for compound in selector.parts[..last].iter().rev() {
        let mut found = None;
        while let Some(id) = ancestor {
            if doc.element_name(id).is_some() && compound_matches(doc, id, compound) {
                found = Some(id);
                break;
            }
            ancestor = doc.node(id).parent;
        }
        match found {
            Some(id) => ancestor = doc.node(id).parent,
            None => return false,
        }
    }
    true
}

// ---------------------------------------------------------------------
// Value parsing

fn parse_length(value: &str) -> Option<Length> {
    let v = value.trim().to_ascii_lowercase();
    if v == "auto" {
        return Some(Length::Auto);
    }
    if v == "0" {
        return Some(Length::Px(0.0));
    }
    if let Some(num) = v.strip_suffix("px") {
        return num.trim().parse::<f64>().ok().map(Length::Px);
    }
    if let Some(num) = v.strip_suffix("em") {
        return num.trim().parse::<f64>().ok().map(Length::Em);
    }
    if let Some(num) = v.strip_suffix('%') {
        return num.trim().parse::<f64>().ok().map(Length::Percent);
    }
    None
}

fn parse_color(value: &str) -> Option<Color> {
    let v = value.trim().to_ascii_lowercase();
    let named: Option<Color> = match v.as_str() {
        "black" => Some(Color { r: 0, g: 0, b: 0 }),
        "white" => Some(Color { r: 255, g: 255, b: 255 }),
        "red" => Some(Color { r: 255, g: 0, b: 0 }),
        "green" => Some(Color { r: 0, g: 128, b: 0 }),
        "blue" => Some(Color { r: 0, g: 0, b: 255 }),
        "yellow" => Some(Color { r: 255, g: 255, b: 0 }),
        "gray" | "grey" => Some(Color { r: 128, g: 128, b: 128 }),
        "silver" => Some(Color { r: 192, g: 192, b: 192 }),
        "maroon" => Some(Color { r: 128, g: 0, b: 0 }),
        "purple" => Some(Color { r: 128, g: 0, b: 128 }),
        "fuchsia" | "magenta" => Some(Color { r: 255, g: 0, b: 255 }),
        "lime" => Some(Color { r: 0, g: 255, b: 0 }),
        "olive" => Some(Color { r: 128, g: 128, b: 0 }),
        "navy" => Some(Color { r: 0, g: 0, b: 128 }),
        "aqua" | "cyan" => Some(Color { r: 0, g: 255, b: 255 }),
        "teal" => Some(Color { r: 0, g: 128, b: 128 }),
        "orange" => Some(Color { r: 255, g: 165, b: 0 }),
        "pink" => Some(Color { r: 255, g: 192, b: 203 }),
        "brown" => Some(Color { r: 165, g: 42, b: 42 }),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    if let Some(hex) = v.strip_prefix('#') {
        if hex.len() == 3 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            let d = |i: usize| (hex.as_bytes()[i] as char).to_digit(16).unwrap() as u8;
            return Some(Color {
                r: d(0) * 17,
                g: d(1) * 17,
                b: d(2) * 17,
            });
        }
        if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            let pair = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
            if let (Some(r), Some(g), Some(b)) = (pair(0), pair(2), pair(4)) {
                return Some(Color { r, g, b });
            }
        }
        return None;
    }
    if let Some(inner) = v.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() == 3 {
            let mut rgb = [0u8; 3];
            for (i, part) in parts.iter().enumerate() {
                let part = part.trim();
                if let Some(pct) = part.strip_suffix('%') {
                    let n: f64 = pct.parse().ok()?;
                    rgb[i] = (n / 100.0 * 255.0).round().clamp(0.0, 255.0) as u8;
                } else {
                    let n: i32 = part.parse().ok()?;
                    rgb[i] = n.clamp(0, 255) as u8;
                }
            }
            return Some(Color {
                r: rgb[0],
                g: rgb[1],
                b: rgb[2],
            });
        }
    }
    None
}

// ---------------------------------------------------------------------
// Cascade application

fn expand_box_values(values: &[Length]) -> Option<[Length; 4]> {
    match values {
        [a] => Some([*a, *a, *a, *a]),
        [a, b] => Some([*a, *b, *a, *b]),
        [a, b, c] => Some([*a, *b, *c, *b]),
        [a, b, c, d] => Some([*a, *b, *c, *d]),
        _ => None,
    }
}

fn apply_declaration(style: &mut ComputedStyle, parent: &ComputedStyle, name: &str, value: &str) {
    match name {
        "display" => match value.trim().to_ascii_lowercase().as_str() {
            "block" => style.display = Display::Block,
            "inline" => style.display = Display::Inline,
            "none" => style.display = Display::None,
            _ => {}
        },
        "width" => {
            if let Some(l) = parse_length(value) {
                style.width = l;
            }
        }
        "height" => {
            if let Some(l) = parse_length(value) {
                style.height = l;
            }
        }
        "margin" | "padding" => {
            let parsed: Vec<Length> = value
                .split_whitespace()
                .filter_map(parse_length)
                .collect();
            if let Some(box4) = expand_box_values(&parsed) {
                if name == "margin" {
                    style.margin = box4;
                } else {
                    style.padding = box4;
                }
            }
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" | "padding-top"
        | "padding-right" | "padding-bottom" | "padding-left" => {
            if let Some(l) = parse_length(value) {
                let idx = match name {
                    "margin-top" | "padding-top" => 0,
                    "margin-right" | "padding-right" => 1,
                    "margin-bottom" | "padding-bottom" => 2,
                    _ => 3,
                };
                if name.starts_with("margin") {
                    style.margin[idx] = l;
                } else {
                    style.padding[idx] = l;
                }
            }
        }
        "border-width" => {
            if let Some(l) = parse_length(value) {
                style.border_width = l.resolve(style.font_size, None).unwrap_or(0.0);
            }
        }
        "border" => {
            for token in value.split_whitespace() {
                let lower = token.to_ascii_lowercase();
                match lower.as_str() {
                    "thin" => style.border_width = 1.0,
                    "medium" => style.border_width = 3.0,
                    "thick" => style.border_width = 5.0,
                    _ => {
                        if let Some(l) = parse_length(token) {
                            style.border_width =
                                l.resolve(style.font_size, None).unwrap_or(0.0);
                        } else if let Some(c) = parse_color(token) {
                            style.border_color = c;
                        }
                    }
                }
            }
        }
        "font-size" => {
            let v = value.trim().to_ascii_lowercase();
            if let Some(pct) = v.strip_suffix('%') {
                if let Ok(n) = pct.parse::<f64>() {
                    style.font_size = parent.font_size * n / 100.0;
                }
            } else if let Some(l) = parse_length(value) {
                // em here is relative to the parent's font size.
                if let Some(px) = l.resolve(parent.font_size, None) {
                    style.font_size = px;
                }
            }
        }
        "line-height" => {
            let v = value.trim().to_ascii_lowercase();
            if v == "normal" {
                style.line_height = 1.2;
            } else if let Ok(factor) = v.parse::<f64>() {
                style.line_height = factor;
            } else if let Some(l) = parse_length(value) {
                if let Some(px) = l.resolve(style.font_size, None) {
                    if style.font_size > 0.0 {
                        style.line_height = px / style.font_size;
                    }
                }
            }
        }
        "color" => {
            if let Some(c) = parse_color(value) {
                style.color = c;
            }
        }
        "background-color" => {
            if let Some(c) = parse_color(value) {
                style.background = Some(c);
            }
        }
        "background" => {
            // Shorthand: take the first color token.
            for token in value.split_whitespace() {
                if let Some(c) = parse_color(token) {
                    style.background = Some(c);
                    break;
                }
            }
        }
        "white-space" => match value.trim().to_ascii_lowercase().as_str() {
            "pre" => style.white_space_pre = true,
            "normal" => style.white_space_pre = false,
            _ => {}
        },
        _ => {}
    }
}

/// Computes the style of an element: UA defaults, then author rules
/// by (specificity, source order), then the inline `style`.
pub(crate) fn computed_style(
    doc: &Document,
    node: NodeId,
    parent: &ComputedStyle,
    rules: &[Rule],
    order_offset: usize,
) -> ComputedStyle {
    let tag = doc.element_name(node).unwrap_or("").to_string();
    let mut style = ua_style(&tag, parent);

    let mut applicable: Vec<((u32, u32, u32), usize, &str, &str)> = Vec::new();
    for (rule_idx, rule) in rules.iter().enumerate() {
        let mut best: Option<(u32, u32, u32)> = None;
        for selector in &rule.selectors {
            if selector_matches(doc, node, selector) {
                best = Some(match best {
                    Some(current) if current >= selector.specificity => current,
                    _ => selector.specificity,
                });
            }
        }
        if let Some(spec) = best {
            for (prop, val) in &rule.declarations {
                applicable.push((spec, order_offset + rule_idx, prop, val));
            }
        }
    }
    applicable.sort_by_key(|(spec, order, _, _)| (*spec, *order));
    for (_, _, prop, val) in &applicable {
        apply_declaration(&mut style, parent, prop, val);
    }

    if let Some(inline) = doc.get_attribute(node, "style") {
        for (prop, val) in parse_declarations(inline) {
            apply_declaration(&mut style, parent, &prop, &val);
        }
    }
    style
}
