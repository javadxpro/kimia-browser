//! CSS subset: stylesheet parsing, selector matching, cascade and
//! computed styles.
//!
//! Supported: `*`, tag, `.class`, `#id`, compound selectors,
//! descendant/child (`>`)/adjacent-sibling (`+`)/general-sibling
//! (`~`) combinators, structural pseudo-classes (`:first-child`,
//! `:nth-child(An+B)`, `:root`, `:empty`, …), comma-separated
//! selector lists, and `@media` blocks (width features); properties
//! `display`, `width`, `height`, `margin`/`padding` (shorthands and
//! longhands), `border-width`, `border`, `font-size`, `line-height`,
//! `color`, `background`, `background-color`, `white-space`, `float`,
//! `clear`, `position`, `top`/`right`/`bottom`/`left`.
//! Cascade order: UA defaults < author rules (specificity, then
//! source order) < inline `style` attribute. Inherited properties:
//! `font-size`, `color`, `line-height`, `white-space`.
//!
//! Deliberate gaps: other at-rules (@supports, @font-face, …),
//! dynamic/attribute pseudo-classes and pseudo-elements,
//! `!important`, shorthand `border` side properties, and the full
//! named-color table (a basic subset is included).

use std::rc::Rc;

use kimia_dom::{Document, NodeId};

/// An sRGB color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const BLACK: Color = Color { r: 0, g: 0, b: 0, a: 255 };
    pub const WHITE: Color = Color {
        r: 255,
        g: 255,
        b: 255, a: 255 };
}

/// A `calc()` value as a linear combination of unit bases:
/// px + em×font + pct% of the percent base + a unitless
/// number (only meaningful as a `*`/`/` operand).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalcVal {
    pub px: f64,
    pub em: f64,
    pub pct: f64,
    pub num: f64,
}

impl CalcVal {
    fn unitless(v: f64) -> CalcVal {
        CalcVal { px: 0.0, em: 0.0, pct: 0.0, num: v }
    }
    fn scale(self, k: f64) -> CalcVal {
        CalcVal { px: self.px * k, em: self.em * k, pct: self.pct * k, num: self.num * k }
    }
    fn add(self, o: CalcVal) -> CalcVal {
        CalcVal {
            px: self.px + o.px,
            em: self.em + o.em,
            pct: self.pct + o.pct,
            num: self.num + o.num,
        }
    }
    fn sub(self, o: CalcVal) -> CalcVal {
        self.add(o.scale(-1.0))
    }
    fn is_scalar(self) -> bool {
        self.px == 0.0 && self.em == 0.0 && self.pct == 0.0
    }
    fn mul(self, o: CalcVal) -> Option<CalcVal> {
        if self.is_scalar() {
            Some(o.scale(self.num))
        } else if o.is_scalar() {
            Some(self.scale(o.num))
        } else {
            None
        }
    }
    fn div(self, o: CalcVal) -> Option<CalcVal> {
        if o.is_scalar() && o.num != 0.0 {
            Some(self.scale(1.0 / o.num))
        } else {
            None
        }
    }
    pub fn resolve(self, font_size: f64, percent_base: Option<f64>) -> Option<f64> {
        let pct = if self.pct != 0.0 {
            percent_base.map(|b| self.pct / 100.0 * b)?
        } else {
            0.0
        };
        Some(self.px + self.em * font_size + pct + self.num)
    }
}

/// Up to four calc values (for `min()`/`max()`); keeps
/// `Length` Copy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalcList {
    pub len: u8,
    pub vals: [CalcVal; 4],
}

impl CalcList {
    fn from_slice(v: &[CalcVal]) -> Option<CalcList> {
        if v.is_empty() || v.len() > 4 {
            return None;
        }
        let mut vals = [CalcVal { px: 0.0, em: 0.0, pct: 0.0, num: 0.0 }; 4];
        vals[..v.len()].copy_from_slice(v);
        Some(CalcList { len: v.len() as u8, vals })
    }
    fn as_slice(&self) -> &[CalcVal] {
        &self.vals[..self.len as usize]
    }
}

/// One `box-shadow`: offset, spread and color (blur is
/// not modeled — the paint list has no blurred shapes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxShadow {
    pub dx: f64,
    pub dy: f64,
    pub spread: f64,
    pub inset: bool,
    pub color: Color,
}

/// One `text-shadow`: offset and color (blur is not
/// modeled — the paint list has no blurred text).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextShadow {
    pub dx: f64,
    pub dy: f64,
    pub color: Color,
}

/// A CSS length before resolution against font size / percentages.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Length {
    Px(f64),
    /// em, resolved against the element's own font size (the parent's
    /// for `font-size` itself — that one is resolved eagerly below).
    Em(f64),
    Percent(f64),
    /// A `calc()` expression, kept symbolic until resolution.
    Calc(CalcVal),
    /// `min(...)` over calc values (at most 4 arguments).
    Min(CalcList),
    /// `max(...)` over calc values (at most 4 arguments).
    Max(CalcList),
    /// `clamp(lo, mid, hi)`.
    Clamp(CalcVal, CalcVal, CalcVal),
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
            Length::Calc(v) => v.resolve(font_size, percent_base),
            Length::Min(vs) => vs
                .as_slice()
                .iter()
                .filter_map(|v| v.resolve(font_size, percent_base))
                .reduce(f64::min),
            Length::Max(vs) => vs
                .as_slice()
                .iter()
                .filter_map(|v| v.resolve(font_size, percent_base))
                .reduce(f64::max),
            Length::Clamp(lo, mid, hi) => {
                let lo = lo.resolve(font_size, percent_base)?;
                let mid = mid.resolve(font_size, percent_base)?;
                let hi = hi.resolve(font_size, percent_base)?;
                Some(mid.max(lo).min(hi))
            }
            Length::Auto => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
    Block,
    Inline,
    InlineBlock,
    InlineFlex,
    None,
    Table,
    Flex,
    Grid,
    TableRow,
    TableRowGroup,
    TableCell,
}

/// CSS `flex-direction` values (subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexDirection {
    Row,
    RowReverse,
    Column,
    ColumnReverse,
}

/// CSS `flex-wrap` values (subset; `wrap-reverse` behaves as
/// `wrap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlexWrap {
    NoWrap,
    Wrap,
}

/// CSS `justify-content` values (subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JustifyContent {
    Stretch,
    FlexStart,
    FlexEnd,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// CSS `align-items`/`align-self` values (subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignItems {
    Stretch,
    FlexStart,
    FlexEnd,
    Center,
    Auto,
    /// Baseline alignment (flex rows; falls back to start
    /// elsewhere).
    Baseline,
}

/// `vertical-align` values (subset).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VerticalAlign {
    Baseline,
    Middle,
    Top,
    Bottom,
    Sub,
    Super,
    TextTop,
    TextBottom,
    Length(Length),
}

/// `text-align` values (subset; `start`/`end` map to
/// left/right — bidi is not modeled).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextAlign {
    Left,
    Right,
    Center,
    Justify,
    /// Logical start (left in LTR, right in RTL).
    Start,
    /// Logical end (right in LTR, left in RTL).
    End,
}

/// `white-space` modes (subset; `break-spaces` ≈ `pre-wrap`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WhiteSpace {
    Normal,
    Pre,
    NoWrap,
    PreWrap,
    PreLine,
}

/// `overflow-wrap`/`word-wrap` values (subset).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OverflowWrap {
    Normal,
    BreakWord,
    Anywhere,
}

/// `text-overflow` values (subset).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextOverflow {
    Clip,
    Ellipsis,
}

/// `word-break` values (subset).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WordBreak {
    Normal,
    BreakAll,
    KeepAll,
}

/// `text-transform` values (subset).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextTransform {
    None,
    Uppercase,
    Lowercase,
    Capitalize,
}

/// `list-style-type` values (subset).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ListStyleType {
    Disc,
    Circle,
    Square,
    Decimal,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
    None,
}

/// One track size in a grid template (subset).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TrackSize {
    Length(Length),
    Fr(f64),
    Auto,
    /// `repeat(auto-fill/auto-fit, <length>)`: expanded at
    /// layout time against the container size.
    AutoRepeatLength(Length),
    /// `repeat(auto-fill/auto-fit, minmax(<min>, <fr>fr))`.
    AutoRepeatMinMax { min: Length, fr: f64 },
}

/// CSS `float` values (subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatSide {
    None,
    Left,
    Right,
}

/// CSS `clear` values (subset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearSide {
    None,
    Left,
    Right,
    Both,
}

/// CSS `position` values (subset; `fixed` behaves as `absolute`
/// against the viewport for now).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    Static,
    Relative,
    Sticky,
    Absolute,
    Fixed,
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
    pub float: FloatSide,
    pub vertical_align: VerticalAlign,
    pub text_align: TextAlign,
    /// `direction: rtl` (inherited). Inline layout mirrors
    /// line atoms in RTL; per-atom `dir` is not modeled.
    pub direction_rtl: bool,
    pub visibility_hidden: bool,
    pub list_style_type: ListStyleType,
    pub list_item: bool,
    /// `box-sizing: border-box` (not inherited).
    pub box_sizing_border: bool,
    pub text_transform: TextTransform,
    pub letter_spacing: Length,
    pub word_spacing: Length,
    pub text_indent: Length,
    pub overflow_wrap: OverflowWrap,
    pub word_break: WordBreak,
    /// `text-overflow` (not inherited).
    pub text_overflow: TextOverflow,
    /// `opacity` (not inherited; groups apply).
    pub opacity: f64,
    /// `aspect-ratio` as width/height (not inherited).
    pub aspect_ratio: Option<f64>,
    /// `line-clamp` (incl. the prefixed alias; not inherited).
    pub line_clamp: Option<usize>,
    /// `text-decoration` bits: 1 underline, 2 overline,
    /// 4 line-through (inherited; propagates to inlines).
    pub text_decoration: u8,
    /// `text-decoration-thickness` (inherited like the bits).
    pub deco_thickness: Length,
    /// `text-underline-offset` (inherited like the bits).
    pub deco_offset: Length,
    /// `text-decoration-style`: 0 solid, 1 double, 2 dotted,
    /// 3 dashed, 4 wavy (inherited like the bits).
    pub deco_style: u8,
    /// `text-shadow` list (inherited).
    pub text_shadow: Rc<[TextShadow]>,
    /// `order` for flex/grid items (not inherited).
    pub order: i32,
    /// `caption-side: bottom` (not inherited).
    pub caption_side_bottom: bool,
    /// `box-shadow` list (not inherited).
    pub box_shadow: Rc<[BoxShadow]>,
    /// `outline` width in px (0 = none; not inherited).
    pub outline_width: f64,
    /// `outline-offset` in px (not inherited).
    pub outline_offset: f64,
    /// `outline-color` (None = currentColor; not inherited).
    pub outline_color: Option<Color>,
    /// `grid-auto-flow: dense` (not inherited; column flow
    /// is treated as row).
    pub grid_auto_flow_dense: bool,
    /// Custom properties (`--name: value`); inherited.
    /// Keys are lowercased (declaration names are), so
    /// `var()` lookups lowercase too.
    pub custom_props: Rc<Vec<(String, String)>>,
    /// Raw `content` value (pseudo-elements only; resolved
    /// at layout time). Not inherited.
    pub content: Option<String>,
    /// `transform: translate(...)` components (visual only;
    /// other transform functions are ignored). Not inherited.
    /// `transform: scale()` factors (visual only).
    /// Multi-column: `column-count` (0 = auto).
    pub column_count: u16,
    /// `column-width` (Auto = unspecified).
    pub column_width: Length,
    /// `column-gap` (Auto = 1em at layout).
    pub column_gap: Length,
    /// `column-rule` width (0 = none; not inherited).
    pub column_rule_width: Length,
    /// `column-rule-color` (None = currentColor).
    pub column_rule_color: Option<Color>,
    pub transform_scale_x: f64,
    pub transform_scale_y: f64,
    /// `transform: rotate()` angle in degrees (visual).
    pub transform_rotate_deg: f64,
    pub translate_x: Vec<Length>,
    pub translate_y: Vec<Length>,
    pub overflow_hidden: bool,
    pub clear: ClearSide,
    pub position: Position,
    /// Offsets for positioned boxes: [top, right, bottom, left].
    pub top: Length,
    pub right: Length,
    pub bottom: Length,
    pub left: Length,
    pub border_width: f64,
    /// Corner radius (single value for all corners;
    /// percent resolves against the border-box width).
    pub border_radius: Length,
    pub border_color: Color,
    /// `font-weight` (100-900; inherited).
    pub font_weight: u16,
    /// `font-style: italic/oblique` (inherited).
    pub font_italic: bool,
    pub font_size: f64,
    pub line_height: f64, // factor of font_size
    pub color: Color,
    pub background: Option<Color>,
    /// `object-fit` coded: 0 fill, 1 contain, 2 cover,
    /// 3 none, 4 scale-down (not inherited).
    pub object_fit: u8,
    /// `background-size` coded: 0 fill (auto/lengths),
    /// 1 contain, 2 cover (not inherited).
    pub background_fit: u8,
    /// `background-position` (x, y); percentages are
    /// alignment fractions (0 = start, 100 = end).
    pub background_pos: (Length, Length),
    /// `linear-gradient(...)` background (not inherited).
    pub background_gradient: Option<Gradient>,
    /// `background-image: url(...)` value as written
    /// (not inherited; stretched to the border box).
    /// Gradient values are not modeled.
    pub background_image: Option<String>,
    pub white_space: WhiteSpace,
    pub flex_direction: FlexDirection,
    pub flex_wrap: FlexWrap,
    pub justify_content: JustifyContent,
    pub align_items: AlignItems,
    pub align_self: AlignItems,
    pub flex_grow: f64,
    pub flex_shrink: f64,
    pub flex_basis: Length,
    /// [row-gap, column-gap]
    pub gap: [Length; 2],
    /// [horizontal, vertical] border-spacing for tables.
    pub border_spacing: [Length; 2],
    pub border_collapse: bool,
    pub grid_template_columns: Vec<TrackSize>,
    pub grid_template_rows: Vec<TrackSize>,
    pub grid_col_start: Option<i32>,
    pub grid_col_span: i32,
    pub grid_row_start: Option<i32>,
    pub grid_row_span: i32,
    /// `grid-template-areas` rows (None cell = `.`).
    pub grid_template_areas: Vec<Vec<Option<String>>>,
    /// `grid-area: <name>` on a grid item.
    pub grid_area_name: Option<String>,
    /// `counter-reset` (name, value) pairs, in order.
    pub counter_reset: Vec<(String, i64)>,
    /// `counter-increment` (name, delta) pairs, in order.
    pub counter_increment: Vec<(String, i64)>,
    /// `column-span: all` — this box spans every column of a
    /// multi-column container instead of flowing into one.
    pub column_span_all: bool,
    /// `break-inside: avoid` — keep the box intact across
    /// multi-column breaks.
    pub break_inside_avoid: bool,
    pub justify_items: AlignItems,
    pub justify_self: AlignItems,
    pub align_content: JustifyContent,
    pub min_width: Length,
    pub max_width: Length,
    pub min_height: Length,
    pub max_height: Length,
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
            float: FloatSide::None,
            vertical_align: VerticalAlign::Baseline,
            text_align: TextAlign::Start,
            direction_rtl: false,
            visibility_hidden: false,
            list_style_type: ListStyleType::Disc,
            list_item: false,
            box_sizing_border: false,
            text_transform: TextTransform::None,
            letter_spacing: Length::Auto,
            word_spacing: Length::Auto,
            text_indent: Length::Auto,
            overflow_wrap: OverflowWrap::Normal,
            word_break: WordBreak::Normal,
            text_overflow: TextOverflow::Clip,
            opacity: 1.0,
            aspect_ratio: None,
            line_clamp: None,
            text_decoration: 0,
            deco_thickness: Length::Auto,
            deco_offset: Length::Auto,
            deco_style: 0,
            text_shadow: Rc::new([]),
            order: 0,
            caption_side_bottom: false,
            box_shadow: Rc::new([]),
            outline_width: 0.0,
            outline_offset: 0.0,
            outline_color: None,
            grid_auto_flow_dense: false,
            custom_props: Rc::new(Vec::new()),
            content: None,
            column_count: 0,
            column_width: Length::Auto,
            column_gap: Length::Auto,
            column_rule_width: Length::Px(0.0),
            column_rule_color: None,
            transform_scale_x: 1.0,
            transform_scale_y: 1.0,
            transform_rotate_deg: 0.0,
            translate_x: Vec::new(),
            translate_y: Vec::new(),
            overflow_hidden: false,
            clear: ClearSide::None,
            position: Position::Static,
            top: Length::Auto,
            right: Length::Auto,
            bottom: Length::Auto,
            left: Length::Auto,
            border_width: 0.0,
            border_radius: Length::Px(0.0),
            border_color: Color::BLACK,
            font_weight: 400,
            font_italic: false,
            font_size: 16.0,
            line_height: 1.2,
            color: Color::BLACK,
            background: None,
            background_image: None,
            object_fit: 0,
            background_gradient: None,
            background_fit: 0,
            background_pos: (Length::Percent(0.0), Length::Percent(0.0)),
            white_space: WhiteSpace::Normal,
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::NoWrap,
            justify_content: JustifyContent::FlexStart,
            align_items: AlignItems::Stretch,
            align_self: AlignItems::Auto,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Length::Auto,
            gap: [Length::Px(0.0); 2],
            border_spacing: [Length::Px(0.0); 2],
            border_collapse: false,
            grid_template_columns: Vec::new(),
            grid_template_areas: Vec::new(),
            grid_area_name: None,
            counter_reset: Vec::new(),
            counter_increment: Vec::new(),
            column_span_all: false,
            break_inside_avoid: false,
            grid_template_rows: Vec::new(),
            grid_col_start: None,
            grid_col_span: 1,
            grid_row_start: None,
            grid_row_span: 1,
            justify_items: AlignItems::Stretch,
            justify_self: AlignItems::Auto,
            align_content: JustifyContent::FlexStart,
            min_width: Length::Auto,
            max_width: Length::Auto,
            min_height: Length::Auto,
            max_height: Length::Auto,
        }
    }

    pub fn line_height_px(&self) -> f64 {
        self.font_size * self.line_height
    }

    /// Character advance width in our text metric (0.6 em).
    pub fn char_width(&self) -> f64 {
        // Advance of one character, including letter-spacing
        // (applied after every character, per spec).
        let ls = self
            .letter_spacing
            .resolve(self.font_size, Some(self.font_size))
            .unwrap_or(0.0);
        (self.font_size * 0.6 + ls).max(0.0)
    }

    /// Whether overlong words may be broken across lines
    /// (`overflow-wrap: break-word|anywhere`, or
    /// `word-break: break-all`).
    pub fn breaks_long_words(&self) -> bool {
        self.word_break == WordBreak::BreakAll || self.overflow_wrap != OverflowWrap::Normal
    }

    /// Advance of a space character (character advance plus
    /// word-spacing).
    pub fn space_width(&self) -> f64 {
        let ws = self
            .word_spacing
            .resolve(self.font_size, Some(self.font_size))
            .unwrap_or(0.0);
        (self.char_width() + ws).max(0.0)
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
        float: FloatSide::None,
        vertical_align: VerticalAlign::Baseline,
        clear: ClearSide::None,
        position: Position::Static,
        top: Length::Auto,
        right: Length::Auto,
        bottom: Length::Auto,
        left: Length::Auto,
        border_width: 0.0,
        border_radius: Length::Px(0.0),
        border_color: Color::BLACK,
        font_weight: parent.font_weight,
        font_italic: parent.font_italic,
        font_size: parent.font_size,
        line_height: parent.line_height,
        text_align: parent.text_align,
        direction_rtl: parent.direction_rtl,
        visibility_hidden: parent.visibility_hidden,
        list_style_type: parent.list_style_type,
        list_item: false,
        box_sizing_border: false,
        text_transform: parent.text_transform,
        letter_spacing: parent.letter_spacing,
        word_spacing: parent.word_spacing,
        text_indent: parent.text_indent,
        overflow_wrap: parent.overflow_wrap,
        word_break: parent.word_break,
        text_overflow: TextOverflow::Clip,
        opacity: 1.0,
        aspect_ratio: None,
        line_clamp: None,
        text_decoration: parent.text_decoration,
        deco_thickness: parent.deco_thickness,
        deco_offset: parent.deco_offset,
        deco_style: parent.deco_style,
        text_shadow: parent.text_shadow.clone(),
        order: 0,
        caption_side_bottom: false,
        box_shadow: Rc::new([]),
        outline_width: 0.0,
        outline_offset: 0.0,
        outline_color: None,
        grid_auto_flow_dense: false,
        custom_props: parent.custom_props.clone(),
        content: None,
        column_count: 0,
        column_width: Length::Auto,
        column_gap: Length::Auto,
        column_rule_width: Length::Px(0.0),
        column_rule_color: None,
        transform_scale_x: 1.0,
        transform_scale_y: 1.0,
        transform_rotate_deg: 0.0,
        translate_x: Vec::new(),
        translate_y: Vec::new(),
        overflow_hidden: false,
        color: parent.color,
        background: None,
        background_image: None,
        object_fit: 0,
        background_gradient: None,
        background_fit: 0,
        background_pos: (Length::Percent(0.0), Length::Percent(0.0)),
        white_space: parent.white_space,
        flex_direction: FlexDirection::Row,
        flex_wrap: FlexWrap::NoWrap,
        justify_content: JustifyContent::FlexStart,
        align_items: AlignItems::Stretch,
        align_self: AlignItems::Auto,
        flex_grow: 0.0,
        flex_shrink: 1.0,
        flex_basis: Length::Auto,
        gap: [Length::Px(0.0); 2],
        border_spacing: [Length::Px(0.0); 2],
        border_collapse: false,
        grid_template_columns: Vec::new(),
            grid_template_areas: Vec::new(),
            grid_area_name: None,
            counter_reset: Vec::new(),
            counter_increment: Vec::new(),
            column_span_all: false,
            break_inside_avoid: false,
        grid_template_rows: Vec::new(),
        grid_col_start: None,
        grid_col_span: 1,
        grid_row_start: None,
        grid_row_span: 1,
        justify_items: AlignItems::Stretch,
        justify_self: AlignItems::Auto,
        align_content: JustifyContent::FlexStart,
        min_width: Length::Auto,
        max_width: Length::Auto,
        min_height: Length::Auto,
        max_height: Length::Auto,
    };
    let em = |v: f64| Length::Em(v);
    match tag {
        "head" | "title" | "meta" | "link" | "style" | "script" | "base" | "template" => {
            st.display = Display::None;
        }
        "html" | "body" | "address" | "article" | "aside" | "blockquote" | "div" | "dl"
        | "dt" | "dd" | "fieldset" | "figure" | "figcaption" | "footer" | "form" | "header"
        | "hr" | "li" | "main" | "nav" | "ol" | "p" | "pre" | "section" | "ul" | "caption"
        | "legend"
        | "details" | "summary"
        | "hgroup" | "menu" | "center" | "listing" | "h1" | "h2" | "h3" | "h4" | "h5"
        | "h6" => {
            st.display = Display::Block;
        }
        "table" => {
            st.display = Display::Table;
        }
        "thead" | "tbody" | "tfoot" => {
            st.display = Display::TableRowGroup;
        }
        "tr" => {
            st.display = Display::TableRow;
        }
        "td" | "th" => {
            st.display = Display::TableCell;
        }
        _ => {}
    }
    match tag {
        "sub" => {
            st.vertical_align = VerticalAlign::Sub;
            st.font_size = parent.font_size * 0.8;
        }
        "sup" => {
            st.vertical_align = VerticalAlign::Super;
            st.font_size = parent.font_size * 0.8;
        }
        "rt" => {
            st.font_size = parent.font_size * 0.5;
        }
        "small" => {
            st.font_size = parent.font_size * 0.8;
        }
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
            st.white_space = WhiteSpace::Pre;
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
        "input" | "button" | "select" | "textarea" => {
            st.background = Some(Color { r: 240, g: 240, b: 240, a: 255 });
            st.border_width = 1.0;
            st.border_color = Color { r: 118, g: 118, b: 118, a: 255 };
        }
        _ => {}
    }
    match tag {
        "ul" | "menu" => st.list_style_type = ListStyleType::Disc,
        "ol" => st.list_style_type = ListStyleType::Decimal,
        "li" => st.list_item = true,
        _ => {}
    }
    if tag == "center" {
        st.text_align = TextAlign::Center;
    }
    match tag {
        "b" | "strong" => st.font_weight = 700,
        "i" | "em" => st.font_italic = true,
        _ => {}
    }
    st
}

// ---------------------------------------------------------------------
// Stylesheet parsing

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Combinator {
    Descendant,
    Child,
    AdjacentSibling,
    GeneralSibling,
}

/// Structural pseudo-classes (subset). `Nth*` carry (a, b) for
/// the An+B microsyntax; matching uses 1-based indices.
#[derive(Debug, Clone)]
enum Pseudo {
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    NthChild(i32, i32),
    NthLastChild(i32, i32),
    NthOfType(i32, i32),
    NthLastOfType(i32, i32),
    Root,
    Empty,
    /// `:target` — element whose id equals the URL fragment.
    Target,
    /// `:not(<compound>)` — matches when the inner compound does not.
    Not(Box<Compound>),
    /// `:is(<compound list>)` — matches when any argument does.
    Is(Vec<Compound>),
    /// `:where(<compound list>)` — like `:is`, zero specificity.
    Where(Vec<Compound>),
}

/// Pseudo-elements with generated content (subset).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PseudoElt {
    Before,
    After,
}

#[derive(Debug, Clone)]
struct Compound {
    tag: Option<String>, // None or "*" = any
    id: Option<String>,
    classes: Vec<String>,
    pseudos: Vec<Pseudo>,
    pseudo_elt: Option<PseudoElt>,
}

#[derive(Debug, Clone)]
struct Selector {
    /// Compounds left-to-right; the last matches the element itself.
    parts: Vec<Compound>,
    /// Combinator before parts[i] for i >= 1;
    /// combinators.len() == parts.len() - 1.
    combinators: Vec<Combinator>,
    /// (id count, class+pseudo count, tag count)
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

fn parse_nth(expr: &str) -> Option<(i32, i32)> {
    let t: String = expr.chars().filter(|c| !c.is_whitespace()).collect();
    let t = t.to_ascii_lowercase();
    match t.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    if let Ok(n) = t.parse::<i32>() {
        return Some((0, n));
    }
    // An+B forms: n, -n, 2n, 2n+1, -n+3, +2n-1, ...
    let (a_part, b_part) = match t.find('n') {
        Some(i) => (&t[..i], &t[i + 1..]),
        None => return None,
    };
    let a: i32 = match a_part {
        "" | "+" => 1,
        "-" => -1,
        _ => a_part.parse().ok()?,
    };
    let b: i32 = if b_part.is_empty() {
        0
    } else {
        b_part.parse().ok()?
    };
    Some((a, b))
}

/// Splits on commas that are not nested inside parentheses
/// (for `:is()`/`:where()` argument lists).
fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

fn parse_pseudo(name: &str, arg: Option<&str>) -> Option<Pseudo> {
    let name = name.to_ascii_lowercase();
    let nth = |arg: Option<&str>| -> Option<(i32, i32)> { parse_nth(arg?) };
    Some(match name.as_str() {
        "first-child" => Pseudo::FirstChild,
        "last-child" => Pseudo::LastChild,
        "only-child" => Pseudo::OnlyChild,
        "first-of-type" => Pseudo::FirstOfType,
        "last-of-type" => Pseudo::LastOfType,
        "only-of-type" => Pseudo::OnlyOfType,
        "nth-child" => { let (a, b) = nth(arg)?; Pseudo::NthChild(a, b) }
        "nth-last-child" => { let (a, b) = nth(arg)?; Pseudo::NthLastChild(a, b) }
        "nth-of-type" => { let (a, b) = nth(arg)?; Pseudo::NthOfType(a, b) }
        "nth-last-of-type" => { let (a, b) = nth(arg)?; Pseudo::NthLastOfType(a, b) }
        "root" => Pseudo::Root,
        "empty" => Pseudo::Empty,
        "target" => Pseudo::Target,
        "not" => {
            let inner = parse_compound(arg?.trim())?;
            if inner.pseudo_elt.is_some() {
                return None;
            }
            Pseudo::Not(Box::new(inner))
        }
        "is" | "where" => {
            let mut compounds = Vec::new();
            for part in split_top_level_commas(arg?) {
                let compound = parse_compound(part.trim())?;
                if compound.pseudo_elt.is_some() {
                    return None;
                }
                compounds.push(compound);
            }
            if compounds.is_empty() {
                return None;
            }
            if name == "is" {
                Pseudo::Is(compounds)
            } else {
                Pseudo::Where(compounds)
            }
        }
        _ => return None,
    })
}

fn parse_compound(text: &str) -> Option<Compound> {
    let mut tag: Option<String> = None;
    let mut id: Option<String> = None;
    let mut classes = Vec::new();
    let mut pseudos = Vec::new();
    let mut pseudo_elt: Option<PseudoElt> = None;
    let mut rest = text;
    if let Some(stripped) = rest.strip_prefix('*') {
        rest = stripped;
    } else {
        let end = rest
            .find(|c: char| c == '.' || c == '#' || c == ':')
            .unwrap_or(rest.len());
        if end > 0 {
            tag = Some(rest[..end].to_ascii_lowercase());
            rest = &rest[end..];
        }
    }
    while !rest.is_empty() {
        let marker = rest.chars().next()?;
        match marker {
            '.' | '#' => {
                let body = rest[1..].trim_start();
                let end = body
                    .find(|c: char| c == '.' || c == '#' || c == ':')
                    .unwrap_or(body.len());
                let name = &body[..end];
                if name.is_empty() {
                    // trim_start moved past spaces; that means the
                    // name started with whitespace, which is invalid
                    // here, but `rest[1..]` had none in valid input.
                    return None;
                }
                if marker == '.' {
                    classes.push(name.to_string());
                } else {
                    id = Some(name.to_string());
                }
                rest = &body[end..];
            }
            ':' => {
                let body = &rest[1..];
                let double_colon = body.starts_with(':');
                let body = if double_colon { &body[1..] } else { body };
                let name_end = body
                    .find(|c: char| c == '.' || c == '#' || c == ':' || c == '(')
                    .unwrap_or(body.len());
                let name = &body[..name_end];
                if name.is_empty() {
                    return None;
                }
                let lower = name.to_ascii_lowercase();
                // Pseudo-elements: ::before/::after and the
                // legacy single-colon spellings must end the
                // compound; other pseudo-elements unsupported.
                if lower == "before" || lower == "after" {
                    let after = &body[name_end..];
                    if !after.is_empty() || pseudo_elt.is_some() {
                        return None;
                    }
                    pseudo_elt = Some(if lower == "before" {
                        PseudoElt::Before
                    } else {
                        PseudoElt::After
                    });
                    rest = after;
                    continue;
                }
                if double_colon {
                    return None;
                }
                let mut after = &body[name_end..];
                let mut arg = None;
                if let Some(stripped) = after.strip_prefix('(') {
                    // Balanced scan so nested functional pseudos
                    // (:not(:nth-child(2))) capture correctly.
                    let mut depth = 1usize;
                    let mut close = None;
                    for (i, c) in stripped.char_indices() {
                        match c {
                            '(' => depth += 1,
                            ')' => {
                                depth -= 1;
                                if depth == 0 {
                                    close = Some(i);
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    let close = close?;
                    arg = Some(&stripped[..close]);
                    after = &stripped[close + 1..];
                }
                pseudos.push(parse_pseudo(name, arg)?);
                rest = after;
            }
            _ => return None,
        }
    }
    Some(Compound {
        tag,
        id,
        classes,
        pseudos,
        pseudo_elt,
    })
}

/// (id, class, type) specificity of one compound. `:not()`
/// itself adds nothing; its argument's specificity counts.
fn compound_specificity(compound: &Compound) -> (u32, u32, u32) {
    let mut s = (0u32, 0u32, 0u32);
    if compound.id.is_some() {
        s.0 += 1;
    }
    s.1 += compound.classes.len() as u32;
    for pseudo in &compound.pseudos {
        match pseudo {
            Pseudo::Not(inner) => {
                let (a, b, c) = compound_specificity(inner);
                s.0 += a;
                s.1 += b;
                s.2 += c;
            }
            Pseudo::Is(args) => {
                let best = args
                    .iter()
                    .map(compound_specificity)
                    .max()
                    .unwrap_or((0, 0, 0));
                s.0 += best.0;
                s.1 += best.1;
                s.2 += best.2;
            }
            Pseudo::Where(_) => {}
            _ => s.1 += 1,
        }
    }
    if compound.tag.is_some() {
        s.2 += 1;
    }
    if compound.pseudo_elt.is_some() {
        s.2 += 1;
    }
    s
}

fn parse_selector(text: &str) -> Option<Selector> {
    // Tokenize into compound strings and combinators, honoring
    // parentheses (for :nth-child(...)). Whitespace between
    // compounds that is not adjacent to an explicit combinator
    // is the descendant combinator.
    #[derive(Debug)]
    enum Tok {
        Compound(String),
        Comb(Combinator),
        Space,
    }
    let mut toks: Vec<Tok> = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c);
            }
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
                cur.push(c);
            }
            '>' | '+' | '~' if depth == 0 => {
                if !cur.is_empty() {
                    toks.push(Tok::Compound(std::mem::take(&mut cur)));
                }
                let comb = match c {
                    '>' => Combinator::Child,
                    '+' => Combinator::AdjacentSibling,
                    _ => Combinator::GeneralSibling,
                };
                toks.push(Tok::Comb(comb));
            }
            c if c.is_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    toks.push(Tok::Compound(std::mem::take(&mut cur)));
                }
                toks.push(Tok::Space);
            }
            _ => cur.push(c),
        }
    }
    if depth != 0 {
        return None;
    }
    if !cur.is_empty() {
        toks.push(Tok::Compound(cur));
    }

    let mut parts: Vec<Compound> = Vec::new();
    let mut combinators: Vec<Combinator> = Vec::new();
    let mut pending: Option<Combinator> = None;
    let mut expect_compound = true;
    for tok in toks {
        match tok {
            Tok::Space => {
                if !expect_compound && pending.is_none() {
                    pending = Some(Combinator::Descendant);
                }
            }
            Tok::Comb(c) => {
                if expect_compound {
                    return None;
                }
                pending = Some(c);
                expect_compound = true;
            }
            Tok::Compound(text) => {
                if !parts.is_empty() {
                    combinators.push(pending.take().unwrap_or(Combinator::Descendant));
                } else if pending.is_some() {
                    return None;
                }
                parts.push(parse_compound(&text)?);
                expect_compound = false;
            }
        }
    }
    if parts.is_empty() {
        return None;
    }
    // A pseudo-element may only appear on the last compound.
    if parts[..parts.len().saturating_sub(1)]
        .iter()
        .any(|c| c.pseudo_elt.is_some())
    {
        return None;
    }
    let mut specificity = (0u32, 0u32, 0u32);
    for compound in &parts {
        let (a, b, c) = compound_specificity(compound);
        specificity.0 += a;
        specificity.1 += b;
        specificity.2 += c;
    }
    Some(Selector {
        parts,
        combinators,
        specificity,
    })
}

fn parse_declarations(block: &str) -> Vec<(String, String)> {
    // Split on ';' outside string literals (content values
    // may contain semicolons).
    fn push_decl(out: &mut Vec<(String, String)>, decl: &str) {
        if let Some((name, value)) = decl.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim().to_string();
            if !name.is_empty() && !value.is_empty() {
                out.push((name, value));
            }
        }
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = block.chars();
    while let Some(c) = chars.next() {
        match quote {
            Some(q) => {
                cur.push(c);
                if c == '\\' {
                    if let Some(n) = chars.next() {
                        cur.push(n);
                    }
                } else if c == q {
                    quote = None;
                }
            }
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                    cur.push(c);
                } else if c == ';' {
                    push_decl(&mut out, &cur);
                    cur.clear();
                } else {
                    cur.push(c);
                }
            }
        }
    }
    push_decl(&mut out, &cur);
    out
}

/// Evaluates a media query list against the viewport width.
/// Supported subset: media types `all`/`screen` (match) and
/// `print` (no match), `not`/`only` prefixes, `and` conjunctions,
/// comma-separated alternatives, and the width features
/// `min-width`, `max-width`, `width` (in px). Unknown features
/// make their alternative fail.
pub(crate) fn media_matches(query: &str, viewport_width: f64) -> bool {
    fn media_length(v: &str) -> Option<f64> {
        let v = v.trim().to_ascii_lowercase();
        let num = v.strip_suffix("px").unwrap_or(&v);
        num.trim().parse::<f64>().ok()
    }
    for alt in query.split(',') {
        let alt = alt.trim().to_ascii_lowercase();
        if alt.is_empty() {
            continue;
        }
        let (negate, body) = if let Some(rest) = alt.strip_prefix("not ") {
            (true, rest.trim())
        } else if let Some(rest) = alt.strip_prefix("only ") {
            (false, rest.trim())
        } else {
            (false, alt.as_str())
        };
        let mut ok = true;
        for term in body.split(" and ") {
            let term = term.trim();
            if term.is_empty() || term == "all" || term == "screen" || term == "only" {
                continue;
            }
            if term == "print" || term == "speech" {
                ok = false;
                break;
            }
            if let Some(inner) = term.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
                match inner.split_once(':') {
                    Some((feature, value)) => {
                        let feature = feature.trim();
                        let Some(v) = media_length(value) else {
                            ok = false;
                            break;
                        };
                        let satisfied = match feature {
                            "min-width" => viewport_width >= v,
                            "max-width" => viewport_width <= v,
                            "width" => viewport_width == v,
                            _ => false,
                        };
                        if !satisfied {
                            ok = false;
                            break;
                        }
                    }
                    None => {
                        // Bare feature like `(color)`: unsupported.
                        ok = false;
                        break;
                    }
                }
                continue;
            }
            // Unknown bare term.
            ok = false;
            break;
        }
        if ok != negate {
            return true;
        }
    }
    false
}

/// Parses a stylesheet into rules, in source order. Handles
/// `@media` blocks (evaluated against `viewport_width`) and
/// skips other at-rules; malformed chunks are skipped.
pub(crate) fn parse_stylesheet(css: &str, viewport_width: f64) -> Vec<Rule> {
    let css = strip_comments(css);
    let mut rules = Vec::new();
    parse_rule_list(&css, viewport_width, true, &mut rules);
    rules
}

fn parse_rule_list(css: &str, viewport_width: f64, active: bool, rules: &mut Vec<Rule>) {
    let mut rest = css;
    loop {
        // Find the next block opener or statement terminator.
        let mut scan = rest.char_indices().peekable();
        let mut boundary: Option<(usize, char)> = None;
        while let Some((i, c)) = scan.next() {
            if c == '{' || c == ';' {
                boundary = Some((i, c));
                break;
            }
        }
        let Some((idx, kind)) = boundary else {
            break;
        };
        let prelude = rest[..idx].trim();
        if kind == ';' {
            // Statement (e.g. `@import ...;`): skip.
            rest = &rest[idx + 1..];
            continue;
        }
        // Block rule: find the matching close brace (nesting-aware).
        let after_open = &rest[idx + 1..];
        let mut depth = 1i32;
        let mut close_idx: Option<usize> = None;
        for (i, c) in after_open.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        close_idx = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close) = close_idx else {
            break;
        };
        let block = &after_open[..close];
        rest = &after_open[close + 1..];

        if let Some(query) = prelude.to_ascii_lowercase().strip_prefix("@media") {
            let query = query.trim();
            // Ensure `@media` is a whole word (not `@mediafoo`).
            let whole = query.is_empty()
                || query.starts_with('(')
                || query.starts_with("not ")
                || query.starts_with("only ")
                || query.starts_with("all")
                || query.starts_with("screen")
                || query.starts_with("print")
                || query.starts_with("speech");
            if whole {
                let inner_active = active && media_matches(query, viewport_width);
                parse_rule_list(block, viewport_width, inner_active, rules);
                continue;
            }
        }
        if prelude.is_empty() || prelude.starts_with('@') {
            continue;
        }
        if !active {
            continue;
        }
        let mut selectors = Vec::new();
        for part in split_top_level_commas(prelude) {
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
}

// ---------------------------------------------------------------------
// Selector matching

fn element_classes(doc: &Document, node: NodeId) -> Vec<String> {
    doc.get_attribute(node, "class")
        .map(|v| v.split_whitespace().map(|s| s.to_string()).collect())
        .unwrap_or_default()
}

/// Element siblings of `node` (itself included), in document
/// order. Empty if `node` has no parent.
fn element_siblings(doc: &Document, node: NodeId) -> Vec<NodeId> {
    let Some(parent) = doc.node(node).parent else {
        return vec![node];
    };
    doc.node(parent)
        .children
        .iter()
        .copied()
        .filter(|&id| doc.element_name(id).is_some())
        .collect()
}

fn nth_matches(index1: i32, a: i32, b: i32) -> bool {
    // 1-based index matches An+B for some integer n >= 0.
    if a == 0 {
        return index1 == b;
    }
    let diff = index1 - b;
    diff % a == 0 && diff / a >= 0
}

fn pseudo_matches(
    doc: &Document,
    node: NodeId,
    pseudo: &Pseudo,
    fragment: Option<&str>,
) -> bool {
    match pseudo {
        Pseudo::Root => doc.node(node).parent.is_none() || doc.element_name(doc.node(node).parent.unwrap_or(node)).is_none(),
        Pseudo::Empty => doc
            .node(node)
            .children
            .iter()
            .all(|&id| matches!(&doc.node(id).kind, kimia_dom::NodeKind::Text(t) if !t.is_empty()) == false
                && !matches!(&doc.node(id).kind, kimia_dom::NodeKind::Element { .. })),
        Pseudo::Target => {
            fragment.map_or(false, |f| doc.get_attribute(node, "id") == Some(f))
        }
        Pseudo::Not(inner) => !compound_matches(doc, node, inner, fragment),
        Pseudo::Is(args) | Pseudo::Where(args) => {
            args.iter().any(|c| compound_matches(doc, node, c, fragment))
        }
        _ => {
            let siblings = element_siblings(doc, node);
            let pos = siblings.iter().position(|&id| id == node);
            let Some(pos) = pos else {
                return false;
            };
            let total = siblings.len() as i32;
            let from_start = pos as i32 + 1;
            let from_end = total - pos as i32;
            let of_type = |id: NodeId| doc.element_name(id) == doc.element_name(node);
            let type_list: Vec<NodeId> = siblings.iter().copied().filter(|&id| of_type(id)).collect();
            let tpos = type_list.iter().position(|&id| id == node).unwrap_or(0) as i32;
            let t_from_start = tpos + 1;
            let t_from_end = type_list.len() as i32 - tpos;
            match pseudo {
                Pseudo::FirstChild => from_start == 1,
                Pseudo::LastChild => from_end == 1,
                Pseudo::OnlyChild => total == 1,
                Pseudo::FirstOfType => t_from_start == 1,
                Pseudo::LastOfType => t_from_end == 1,
                Pseudo::OnlyOfType => type_list.len() == 1,
                Pseudo::NthChild(a, b) => nth_matches(from_start, *a, *b),
                Pseudo::NthLastChild(a, b) => nth_matches(from_end, *a, *b),
                Pseudo::NthOfType(a, b) => nth_matches(t_from_start, *a, *b),
                Pseudo::NthLastOfType(a, b) => nth_matches(t_from_end, *a, *b),
                Pseudo::Root
                | Pseudo::Empty
                | Pseudo::Target
                | Pseudo::Not(_)
                | Pseudo::Is(_)
                | Pseudo::Where(_) => {
                    unreachable!()
                }
            }
        }
    }
}

fn compound_matches(
    doc: &Document,
    node: NodeId,
    compound: &Compound,
    fragment: Option<&str>,
) -> bool {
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
    for pseudo in &compound.pseudos {
        if !pseudo_matches(doc, node, pseudo, fragment) {
            return false;
        }
    }
    true
}

fn previous_element_sibling(doc: &Document, node: NodeId) -> Option<NodeId> {
    let parent = doc.node(node).parent?;
    let siblings = &doc.node(parent).children;
    let pos = siblings.iter().position(|&id| id == node)?;
    siblings[..pos]
        .iter()
        .rev()
        .copied()
        .find(|&id| doc.element_name(id).is_some())
}

fn selector_matches_at(
    doc: &Document,
    node: NodeId,
    selector: &Selector,
    idx: usize,
    fragment: Option<&str>,
) -> bool {
    if !compound_matches(doc, node, &selector.parts[idx], fragment) {
        return false;
    }
    if idx == 0 {
        return true;
    }
    match selector.combinators[idx - 1] {
        Combinator::Child => match doc.node(node).parent {
            Some(parent) if doc.element_name(parent).is_some() => {
                selector_matches_at(doc, parent, selector, idx - 1, fragment)
            }
            _ => false,
        },
        Combinator::Descendant => {
            let mut ancestor = doc.node(node).parent;
            while let Some(id) = ancestor {
                if doc.element_name(id).is_some() && selector_matches_at(doc, id, selector, idx - 1, fragment) {
                    return true;
                }
                ancestor = doc.node(id).parent;
            }
            false
        }
        Combinator::AdjacentSibling => match previous_element_sibling(doc, node) {
            Some(sib) => selector_matches_at(doc, sib, selector, idx - 1, fragment),
            None => false,
        },
        Combinator::GeneralSibling => {
            let mut sib = previous_element_sibling(doc, node);
            while let Some(id) = sib {
                if selector_matches_at(doc, id, selector, idx - 1, fragment) {
                    return true;
                }
                sib = previous_element_sibling(doc, id);
            }
            false
        }
    }
}

fn selector_matches(
    doc: &Document,
    node: NodeId,
    selector: &Selector,
    fragment: Option<&str>,
) -> bool {
    selector_matches_at(doc, node, selector, selector.parts.len() - 1, fragment)
}

// ---------------------------------------------------------------------
// Value parsing

fn parse_one_track(t: &str, out: &mut Vec<TrackSize>) {
    if t == "auto" {
        out.push(TrackSize::Auto);
    } else if let Some(num) = t.strip_suffix("fr") {
        if let Ok(f) = num.trim().parse::<f64>() {
            if f >= 0.0 {
                out.push(TrackSize::Fr(f));
            }
        }
    } else if let Some(l) = parse_length(t) {
        out.push(TrackSize::Length(l));
    }
}

/// Splits a track-list on top-level whitespace (function calls
/// like `repeat(...)`/`minmax(...)` stay intact).
fn split_tracks(value: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for c in value.chars() {
        match c {
            '(' => {
                depth += 1;
                cur.push(c);
            }
            ')' => {
                depth -= 1;
                cur.push(c);
            }
            c if c.is_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Minimum of a lone `minmax(min, ...)` track, if present.
fn minmax_min(value: &str) -> Option<Length> {
    let inner = value.trim().strip_prefix("minmax(")?.strip_suffix(')')?;
    parse_length(inner.split(',').next()?.trim())
}

fn parse_counter_list(value: &str, default: i64) -> Vec<(String, i64)> {
    let v = value.trim();
    if v.is_empty() || v.eq_ignore_ascii_case("none") {
        return Vec::new();
    }
    let tokens: Vec<&str> = v.split_whitespace().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let name = tokens[i];
        i += 1;
        if name.parse::<i64>().is_ok() {
            continue;
        }
        let mut val = default;
        if i < tokens.len() {
            if let Ok(n) = tokens[i].parse::<i64>() {
                val = n;
                i += 1;
            }
        }
        out.push((name.to_string(), val));
    }
    out
}

fn parse_background_position(value: &str) -> (Length, Length) {
    let zero = Length::Percent(0.0);
    let mid = Length::Percent(50.0);
    let mut x: Option<Length> = None;
    let mut y: Option<Length> = None;
    for tok in value.trim().split_whitespace() {
        let t = tok.to_ascii_lowercase();
        match t.as_str() {
            "left" => x = Some(Length::Percent(0.0)),
            "right" => x = Some(Length::Percent(100.0)),
            "top" => y = Some(Length::Percent(0.0)),
            "bottom" => y = Some(Length::Percent(100.0)),
            "center" => {
                if x.is_none() {
                    x = Some(mid);
                } else {
                    y = Some(mid);
                }
            }
            _ => {
                let len = parse_length(&t).unwrap_or(zero);
                if x.is_none() {
                    x = Some(len);
                } else if y.is_none() {
                    y = Some(len);
                }
            }
        }
    }
    (x.unwrap_or(mid), y.unwrap_or(mid))
}

fn parse_grid_areas(value: &str) -> Option<Vec<Vec<Option<String>>>> {
    let mut rows: Vec<Vec<Option<String>>> = Vec::new();
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '"' || c == '\'' {
            let mut text = String::new();
            for ch in chars.by_ref() {
                if ch == c {
                    break;
                }
                text.push(ch);
            }
            let cells: Vec<Option<String>> = text
                .split_whitespace()
                .map(|t| if t == "." { None } else { Some(t.to_string()) })
                .collect();
            if !cells.is_empty() {
                rows.push(cells);
            }
        }
    }
    if rows.is_empty() {
        return None;
    }
    let width = rows[0].len();
    if width == 0 || rows.iter().any(|r| r.len() != width) {
        return None;
    }
    Some(rows)
}

fn parse_track_list(value: &str) -> Vec<TrackSize> {
    let mut out = Vec::new();
    for tok in split_tracks(&value.to_ascii_lowercase()) {
        if let Some(inner) = tok
            .strip_prefix("repeat(")
            .and_then(|r| r.strip_suffix(')'))
        {
            // repeat(count, tracks...): fixed counts expand;
            // auto-fill/auto-fit repeats size from content and
            // are treated as a single auto track.
            let (count_s, rest) = match inner.split_once(',') {
                Some((c, rest)) => (c.trim(), rest),
                None => continue,
            };
            if count_s == "auto-fill" || count_s == "auto-fit" {
                // Expanded at layout time (needs the container
                // size); only a lone length/minmax-fr track is
                // supported, anything else degrades to auto.
                let pattern = parse_track_list(rest);
                match pattern.as_slice() {
                    [TrackSize::Length(l)] => {
                        out.push(TrackSize::AutoRepeatLength(*l));
                    }
                    [TrackSize::Fr(f)] => {
                        match minmax_min(rest) {
                            Some(min) => out.push(TrackSize::AutoRepeatMinMax {
                                min,
                                fr: *f,
                            }),
                            None => out.push(TrackSize::Fr(*f)),
                        }
                    }
                    _ => out.push(TrackSize::Auto),
                }
                continue;
            }
            let Ok(n) = count_s.parse::<usize>() else {
                continue;
            };
            if n == 0 || n > 64 {
                continue;
            }
            let pattern = parse_track_list(rest);
            if pattern.is_empty() {
                continue;
            }
            for _ in 0..n {
                out.extend(pattern.iter().copied());
            }
        } else if let Some(inner) = tok
            .strip_prefix("minmax(")
            .and_then(|r| r.strip_suffix(')'))
        {
            // minmax(min, max): a flexible max wins; otherwise
            // the max length is the floor when the min is auto/fr.
            let mut parts = inner.split(',').map(str::trim);
            let (lo, hi) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            let fr = hi.strip_suffix("fr").and_then(|n| n.parse::<f64>().ok());
            if let Some(f) = fr.filter(|f| *f >= 0.0) {
                out.push(TrackSize::Fr(f));
            } else if hi == "auto" || lo == "auto" || fr.is_some() {
                out.push(TrackSize::Auto);
            } else if let Some(l) = parse_length(hi) {
                out.push(TrackSize::Length(l));
            } else if let Some(l) = parse_length(lo) {
                out.push(TrackSize::Length(l));
            }
        } else {
            parse_one_track(&tok, &mut out);
        }
    }
    out
}

/// Parses a `grid-column`/`grid-row` line placement value into
/// (start line, span). Negative lines become auto (unsupported).
fn parse_grid_line(value: &str) -> (Option<i32>, i32) {
    fn tok(t: &str) -> (Option<i32>, Option<i32>) {
        // (line, span)
        let t = t.trim().to_ascii_lowercase();
        if let Some(rest) = t.strip_prefix("span") {
            let n = rest.trim().parse::<i32>().ok().filter(|&n| n > 0);
            (None, Some(n.unwrap_or(1)))
        } else if let Ok(n) = t.parse::<i32>() {
            (Some(n), None)
        } else {
            (None, None)
        }
    }
    let parts: Vec<&str> = value.split('/').collect();
    let first = tok(parts.first().copied().unwrap_or(""));
    match parts.get(1) {
        None => (first.0.filter(|&n| n >= 1), first.1.unwrap_or(1)),
        Some(second) => {
            let second = tok(second);
            let span = match (first.1, second.1, first.0, second.0) {
                (Some(s), _, _, _) => s,
                (_, Some(s), _, _) => s,
                (_, _, Some(a), Some(b)) if b > a => b - a,
                _ => 1,
            };
            (first.0.filter(|&n| n >= 1), span.max(1))
        }
    }
}

/// Parses `aspect-ratio`: `auto` (no ratio), a number
/// (`2` = 2/1), a fraction (`16/9`), or `auto` followed by a
/// fraction (the fraction is used for sizing here).
fn parse_aspect_ratio(value: &str) -> Option<f64> {
    let v = value.trim().to_ascii_lowercase();
    let v = v.strip_prefix("auto").map(str::trim).unwrap_or(v.as_str());
    if v.is_empty() {
        return None;
    }
    if let Some((w, h)) = v.split_once('/') {
        let w: f64 = w.trim().parse().ok()?;
        let h: f64 = h.trim().parse().ok()?;
        return if w > 0.0 && h > 0.0 { Some(w / h) } else { None };
    }
    match v.parse::<f64>() {
        Ok(n) if n > 0.0 => Some(n),
        _ => None,
    }
}

fn parse_align(value: &str) -> Option<AlignItems> {
    Some(match value.trim().to_ascii_lowercase().as_str() {
        "stretch" => AlignItems::Stretch,
        "flex-start" | "start" => AlignItems::FlexStart,
        "flex-end" | "end" => AlignItems::FlexEnd,
        "center" => AlignItems::Center,
        "auto" | "normal" => AlignItems::Auto,
        _ => return None,
    })
}

/// Recursive-descent parser for `calc()` expressions:
/// `+`/`-` over terms, `*`/`/` by unitless scalars,
/// parentheses and nested `calc()` allowed.
struct CalcParser {
    cs: Vec<char>,
    pos: usize,
}

impl CalcParser {
    fn peek(&self) -> Option<char> {
        self.cs.get(self.pos).copied()
    }
    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(c) if c.is_whitespace()) {
            self.pos += 1;
        }
    }
    fn rest_starts_with(&self, s: &str) -> bool {
        self.cs[self.pos..].iter().collect::<String>().starts_with(s)
    }
    fn parse_expr(&mut self) -> Option<CalcVal> {
        let mut v = self.parse_term()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some('+') => {
                    self.pos += 1;
                    v = v.add(self.parse_term()?);
                }
                Some('-') => {
                    self.pos += 1;
                    v = v.sub(self.parse_term()?);
                }
                _ => break,
            }
        }
        Some(v)
    }
    fn parse_term(&mut self) -> Option<CalcVal> {
        let mut v = self.parse_factor()?;
        loop {
            self.skip_ws();
            match self.peek() {
                Some('*') => {
                    self.pos += 1;
                    v = v.mul(self.parse_factor()?)?;
                }
                Some('/') => {
                    self.pos += 1;
                    v = v.div(self.parse_factor()?)?;
                }
                _ => break,
            }
        }
        Some(v)
    }
    fn parse_factor(&mut self) -> Option<CalcVal> {
        self.skip_ws();
        if self.peek() == Some('(') {
            self.pos += 1;
            let v = self.parse_expr()?;
            self.skip_ws();
            if self.peek() != Some(')') {
                return None;
            }
            self.pos += 1;
            return Some(v);
        }
        if self.rest_starts_with("calc(") {
            self.pos += 5;
            let v = self.parse_expr()?;
            self.skip_ws();
            if self.peek() != Some(')') {
                return None;
            }
            self.pos += 1;
            return Some(v);
        }
        self.parse_number()
    }
    fn parse_number(&mut self) -> Option<CalcVal> {
        let start = self.pos;
        if matches!(self.peek(), Some('-') | Some('+')) {
            self.pos += 1;
        }
        let mut seen_digit = false;
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                seen_digit = true;
                self.pos += 1;
            } else if c == '.' {
                self.pos += 1;
            } else if c == 'e' || c == 'E' {
                // Exponent only when digits follow (else the
                // 'e' begins a unit like `em`).
                let save = self.pos;
                self.pos += 1;
                if matches!(self.peek(), Some('+') | Some('-')) {
                    self.pos += 1;
                }
                if matches!(self.peek(), Some(d) if d.is_ascii_digit()) {
                    while matches!(self.peek(), Some(d) if d.is_ascii_digit()) {
                        self.pos += 1;
                    }
                } else {
                    self.pos = save;
                    break;
                }
            } else {
                break;
            }
        }
        if !seen_digit {
            return None;
        }
        let num_str: String = self.cs[start..self.pos].iter().collect();
        let n: f64 = num_str.parse().ok()?;
        let unit_start = self.pos;
        while matches!(self.peek(), Some(c) if c.is_ascii_alphabetic() || c == '%') {
            self.pos += 1;
        }
        let unit: String = self.cs[unit_start..self.pos]
            .iter()
            .collect::<String>()
            .to_ascii_lowercase();
        Some(match unit.as_str() {
            "" => CalcVal::unitless(n),
            "px" => CalcVal { px: n, em: 0.0, pct: 0.0, num: 0.0 },
            "em" => CalcVal { px: 0.0, em: n, pct: 0.0, num: 0.0 },
            "%" => CalcVal { px: 0.0, em: 0.0, pct: n, num: 0.0 },
            _ => return None,
        })
    }
}

/// Parses the argument list of a `min(`/`max(`/`clamp(`
/// function: comma-separated calc expressions up to the
/// closing paren. The parser sits just past the opening.
fn parse_math_args(parser: &mut CalcParser) -> Option<Vec<CalcVal>> {
    let mut args = Vec::new();
    loop {
        parser.skip_ws();
        args.push(parser.parse_expr()?);
        parser.skip_ws();
        match parser.peek() {
            Some(',') => {
                parser.pos += 1;
            }
            Some(')') => {
                parser.pos += 1;
                return Some(args);
            }
            _ => return None,
        }
    }
}

fn parse_length(value: &str) -> Option<Length> {
    let trimmed = value.trim();
    let lower_head: String = trimmed.chars().take(6).collect::<String>().to_ascii_lowercase();
    if lower_head.starts_with("calc(")
        || lower_head.starts_with("min(")
        || lower_head.starts_with("max(")
        || lower_head.starts_with("clamp(")
    {
        let mut parser = CalcParser {
            cs: trimmed.chars().collect(),
            pos: 0,
        };
        let head_len = lower_head.find('(').unwrap() + 1;
        let func = lower_head[..head_len].to_string();
        parser.pos = head_len;
        let out = if func == "calc(" {
            let v = parser.parse_expr()?;
            parser.skip_ws();
            if parser.peek() != Some(')') {
                return None;
            }
            parser.pos += 1;
            Length::Calc(v)
        } else {
            let args = parse_math_args(&mut parser)?;
            match func.as_str() {
                "min(" => Length::Min(CalcList::from_slice(&args)?),
                "max(" => Length::Max(CalcList::from_slice(&args)?),
                "clamp(" => {
                    if args.len() != 3 {
                        return None;
                    }
                    let mut it = args.into_iter();
                    Length::Clamp(it.next()?, it.next()?, it.next()?)
                }
                _ => return None,
            }
        };
        parser.skip_ws();
        if parser.pos != parser.cs.len() {
            return None;
        }
        return Some(out);
    }
    let v = trimmed.to_ascii_lowercase();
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

/// Extracts the URL from a `background-image` value:
/// `url(...)` (quoted or not). Gradients/`none` -> None.
fn parse_url_value(value: &str) -> Option<String> {
    let v = value.trim();
    let lower = v.to_ascii_lowercase();
    let start = lower.find("url(")? + 4;
    let rest = &v[start..];
    let end = rest.find(')')?;
    let inner = rest[..end].trim();
    let inner = inner
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| inner.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .unwrap_or(inner);
    let inner = inner.trim();
    if inner.is_empty() {
        None
    } else {
        Some(inner.to_string())
    }
}

/// A parsed `linear-gradient()`: CSS angle in degrees
/// (0 = to top, 90 = to right) and color stops with
/// positions as fractions (0..1 along the gradient line).
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub angle_deg: f64,
    pub stops: Vec<(f64, Color)>,
}

fn parse_gradient_angle(part: &str) -> Option<f64> {
    let v = part.trim().to_ascii_lowercase();
    if let Some(rest) = v.strip_prefix("to ") {
        let mut angle: Option<f64> = None;
        for w in rest.split_whitespace() {
            let a = match w {
                "top" => 0.0,
                "right" => 90.0,
                "bottom" => 180.0,
                "left" => 270.0,
                _ => continue,
            };
            angle = Some(match angle {
                None => a,
                // Corner: average of the two sides.
                Some(prev) => {
                    let mut d = (a - prev).abs();
                    if d > 180.0 {
                        d = 360.0 - d;
                    }
                    if (a - prev).abs() > 180.0 {
                        // Wrap across 0 (e.g. left+top).
                        ((prev + a + 360.0) / 2.0) % 360.0
                    } else {
                        (prev + a) / 2.0
                    }
                }
            });
        }
        return angle;
    }
    for (suffix, factor) in [("deg", 1.0), ("rad", 57.29577951308232), ("grad", 0.9), ("turn", 360.0)] {
        if let Some(num) = v.strip_suffix(suffix) {
            if let Ok(n) = num.trim().parse::<f64>() {
                return Some(((n * factor) % 360.0 + 360.0) % 360.0);
            }
        }
    }
    None
}

/// Parses a `linear-gradient(...)` value. Pixel stop
/// positions are treated as unspecified (percentages of
/// the gradient line are modeled).
fn parse_linear_gradient(value: &str) -> Option<Gradient> {
    let v = value.trim();
    let lower = v.to_ascii_lowercase();
    let start = lower.find("linear-gradient(")? + "linear-gradient(".len();
    if !v[start..].trim_end().ends_with(')') {
        return None;
    }
    let inner = &v[start..v.len() - 1];
    let parts = split_top_level_commas(inner);
    let mut angle = 180.0f64; // to bottom
    let mut stop_parts: Vec<&str> = Vec::new();
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            if let Some(a) = parse_gradient_angle(part) {
                angle = a;
                continue;
            }
        }
        stop_parts.push(part);
    }
    if stop_parts.len() < 2 {
        return None;
    }
    let mut raw: Vec<(Option<f64>, Color)> = Vec::new();
    for part in &stop_parts {
        let text = part.trim();
        // Trailing position token?
        let (color_str, pos) = match text.rsplit_once(char::is_whitespace) {
            Some((head, last)) if last.ends_with('%') => {
                match last[..last.len() - 1].parse::<f64>() {
                    Ok(n) => (head.trim(), Some(n / 100.0)),
                    Err(_) => (text, None),
                }
            }
            Some((head, last)) => {
                // Length positions are not modeled but
                // must not poison the color parse.
                if parse_length(last).is_some() {
                    (head.trim(), None)
                } else {
                    (text, None)
                }
            }
            None => (text, None),
        };
        let color = parse_color(color_str)?;
        raw.push((pos, color));
    }
    // Resolve unspecified positions: ends default to
    // 0/1, interior runs spread evenly.
    let n = raw.len();
    let mut pos: Vec<f64> = raw.iter().map(|(p, _)| p.unwrap_or(f64::NAN)).collect();
    if pos[0].is_nan() {
        pos[0] = 0.0;
    }
    if pos[n - 1].is_nan() {
        pos[n - 1] = 1.0;
    }
    let mut i = 1;
    while i < n {
        if pos[i].is_nan() {
            let mut j = i;
            while pos[j].is_nan() {
                j += 1;
            }
            let (a, b) = (pos[i - 1], pos[j]);
            let span = (j - (i - 1)) as f64;
            for k in i..j {
                pos[k] = a + (b - a) * ((k - (i - 1)) as f64 / span);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    let stops = raw
        .into_iter()
        .zip(pos)
        .map(|((_, c), p)| (p.clamp(0.0, 1.0), c))
        .collect();
    Some(Gradient { angle_deg: angle, stops })
}

fn parse_color(value: &str) -> Option<Color> {
    let v = value.trim().to_ascii_lowercase();
    let named: Option<Color> = match v.as_str() {
        "black" => Some(Color { r: 0, g: 0, b: 0, a: 255 }),
        "white" => Some(Color { r: 255, g: 255, b: 255, a: 255 }),
        "red" => Some(Color { r: 255, g: 0, b: 0, a: 255 }),
        "green" => Some(Color { r: 0, g: 128, b: 0, a: 255 }),
        "blue" => Some(Color { r: 0, g: 0, b: 255, a: 255 }),
        "yellow" => Some(Color { r: 255, g: 255, b: 0, a: 255 }),
        "gray" | "grey" => Some(Color { r: 128, g: 128, b: 128, a: 255 }),
        "silver" => Some(Color { r: 192, g: 192, b: 192, a: 255 }),
        "maroon" => Some(Color { r: 128, g: 0, b: 0, a: 255 }),
        "purple" => Some(Color { r: 128, g: 0, b: 128, a: 255 }),
        "fuchsia" | "magenta" => Some(Color { r: 255, g: 0, b: 255, a: 255 }),
        "lime" => Some(Color { r: 0, g: 255, b: 0, a: 255 }),
        "olive" => Some(Color { r: 128, g: 128, b: 0, a: 255 }),
        "navy" => Some(Color { r: 0, g: 0, b: 128, a: 255 }),
        "aqua" | "cyan" => Some(Color { r: 0, g: 255, b: 255, a: 255 }),
        "teal" => Some(Color { r: 0, g: 128, b: 128, a: 255 }),
        "orange" => Some(Color { r: 255, g: 165, b: 0, a: 255 }),
        "pink" => Some(Color { r: 255, g: 192, b: 203, a: 255 }),
        "brown" => Some(Color { r: 165, g: 42, b: 42, a: 255 }),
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
                b: d(2) * 17, a: 255 });
        }
        if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            let pair = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
            if let (Some(r), Some(g), Some(b)) = (pair(0), pair(2), pair(4)) {
                return Some(Color { r, g, b, a: 255 });
            }
        }
        return None;
    }
    if let Some(inner) = v.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() == 4 {
            let mut rgba = [0u8; 4];
            for (i, part) in parts.iter().enumerate() {
                let part = part.trim();
                if i == 3 {
                    let a: f64 = if let Some(pct) = part.strip_suffix('%') {
                        (pct.parse::<f64>().ok()? / 100.0)
                    } else {
                        part.parse::<f64>().ok()?
                    };
                    rgba[i] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
                } else if let Some(pct) = part.strip_suffix('%') {
                    let n: f64 = pct.parse().ok()?;
                    rgba[i] = (n / 100.0 * 255.0).round().clamp(0.0, 255.0) as u8;
                } else {
                    let n: i32 = part.parse().ok()?;
                    rgba[i] = n.clamp(0, 255) as u8;
                }
            }
            return Some(Color {
                r: rgba[0],
                g: rgba[1],
                b: rgba[2],
                a: rgba[3],
            });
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
                b: rgb[2], a: 255 });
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

/// Substitutes `var(--name[, fallback])` references using
/// [props] (recursive, depth-capped). None when a reference
/// has no value and no fallback.
fn substitute_vars(value: &str, props: &[(String, String)], depth: usize) -> Option<String> {
    if depth > 16 {
        return None;
    }
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(idx) = rest.find("var(") {
        out.push_str(&rest[..idx]);
        let inner_start = idx + 4;
        let mut d = 1i32;
        let mut close = None;
        for (i, c) in rest[inner_start..].char_indices() {
            match c {
                '(' => d += 1,
                ')' => {
                    d -= 1;
                    if d == 0 {
                        close = Some(inner_start + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let close = close?;
        let inner = &rest[inner_start..close];
        let (name, fallback) = match split_first_top_level_comma(inner) {
            Some((n, f)) => (n.trim(), Some(f)),
            None => (inner.trim(), None),
        };
        if !name.starts_with("--") {
            return None;
        }
        let key = name.to_ascii_lowercase();
        let replacement = props
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.clone())
            .or_else(|| fallback.map(|f| f.trim().to_string()))?;
        let replacement = substitute_vars(&replacement, props, depth + 1)?;
        out.push_str(&replacement);
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    Some(out)
}

fn split_first_top_level_comma(s: &str) -> Option<(&str, &str)> {
    let mut d = 0i32;
    for (i, c) in s.char_indices() {
        match c {
            '(' => d += 1,
            ')' => d -= 1,
            ',' if d == 0 => return Some((&s[..i], &s[i + 1..])),
            _ => {}
        }
    }
    None
}

fn apply_declaration(style: &mut ComputedStyle, parent: &ComputedStyle, name: &str, value: &str) {
    // Custom property definition: stored raw for later var()
    // substitution (inherited through the style tree).
    if name.starts_with("--") {
        let props = Rc::make_mut(&mut style.custom_props);
        if let Some(slot) = props.iter_mut().find(|(k, _)| k == name) {
            slot.1 = value.trim().to_string();
        } else {
            props.push((name.to_string(), value.trim().to_string()));
        }
        return;
    }
    // var() substitution against this element's custom
    // properties; an unresolvable reference drops the
    // declaration (invalid at computed-value time).
    let resolved;
    let value = if value.contains("var(") {
        match substitute_vars(value, &style.custom_props, 0) {
            Some(v) => {
                resolved = v;
                resolved.as_str()
            }
            None => return,
        }
    } else {
        value
    };
    // line-clamp, including the vendor-prefixed alias name.
    if name.ends_with("line-clamp") {
        let v = value.trim().to_ascii_lowercase();
        style.line_clamp = if v == "none" {
            None
        } else {
            v.parse::<usize>().ok().filter(|&n| n >= 1)
        };
        return;
    }
    match name {
        "display" => match value.trim().to_ascii_lowercase().as_str() {
            "block" | "table-caption" => style.display = Display::Block,
            "inline" => style.display = Display::Inline,
            "inline-block" => style.display = Display::InlineBlock,
            "list-item" => {
                style.display = Display::Block;
                style.list_item = true;
            }
            "inline-flex" => style.display = Display::InlineFlex,
            "none" => style.display = Display::None,
            "table" => style.display = Display::Table,
            "flex" => style.display = Display::Flex,
            "grid" => style.display = Display::Grid,
            "table-row" => style.display = Display::TableRow,
            "table-row-group" => style.display = Display::TableRowGroup,
            "table-cell" => style.display = Display::TableCell,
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
        "margin-inline" | "margin-block" | "padding-inline" | "padding-block" => {
            let parts: Vec<Length> = value
                .split_whitespace()
                .filter_map(parse_length)
                .collect();
            let (i1, i2) = if name.contains("inline") { (3, 1) } else { (0, 2) };
            let arr = if name.starts_with("margin") {
                &mut style.margin
            } else {
                &mut style.padding
            };
            match parts.as_slice() {
                [a] => {
                    arr[i1] = *a;
                    arr[i2] = *a;
                }
                [a, b, ..] => {
                    arr[i1] = *a;
                    arr[i2] = *b;
                }
                _ => {}
            }
        }
        "inset-inline" | "inset-block" => {
            let parts: Vec<Length> = value
                .split_whitespace()
                .filter_map(parse_length)
                .collect();
            let inline = name == "inset-inline";
            let set = |style: &mut ComputedStyle, first: bool, l: Length| {
                if inline {
                    if first { style.left = l } else { style.right = l }
                } else if first {
                    style.top = l
                } else {
                    style.bottom = l
                }
            };
            match parts.as_slice() {
                [a] => {
                    set(style, true, *a);
                    set(style, false, *a);
                }
                [a, b, ..] => {
                    set(style, true, *a);
                    set(style, false, *b);
                }
                _ => {}
            }
        }
        "inset-inline-start" | "inset-inline-end" | "inset-block-start"
        | "inset-block-end" => {
            if let Some(l) = parse_length(value) {
                match name {
                    "inset-inline-start" => style.left = l,
                    "inset-inline-end" => style.right = l,
                    "inset-block-start" => style.top = l,
                    _ => style.bottom = l,
                }
            }
        }
        "margin-top" | "margin-right" | "margin-bottom" | "margin-left" | "padding-top"
        | "padding-right" | "padding-bottom" | "padding-left" | "margin-block-start"
        | "margin-block-end" | "margin-inline-start" | "margin-inline-end"
        | "padding-block-start" | "padding-block-end" | "padding-inline-start"
        | "padding-inline-end" => {
            // Logical names map to physical sides (LTR engine):
            // block-start=top, inline-end=right, block-end=bottom,
            // inline-start=left.
            if let Some(l) = parse_length(value) {
                let idx = match name {
                    "margin-top" | "padding-top" | "margin-block-start"
                    | "padding-block-start" => 0,
                    "margin-right" | "padding-right" | "margin-inline-end"
                    | "padding-inline-end" => 1,
                    "margin-bottom" | "padding-bottom" | "margin-block-end"
                    | "padding-block-end" => 2,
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
        "outline-width" => {
            let v = value.trim().to_ascii_lowercase();
            let w = match v.as_str() {
                "thin" => Some(1.0),
                "medium" => Some(3.0),
                "thick" => Some(5.0),
                _ => parse_length(&v)
                    .and_then(|l| l.resolve(style.font_size, None))
                    .map(|px| px.max(0.0)),
            };
            if let Some(w) = w {
                style.outline_width = w;
            }
        }
        "outline-offset" => {
            if let Some(px) = parse_length(value)
                .and_then(|l| l.resolve(style.font_size, None))
            {
                style.outline_offset = px;
            }
        }
        "outline-color" => {
            style.outline_color = parse_color(value.trim());
        }
        "outline-style" => {
            let v = value.trim().to_ascii_lowercase();
            if v == "none" || v == "hidden" {
                style.outline_width = 0.0;
            } else if matches!(
                v.as_str(),
                "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset"
                    | "outset" | "auto"
            ) && style.outline_width == 0.0 {
                style.outline_width = 3.0;
            }
        }
        "outline" => {
            // Shorthand: <width> <style> <color> in any order;
            // missing style means none; missing width is medium.
            let mut width: Option<f64> = None;
            let mut styled = false;
            let mut color: Option<Color> = None;
            for tok in value.split_whitespace() {
                let low = tok.to_ascii_lowercase();
                match low.as_str() {
                    "thin" => width = Some(1.0),
                    "medium" => width = Some(3.0),
                    "thick" => width = Some(5.0),
                    "none" | "hidden" => styled = false,
                    "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge"
                    | "inset" | "outset" | "auto" => styled = true,
                    _ => {
                        if let Some(px) = parse_length(tok)
                            .and_then(|l| l.resolve(style.font_size, None))
                        {
                            width = Some(px.max(0.0));
                        } else if let Some(c) = parse_color(tok) {
                            color = Some(c);
                        }
                    }
                }
            }
            style.outline_width = if styled { width.unwrap_or(3.0) } else { 0.0 };
            style.outline_color = color;
            style.outline_offset = 0.0;
        }
        "border-radius" | "border-top-left-radius" | "border-top-right-radius"
        | "border-bottom-left-radius" | "border-bottom-right-radius" => {
            // Subset: one radius for all corners; the
            // elliptical (slash) part is ignored.
            let head = value.split('/').next().unwrap_or(value);
            if let Some(tok) = head.split_whitespace().next() {
                if let Some(l) = parse_length(tok) {
                    style.border_radius = l;
                }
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
        "font-weight" => {
            let v = value.trim().to_ascii_lowercase();
            let w = match v.as_str() {
                "normal" => Some(400),
                "bold" => Some(700),
                // Relative to the inherited weight
                // (subset of the CSS table).
                "bolder" => Some(match parent.font_weight {
                    0..=300 => 400,
                    400..=500 => 700,
                    _ => 900,
                }),
                "lighter" => Some(match parent.font_weight {
                    0..=500 => 100,
                    600..=700 => 400,
                    _ => 700,
                }),
                _ => v.parse::<u16>().ok().map(|n| n.clamp(100, 900)),
            };
            if let Some(w) = w {
                style.font_weight = w;
            }
        }
        "font-style" => {
            let v = value.trim().to_ascii_lowercase();
            if v == "italic" || v == "oblique" {
                style.font_italic = true;
            } else if v == "normal" {
                style.font_italic = false;
            }
        }
        "font" => {
            // Subset shorthand: [style/variant/weight]*
            // <size>[/<line-height>] <family...>. Size,
            // line-height, weight and style are modeled;
            // unmentioned weight/style/line-height reset to
            // their initial values.
            style.font_weight = 400;
            style.font_italic = false;
            let mut size_set = false;
            for tok in value.split_whitespace() {
                if size_set {
                    break;
                }
                let (size_part, lh_part) = match tok.split_once('/') {
                    Some((a, b)) => (a, Some(b)),
                    None => (tok, None),
                };
                let low = size_part.to_ascii_lowercase();
                match low.as_str() {
                    "italic" | "oblique" => style.font_italic = true,
                    "bold" => style.font_weight = 700,
                    "normal" => {}
                    _ => {
                        if let Ok(n) = low.parse::<u16>() {
                            if (100..=900).contains(&n) {
                                style.font_weight = n;
                            }
                        }
                    }
                }
                let keyword_px = match low.as_str() {
                    "xx-small" => Some(9.0),
                    "x-small" => Some(10.0),
                    "small" => Some(13.0),
                    "medium" => Some(16.0),
                    "large" => Some(18.0),
                    "x-large" => Some(24.0),
                    "xx-large" => Some(32.0),
                    _ => None,
                };
                if let Some(px) = keyword_px {
                    style.font_size = px;
                    size_set = true;
                } else if let Some(pct) = low.strip_suffix('%') {
                    if let Ok(n) = pct.parse::<f64>() {
                        style.font_size = parent.font_size * n / 100.0;
                        size_set = true;
                    }
                } else if let Some(l) = parse_length(size_part) {
                    if let Some(px) = l.resolve(parent.font_size, None) {
                        style.font_size = px;
                        size_set = true;
                    }
                }
                if size_set {
                    match lh_part {
                        Some(lh) => {
                            let lhl = lh.to_ascii_lowercase();
                            if lhl == "normal" {
                                style.line_height = 1.2;
                            } else if let Ok(f) = lhl.parse::<f64>() {
                                style.line_height = f;
                            } else if let Some(l) = parse_length(lh) {
                                let px = match l {
                                    Length::Percent(p) => Some(style.font_size * p / 100.0),
                                    _ => l.resolve(style.font_size, None),
                                };
                                if let Some(px) = px {
                                    if style.font_size > 0.0 {
                                        style.line_height = px / style.font_size;
                                    }
                                }
                            }
                        }
                        None => style.line_height = 1.2,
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
                let px = match l {
                    Length::Percent(p) => Some(style.font_size * p / 100.0),
                    _ => l.resolve(style.font_size, None),
                };
                if let Some(px) = px {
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
        "object-fit" => {
            style.object_fit = match value.trim().to_ascii_lowercase().as_str() {
                "contain" => 1,
                "cover" => 2,
                "none" => 3,
                "scale-down" => 4,
                _ => 0,
            };
        }
        "background-position" => {
            style.background_pos = parse_background_position(value);
        }
        "background-size" => {
            // Only the keyword forms are modeled;
            // lengths behave as fill (stretch).
            style.background_fit = match value.trim().to_ascii_lowercase().as_str() {
                "contain" => 1,
                "cover" => 2,
                _ => 0,
            };
        }
        "background-image" => {
            if let Some(g) = parse_linear_gradient(value) {
                style.background_gradient = Some(g);
                style.background_image = None;
            } else {
                style.background_image = parse_url_value(value);
                style.background_gradient = None;
            }
        }
        "background" => {
            // Shorthand: take the first color token and
            // any url(...) image.
            if let Some(g) = parse_linear_gradient(value) {
                style.background_gradient = Some(g);
                style.background_image = None;
            } else {
                style.background_image = parse_url_value(value);
                style.background_gradient = None;
            }
            style.background_fit = 0;
            for token in value.split_whitespace() {
                if let Some(c) = parse_color(token) {
                    style.background = Some(c);
                    break;
                }
            }
        }
        "float" => match value.trim().to_ascii_lowercase().as_str() {
            "left" => style.float = FloatSide::Left,
            "right" => style.float = FloatSide::Right,
            "none" => style.float = FloatSide::None,
            _ => {}
        },
        "clear" => match value.trim().to_ascii_lowercase().as_str() {
            "left" => style.clear = ClearSide::Left,
            "right" => style.clear = ClearSide::Right,
            "both" => style.clear = ClearSide::Both,
            "none" => style.clear = ClearSide::None,
            _ => {}
        },
        "position" => match value.trim().to_ascii_lowercase().as_str() {
            "static" => style.position = Position::Static,
            "relative" => style.position = Position::Relative,
            "sticky" => style.position = Position::Sticky,
            "absolute" => style.position = Position::Absolute,
            "fixed" => style.position = Position::Fixed,
            _ => {}
        },
        "inset" => {
            let parts: Vec<Length> = value
                .split_whitespace()
                .filter_map(parse_length)
                .collect();
            match parts.as_slice() {
                [a] => {
                    style.top = *a;
                    style.right = *a;
                    style.bottom = *a;
                    style.left = *a;
                }
                [t, r] => {
                    style.top = *t;
                    style.bottom = *t;
                    style.right = *r;
                    style.left = *r;
                }
                [t, r, b] => {
                    style.top = *t;
                    style.right = *r;
                    style.bottom = *b;
                    style.left = *r;
                }
                [t, r, b, l, ..] => {
                    style.top = *t;
                    style.right = *r;
                    style.bottom = *b;
                    style.left = *l;
                }
                _ => {}
            }
        }
        "top" | "right" | "bottom" | "left" => {
            if let Some(l) = parse_length(value) {
                match name {
                    "top" => style.top = l,
                    "right" => style.right = l,
                    "bottom" => style.bottom = l,
                    _ => style.left = l,
                }
            }
        }
        "border-spacing" => {
            let parsed: Vec<Length> = value
                .split_whitespace()
                .filter_map(parse_length)
                .collect();
            match parsed.as_slice() {
                [a] => style.border_spacing = [*a, *a],
                [a, b, ..] => style.border_spacing = [*a, *b],
                _ => {}
            }
        }
        "list-style-type" => {
            if let Some(t) = parse_list_style_type(value) {
                style.list_style_type = t;
            }
        }
        "list-style" => {
            for tok in value.split_whitespace() {
                if let Some(t) = parse_list_style_type(tok) {
                    style.list_style_type = t;
                    break;
                }
            }
        }
        "columns" => {
            for tok in value.split_whitespace() {
                let low = tok.to_ascii_lowercase();
                if low == "auto" {
                    continue;
                }
                if let Ok(n) = low.parse::<u16>() {
                    style.column_count = n;
                } else if let Some(l) = parse_length(tok) {
                    style.column_width = l;
                }
            }
        }
        "column-count" => {
            if let Ok(n) = value.trim().parse::<u16>() {
                style.column_count = n;
            }
        }
        "column-width" => {
            if let Some(l) = parse_length(value) {
                style.column_width = l;
            }
        }
        "column-gap" => {
            if let Some(l) = parse_length(value) {
                style.column_gap = l;
            }
        }
        "column-rule-width" => {
            let v = value.trim().to_ascii_lowercase();
            let w = match v.as_str() {
                "thin" => Some(Length::Px(1.0)),
                "medium" => Some(Length::Px(3.0)),
                "thick" => Some(Length::Px(5.0)),
                _ => parse_length(&v),
            };
            if let Some(w) = w {
                style.column_rule_width = w;
            }
        }
        "column-rule-color" => {
            style.column_rule_color = parse_color(value.trim());
        }
        "column-rule-style" => {
            let v = value.trim().to_ascii_lowercase();
            if v == "none" || v == "hidden" {
                style.column_rule_width = Length::Px(0.0);
            } else if matches!(
                v.as_str(),
                "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset"
                    | "outset"
            ) && style.column_rule_width == Length::Px(0.0) {
                style.column_rule_width = Length::Px(3.0);
            }
        }
        "column-rule" => {
            // Shorthand: <width> <style> <color> any order.
            let mut width: Option<Length> = None;
            let mut styled = false;
            let mut color: Option<Color> = None;
            for tok in value.split_whitespace() {
                let low = tok.to_ascii_lowercase();
                match low.as_str() {
                    "thin" => width = Some(Length::Px(1.0)),
                    "medium" => width = Some(Length::Px(3.0)),
                    "thick" => width = Some(Length::Px(5.0)),
                    "none" | "hidden" => styled = false,
                    "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge"
                    | "inset" | "outset" => styled = true,
                    _ => {
                        if let Some(l) = parse_length(tok) {
                            width = Some(l);
                        } else if let Some(c) = parse_color(tok) {
                            color = Some(c);
                        }
                    }
                }
            }
            style.column_rule_width = if styled {
                width.unwrap_or(Length::Px(3.0))
            } else {
                Length::Px(0.0)
            };
            style.column_rule_color = color;
        }
        "transform" => {
            // Translations become the visual offset;
            // scale/rotate paint around the border-box
            // center. Percentages for translate resolve
            // against the border box at layout time. A
            // transform declaration replaces scale/rotate
            // from earlier declarations.
            style.transform_scale_x = 1.0;
            style.transform_scale_y = 1.0;
            style.transform_rotate_deg = 0.0;
            let mut rest = value.trim();
            while let Some(open) = rest.find('(') {
                let fname = rest[..open].trim().to_ascii_lowercase();
                let Some(close) = rest[open..].find(')') else {
                    break;
                };
                let args = &rest[open + 1..open + close];
                let mut lens: Vec<Length> = args
                    .split(',')
                    .filter_map(|a| parse_length(a.trim()))
                    .collect();
                match fname.as_str() {
                    "translate" => {
                        if let Some(x) = lens.first().copied() {
                            style.translate_x.push(x);
                        }
                        if let Some(y) = lens.get(1).copied() {
                            style.translate_y.push(y);
                        }
                    }
                    "translatex" => {
                        if let Some(x) = lens.pop() {
                            style.translate_x.push(x);
                        }
                    }
                    "translatey" => {
                        if let Some(y) = lens.pop() {
                            style.translate_y.push(y);
                        }
                    }
                    "scale" | "scalex" | "scaley" => {
                        let num = |a: &str| -> Option<f64> {
                            let a = a.trim();
                            if let Some(p) = a.strip_suffix('%') {
                                p.parse::<f64>().ok().map(|n| n / 100.0)
                            } else {
                                a.parse::<f64>().ok()
                            }
                        };
                        let parts: Vec<&str> = args.split(',').collect();
                        if fname == "scalex" {
                            if let Some(v) = parts.first().and_then(|a| num(a)) {
                                style.transform_scale_x *= v;
                            }
                        } else if fname == "scaley" {
                            if let Some(v) = parts.first().and_then(|a| num(a)) {
                                style.transform_scale_y *= v;
                            }
                        } else {
                            if let Some(v) = parts.first().and_then(|a| num(a)) {
                                style.transform_scale_x *= v;
                                style.transform_scale_y *= if parts.len() > 1 {
                                    parts[1].trim().parse::<f64>().unwrap_or(1.0)
                                } else {
                                    v
                                };
                            }
                        }
                    }
                    "rotate" => {
                        if let Some(a) = parse_gradient_angle(args.trim()) {
                            style.transform_rotate_deg += a;
                        }
                    }
                    _ => {}
                }
                rest = rest[open + close + 1..].trim_start();
            }
        }
        "break-inside" => {
            let v = value.trim().to_ascii_lowercase();
            style.break_inside_avoid =
                v == "avoid" || v == "avoid-page" || v == "avoid-column";
        }
        "column-span" => {
            style.column_span_all =
                value.trim().eq_ignore_ascii_case("all");
        }
        "counter-reset" => {
            style.counter_reset = parse_counter_list(value, 0);
        }
        "counter-increment" => {
            style.counter_increment = parse_counter_list(value, 1);
        }
        "content" => {
            let v = value.trim();
            style.content = if v.eq_ignore_ascii_case("none")
                || v.eq_ignore_ascii_case("normal")
            {
                None
            } else {
                Some(v.to_string())
            };
        }
        "aspect-ratio" => {
            style.aspect_ratio = parse_aspect_ratio(value);
        }
        "opacity" => {
            let v = value.trim();
            let parsed = if let Some(p) = v.strip_suffix('%') {
                p.trim().parse::<f64>().ok().map(|n| n / 100.0)
            } else {
                v.parse::<f64>().ok()
            };
            if let Some(o) = parsed {
                style.opacity = o.clamp(0.0, 1.0);
            }
        }
        "text-decoration" | "text-decoration-line" => {
            let mut bits = 0u8;
            for tok in value.split_whitespace() {
                match tok.to_ascii_lowercase().as_str() {
                    "underline" => bits |= 1,
                    "overline" => bits |= 2,
                    "line-through" => bits |= 4,
                    "none" => bits = 0,
                    "double" => style.deco_style = 1,
                    "dotted" => style.deco_style = 2,
                    "dashed" => style.deco_style = 3,
                    "wavy" => style.deco_style = 4,
                    "solid" => style.deco_style = 0,
                    other => {
                        if let Some(l) = parse_length(other) {
                            style.deco_thickness = l;
                        }
                    }
                }
            }
            style.text_decoration = bits;
        }
        "text-decoration-thickness" => {
            let v = value.trim();
            style.deco_thickness = if v.eq_ignore_ascii_case("auto") {
                Length::Auto
            } else {
                parse_length(v).unwrap_or(Length::Auto)
            };
        }
        "text-underline-offset" => {
            let v = value.trim();
            style.deco_offset = if v.eq_ignore_ascii_case("auto") {
                Length::Auto
            } else {
                parse_length(v).unwrap_or(Length::Auto)
            };
        }
        "text-decoration-style" => {
            style.deco_style = match value.trim().to_ascii_lowercase().as_str() {
                "double" => 1,
                "dotted" => 2,
                "dashed" => 3,
                "wavy" => 4,
                _ => 0,
            };
        }
        "box-shadow" => {
            if value.trim().eq_ignore_ascii_case("none") {
                style.box_shadow = Rc::new([]);
            } else {
                let mut shadows = Vec::new();
                for part in split_top_level_commas(value) {
                    let mut lengths: Vec<f64> = Vec::new();
                    let mut color: Option<Color> = None;
                    let mut inset = false;
                    for tok in part.split_whitespace() {
                        if tok.eq_ignore_ascii_case("inset") {
                            inset = true;
                            continue;
                        }
                        if color.is_none() {
                            if let Some(c) = parse_color(tok) {
                                color = Some(c);
                                continue;
                            }
                        }
                        if let Some(l) = parse_length(tok) {
                            if let Some(px) = l.resolve(style.font_size, None) {
                                lengths.push(px);
                            }
                        }
                    }
                    // <dx> <dy> [<blur>] [<spread>] [<color>] [inset]
                    if lengths.len() >= 2 {
                        shadows.push(BoxShadow {
                            dx: lengths[0],
                            dy: lengths[1],
                            spread: if lengths.len() >= 4 { lengths[3] } else { 0.0 },
                            inset,
                            color: color.unwrap_or(style.color),
                        });
                    }
                }
                style.box_shadow = shadows.into();
            }
        }
        "grid-auto-flow" => {
            style.grid_auto_flow_dense = value
                .split_whitespace()
                .any(|t| t.eq_ignore_ascii_case("dense"));
        }
        "caption-side" => {
            style.caption_side_bottom = value.trim().eq_ignore_ascii_case("bottom");
        }
        "order" => {
            if let Ok(n) = value.trim().parse::<i32>() {
                style.order = n;
            }
        }
        "text-shadow" => {
            if value.trim().eq_ignore_ascii_case("none") {
                style.text_shadow = Rc::new([]);
            } else {
                let mut shadows = Vec::new();
                for part in split_top_level_commas(value) {
                    let mut lengths: Vec<f64> = Vec::new();
                    let mut color: Option<Color> = None;
                    for tok in part.split_whitespace() {
                        if color.is_none() {
                            if let Some(c) = parse_color(tok) {
                                color = Some(c);
                                continue;
                            }
                        }
                        if let Some(l) = parse_length(tok) {
                            if let Some(px) = l.resolve(style.font_size, None) {
                                lengths.push(px);
                            }
                        }
                    }
                    // <dx> <dy> [<blur>] [<color>] — blur ignored.
                    if lengths.len() >= 2 {
                        shadows.push(TextShadow {
                            dx: lengths[0],
                            dy: lengths[1],
                            color: color.unwrap_or(style.color),
                        });
                    }
                }
                style.text_shadow = shadows.into();
            }
        }
        "text-overflow" => {
            style.text_overflow = match value.trim().to_ascii_lowercase().as_str() {
                "ellipsis" => TextOverflow::Ellipsis,
                "clip" => TextOverflow::Clip,
                _ => style.text_overflow,
            };
        }
        "overflow-wrap" | "word-wrap" => {
            style.overflow_wrap = match value.trim().to_ascii_lowercase().as_str() {
                "break-word" => OverflowWrap::BreakWord,
                "anywhere" => OverflowWrap::Anywhere,
                "normal" => OverflowWrap::Normal,
                _ => style.overflow_wrap,
            };
        }
        "word-break" => {
            style.word_break = match value.trim().to_ascii_lowercase().as_str() {
                "break-all" => WordBreak::BreakAll,
                "keep-all" => WordBreak::KeepAll,
                "normal" => WordBreak::Normal,
                _ => style.word_break,
            };
        }
        "text-indent" => {
            if let Some(l) = parse_length(value) {
                style.text_indent = l;
            }
        }
        "text-transform" => {
            style.text_transform = match value.trim().to_ascii_lowercase().as_str() {
                "uppercase" => TextTransform::Uppercase,
                "lowercase" => TextTransform::Lowercase,
                "capitalize" => TextTransform::Capitalize,
                "none" => TextTransform::None,
                _ => style.text_transform,
            };
        }
        "letter-spacing" => {
            if value.trim().eq_ignore_ascii_case("normal") {
                style.letter_spacing = Length::Auto;
            } else if let Some(l) = parse_length(value) {
                style.letter_spacing = l;
            }
        }
        "word-spacing" => {
            if value.trim().eq_ignore_ascii_case("normal") {
                style.word_spacing = Length::Auto;
            } else if let Some(l) = parse_length(value) {
                style.word_spacing = l;
            }
        }
        "box-sizing" => {
            match value.trim().to_ascii_lowercase().as_str() {
                "border-box" => style.box_sizing_border = true,
                "content-box" => style.box_sizing_border = false,
                _ => {}
            }
        }
        "overflow" | "overflow-x" | "overflow-y" => {
            // Any hidden/clip axis clips the padding box
            // (visible computes to auto per spec; we clip on
            // both axes in that case).
            if matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "hidden" | "clip"
            ) {
                style.overflow_hidden = true;
            }
        }
        "content-visibility" => {
            // hidden/collapse skip the subtree entirely in
            // this model (no offscreen rendering pass).
            if matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "hidden" | "collapse"
            ) {
                style.display = Display::None;
            }
        }
        "visibility" => {
            style.visibility_hidden = matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "hidden" | "collapse"
            );
        }
        "text-align" => {
            style.text_align = match value.trim().to_ascii_lowercase().as_str() {
                "right" => TextAlign::Right,
                "left" => TextAlign::Left,
                "start" => TextAlign::Start,
                "end" => TextAlign::End,
                "center" => TextAlign::Center,
                "justify" => TextAlign::Justify,
                "match-parent" => parent.text_align,
                _ => TextAlign::Left,
            };
        }
        "direction" => {
            style.direction_rtl = value.trim().eq_ignore_ascii_case("rtl");
        }
        "vertical-align" => {
            let v = value.trim().to_ascii_lowercase();
            style.vertical_align = match v.as_str() {
                "middle" => VerticalAlign::Middle,
                "top" => VerticalAlign::Top,
                "bottom" => VerticalAlign::Bottom,
                "sub" => VerticalAlign::Sub,
                "super" => VerticalAlign::Super,
                "text-top" => VerticalAlign::TextTop,
                "text-bottom" => VerticalAlign::TextBottom,
                _ => parse_length(&v)
                    .map(VerticalAlign::Length)
                    .unwrap_or(VerticalAlign::Baseline),
            };
        }
        "border-collapse" => match value.trim().to_ascii_lowercase().as_str() {
            "collapse" => style.border_collapse = true,
            "separate" => style.border_collapse = false,
            _ => {}
        },
        "grid-template-columns" => {
            style.grid_template_columns = parse_track_list(value);
        }
        "grid-template-rows" => {
            style.grid_template_rows = parse_track_list(value);
        }
        "grid-template-areas" => {
            if let Some(rows) = parse_grid_areas(value) {
                style.grid_template_areas = rows;
            }
        }
        "grid-area" => {
            let v = value.trim();
            if !v.contains('/') {
                // Single area name (custom ident); `auto` = none.
                let name = v.split_whitespace().next().unwrap_or("");
                if !name.is_empty() && name != "auto" {
                    style.grid_area_name = Some(name.to_string());
                }
            } else {
                // Numeric form: row-start / col-start / row-end / col-end.
                let parts: Vec<&str> = v.split('/').collect();
                if parts.len() == 4 {
                    let ints: Option<Vec<i32>> = parts
                        .iter()
                        .map(|part| part.trim().parse::<i32>().ok())
                        .collect();
                    if let Some(nums) = ints {
                        style.grid_row_start = Some(nums[0]);
                        style.grid_col_start = Some(nums[1]);
                        style.grid_row_span = (nums[2] - nums[0]).max(1);
                        style.grid_col_span = (nums[3] - nums[1]).max(1);
                    }
                }
            }
        }
        "grid-column" => {
            let (start, span) = parse_grid_line(value);
            style.grid_col_start = start;
            style.grid_col_span = span;
        }
        "grid-row" => {
            let (start, span) = parse_grid_line(value);
            style.grid_row_start = start;
            style.grid_row_span = span;
        }
        "grid-column-start" | "grid-row-start" => {
            let (line, _) = parse_grid_line(value);
            if name == "grid-column-start" {
                style.grid_col_start = line;
            } else {
                style.grid_row_start = line;
            }
        }
        "grid-column-end" | "grid-row-end" => {
            let is_col = name == "grid-column-end";
            let start = if is_col {
                style.grid_col_start
            } else {
                style.grid_row_start
            };
            let v = value.trim().to_ascii_lowercase();
            let span = if let Some(rest) = v.strip_prefix("span") {
                rest.trim().parse::<i32>().ok().filter(|&n| n > 0).unwrap_or(1)
            } else if let Ok(end) = v.parse::<i32>() {
                match start {
                    Some(a) if end > a => end - a,
                    _ => 1,
                }
            } else {
                1
            };
            if is_col {
                style.grid_col_span = span.max(1);
            } else {
                style.grid_row_span = span.max(1);
            }
        }
        "justify-items" => {
            if let Some(a) = parse_align(value) {
                style.justify_items = if a == AlignItems::Auto {
                    AlignItems::Stretch
                } else {
                    a
                };
            }
        }
        "justify-self" => {
            if let Some(a) = parse_align(value) {
                style.justify_self = a;
            }
        }
        "align-content" => match value.trim().to_ascii_lowercase().as_str() {
            "stretch" | "normal" => style.align_content = JustifyContent::Stretch,
            "flex-end" | "end" => style.align_content = JustifyContent::FlexEnd,
            "center" => style.align_content = JustifyContent::Center,
            "space-between" => style.align_content = JustifyContent::SpaceBetween,
            "space-around" => style.align_content = JustifyContent::SpaceAround,
            "space-evenly" => style.align_content = JustifyContent::SpaceEvenly,
            _ => style.align_content = JustifyContent::FlexStart,
        },
        "flex-direction" => match value.trim().to_ascii_lowercase().as_str() {
            "row" => style.flex_direction = FlexDirection::Row,
            "row-reverse" => style.flex_direction = FlexDirection::RowReverse,
            "column" => style.flex_direction = FlexDirection::Column,
            "column-reverse" => style.flex_direction = FlexDirection::ColumnReverse,
            _ => {}
        },
        "flex-wrap" => match value.trim().to_ascii_lowercase().as_str() {
            "nowrap" => style.flex_wrap = FlexWrap::NoWrap,
            "wrap" | "wrap-reverse" => style.flex_wrap = FlexWrap::Wrap,
            _ => {}
        },
        "justify-content" => match value.trim().to_ascii_lowercase().as_str() {
            "flex-start" => style.justify_content = JustifyContent::FlexStart,
            "flex-end" => style.justify_content = JustifyContent::FlexEnd,
            "center" => style.justify_content = JustifyContent::Center,
            "space-between" => style.justify_content = JustifyContent::SpaceBetween,
            "space-around" => style.justify_content = JustifyContent::SpaceAround,
            "space-evenly" => style.justify_content = JustifyContent::SpaceEvenly,
            _ => {}
        },
        "align-items" | "align-self" => {
            let target = if name == "align-items" {
                &mut style.align_items
            } else {
                &mut style.align_self
            };
            match value.trim().to_ascii_lowercase().as_str() {
                "stretch" => *target = AlignItems::Stretch,
                "flex-start" => *target = AlignItems::FlexStart,
                "flex-end" => *target = AlignItems::FlexEnd,
                "center" => *target = AlignItems::Center,
                "auto" => *target = AlignItems::Auto,
                "baseline" => *target = AlignItems::Baseline,
                _ => {}
            }
        }
        "flex-grow" => {
            if let Ok(v) = value.trim().parse::<f64>() {
                if v >= 0.0 {
                    style.flex_grow = v;
                }
            }
        }
        "flex-shrink" => {
            if let Ok(v) = value.trim().parse::<f64>() {
                if v >= 0.0 {
                    style.flex_shrink = v;
                }
            }
        }
        "flex-basis" => {
            if let Some(l) = parse_length(value) {
                style.flex_basis = l;
            }
        }
        "flex-flow" => {
            for tok in value.split_whitespace() {
                match tok.to_ascii_lowercase().as_str() {
                    "row" => style.flex_direction = FlexDirection::Row,
                    "row-reverse" => style.flex_direction = FlexDirection::RowReverse,
                    "column" => style.flex_direction = FlexDirection::Column,
                    "column-reverse" => style.flex_direction = FlexDirection::ColumnReverse,
                    "nowrap" => style.flex_wrap = FlexWrap::NoWrap,
                    "wrap" | "wrap-reverse" => style.flex_wrap = FlexWrap::Wrap,
                    _ => {}
                }
            }
        }
        "place-items" => {
            let toks: Vec<String> = value
                .split_whitespace()
                .map(|t| t.to_ascii_lowercase())
                .collect();
            let parse_ai = |t: &str| match t {
                "stretch" | "normal" => Some(AlignItems::Stretch),
                "flex-start" | "start" | "self-start" => Some(AlignItems::FlexStart),
                "flex-end" | "end" | "self-end" => Some(AlignItems::FlexEnd),
                "center" => Some(AlignItems::Center),
                _ => None,
            };
            if let Some(a) = toks.first().and_then(|t| parse_ai(t)) {
                style.align_items = a;
                // One value sets both axes (spec).
                style.justify_items =
                    toks.get(1).and_then(|t| parse_ai(t)).unwrap_or(a);
            }
        }
        "place-content" => {
            let toks: Vec<String> = value
                .split_whitespace()
                .map(|t| t.to_ascii_lowercase())
                .collect();
            let parse_jc = |t: &str| match t {
                "flex-start" | "start" => Some(JustifyContent::FlexStart),
                "flex-end" | "end" => Some(JustifyContent::FlexEnd),
                "center" => Some(JustifyContent::Center),
                "space-between" => Some(JustifyContent::SpaceBetween),
                "space-around" => Some(JustifyContent::SpaceAround),
                "space-evenly" => Some(JustifyContent::SpaceEvenly),
                "stretch" | "normal" => Some(JustifyContent::Stretch),
                _ => None,
            };
            if let Some(a) = toks.first().and_then(|t| parse_jc(t)) {
                style.align_content = a;
                style.justify_content =
                    toks.get(1).and_then(|t| parse_jc(t)).unwrap_or(a);
            }
        }
        "flex" => {
            // Subset shorthand: `flex: <grow> [<shrink>] [<basis>]`.
            let tokens: Vec<&str> = value.split_whitespace().collect();
            for (i, tok) in tokens.iter().enumerate() {
                if i == 0 {
                    if let Ok(v) = tok.parse::<f64>() {
                        style.flex_grow = v.max(0.0);
                        continue;
                    }
                }
                if i == 1 {
                    if let Ok(v) = tok.parse::<f64>() {
                        style.flex_shrink = v.max(0.0);
                        continue;
                    }
                }
                if let Some(l) = parse_length(tok) {
                    style.flex_basis = l;
                }
            }
        }
        "gap" | "row-gap" | "column-gap" => {
            let parse_gap = |v: &str| -> Vec<Length> {
                v.split_whitespace().filter_map(parse_length).collect()
            };
            match name {
                "row-gap" => {
                    if let Some(l) = parse_length(value) {
                        style.gap[0] = l;
                    }
                }
                "column-gap" => {
                    if let Some(l) = parse_length(value) {
                        style.gap[1] = l;
                    }
                }
                _ => match parse_gap(value).as_slice() {
                    [a] => style.gap = [*a, *a],
                    [a, b, ..] => style.gap = [*a, *b],
                    _ => {}
                },
            }
        }
        "min-width" => {
            if let Some(l) = parse_length(value) {
                style.min_width = l;
            }
        }
        "max-width" => {
            if let Some(l) = parse_length(value) {
                style.max_width = l;
            }
        }
        "min-height" => {
            if let Some(l) = parse_length(value) {
                style.min_height = l;
            }
        }
        "max-height" => {
            if let Some(l) = parse_length(value) {
                style.max_height = l;
            }
        }
        "white-space" => {
            style.white_space = match value.trim().to_ascii_lowercase().as_str() {
                "pre" => WhiteSpace::Pre,
                "nowrap" => WhiteSpace::NoWrap,
                "pre-wrap" | "break-spaces" => WhiteSpace::PreWrap,
                "pre-line" => WhiteSpace::PreLine,
                _ => WhiteSpace::Normal,
            };
        }
        _ => {}
    }
}

fn parse_list_style_type(v: &str) -> Option<ListStyleType> {
    Some(match v.trim().to_ascii_lowercase().as_str() {
        "disc" => ListStyleType::Disc,
        "circle" => ListStyleType::Circle,
        "square" => ListStyleType::Square,
        "decimal" => ListStyleType::Decimal,
        "lower-alpha" | "lower-latin" => ListStyleType::LowerAlpha,
        "upper-alpha" | "upper-latin" => ListStyleType::UpperAlpha,
        "lower-roman" => ListStyleType::LowerRoman,
        "upper-roman" => ListStyleType::UpperRoman,
        "none" => ListStyleType::None,
        _ => return None,
    })
}

/// Computes the style of an element: UA defaults, then author rules
/// by (specificity, source order), then the inline `style`.
pub(crate) fn computed_style(
    doc: &Document,
    node: NodeId,
    parent: &ComputedStyle,
    rules: &[Rule],
    order_offset: usize,
    fragment: Option<&str>,
) -> ComputedStyle {
    let tag = doc.element_name(node).unwrap_or("").to_string();
    let mut style = ua_style(&tag, parent);
    // The hidden attribute maps to display:none at UA level
    // (author display rules still override it); until-found
    // content stays rendered so find-in-page can reveal it.
    if let Some(h) = doc.get_attribute(node, "hidden") {
        if h != "until-found" {
            style.display = Display::None;
        }
    }
    // A <dialog> without open is not rendered; in-flow
    // rendering stands in for the top layer when open.
    if tag == "dialog" && doc.get_attribute(node, "open").is_none() {
        style.display = Display::None;
    }
    if tag == "input" {
        if let Some(t) = doc.get_attribute(node, "type") {
            if t.eq_ignore_ascii_case("hidden") {
                style.display = Display::None;
            }
        }
    }
    if tag == "a" {
        // UA default: hyperlinks are underlined; author
        // text-decoration rules below override this.
        if doc.get_attribute(node, "href").map_or(false, |h| !h.is_empty()) {
            style.text_decoration |= 1;
        }
    }

    let mut applicable: Vec<((u32, u32, u32), usize, &str, &str)> = Vec::new();
    for (rule_idx, rule) in rules.iter().enumerate() {
        let mut best: Option<(u32, u32, u32)> = None;
        for selector in &rule.selectors {
            if selector_matches(doc, node, selector, fragment) {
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
    // Custom properties first, so var() references resolve
    // regardless of declaration order within a block.
    for pass in 0..2 {
        for (_, _, prop, val) in &applicable {
            if prop.starts_with("--") == (pass == 0) {
                apply_declaration(&mut style, parent, prop, val);
            }
        }
    }

    if let Some(inline) = doc.get_attribute(node, "style") {
        let decls = parse_declarations(inline);
        for pass in 0..2 {
            for (prop, val) in &decls {
                if prop.starts_with("--") == (pass == 0) {
                    apply_declaration(&mut style, parent, prop, val);
                }
            }
        }
    }
    // The `dir` attribute maps to `direction` (lower
    // priority than inline style/authors rules applied
    // after it would be ideal; applied last here).
    match doc.get_attribute(node, "dir") {
        Some("rtl") => style.direction_rtl = true,
        Some("ltr") => style.direction_rtl = false,
        _ => {}
    }
    style
}

fn selector_pseudo_element(selector: &Selector) -> Option<PseudoElt> {
    selector.parts.last().and_then(|c| c.pseudo_elt)
}

/// Computed style of an element's ::before/::after box: the
/// element's own style with matching pseudo-element rules
/// applied in cascade order. The inline style attribute does
/// not apply to pseudo-elements.
pub(crate) fn pseudo_style(
    doc: &Document,
    node: NodeId,
    element_style: &ComputedStyle,
    rules: &[Rule],
    elt: PseudoElt,
    fragment: Option<&str>,
) -> ComputedStyle {
    let mut style = element_style.clone();
    let mut applicable: Vec<((u32, u32, u32), usize, &str, &str)> = Vec::new();
    for (rule_idx, rule) in rules.iter().enumerate() {
        let mut best: Option<(u32, u32, u32)> = None;
        for selector in &rule.selectors {
            if selector_pseudo_element(selector) == Some(elt)
                && selector_matches(doc, node, selector, fragment)
            {
                best = Some(match best {
                    Some(current) if current >= selector.specificity => current,
                    _ => selector.specificity,
                });
            }
        }
        if let Some(spec) = best {
            for (prop, val) in &rule.declarations {
                applicable.push((spec, rule_idx, prop, val));
            }
        }
    }
    applicable.sort_by_key(|(spec, order, _, _)| (*spec, *order));
    for pass in 0..2 {
        for (_, _, prop, val) in &applicable {
            if prop.starts_with("--") == (pass == 0) {
                apply_declaration(&mut style, element_style, prop, val);
            }
        }
    }
    style
}
