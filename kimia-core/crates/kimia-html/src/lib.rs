//! KIMIA HTML tokenizer.
//!
//! A from-scratch implementation of the WHATWG HTML tokenizer (subset).
//! Implemented states: data, tag open/end-tag open, tag name, the
//! attribute states, self-closing start tag, markup declaration
//! (comments and doctype), bogus comments, and character reference
//! consumption (named subset + numeric decimal/hex with the WHATWG
//! Windows-1252 mapping for 0x80..0x9F).
//!
//! Byte-level input should go through the `encoding` module
//! (`decode_document`) first; it sniffs the encoding like the spec
//! (BOM, then the meta prescan) and decodes to text for tokenizing.
//!
//! Deliberate gap (see kimia-core/README.md): CDATA sections in
//! foreign content (treated as bogus comments, which is correct for
//! HTML content). Script-data escaped states are implemented.
//! Tree construction lives in `kimia-dom`.

pub mod encoding;

mod entities;

/// Tokens produced by the tokenizer.
#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Doctype {
        name: Option<String>,
    },
    StartTag {
        name: String,
        attributes: Vec<(String, String)>,
        self_closing: bool,
    },
    EndTag {
        name: String,
    },
    Comment(String),
    /// A run of character data (coalesced; never empty).
    Character(String),
    Eof,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Data,
    TagOpen,
    EndTagOpen,
    TagName,
    BeforeAttrName,
    AttrName,
    AfterAttrName,
    BeforeAttrValue,
    AttrDouble,
    AttrSingle,
    AttrUnquoted,
    AfterAttrQuoted,
    SelfClosing,
    MarkupDecl,
    CommentStart,
    Comment,
    CommentEndDash,
    CommentEnd,
    CommentEndBang,
    DoctypeBeforeName,
    DoctypeName,
    DoctypeAfterName,
    BogusComment,
    Rawtext,
    Rcdata,
    Plaintext,
}

/// WHATWG HTML tokenizer (subset). Feed it a whole document string.
pub struct Tokenizer {
    input: Vec<char>,
    pos: usize,
    tokens: Vec<Token>,
    text: String,
    // Current tag being built.
    tag_is_end: bool,
    tag_name: String,
    attrs: Vec<(String, String)>,
    attr_name: String,
    attr_value: String,
    have_attr: bool,
    self_closing: bool,
    comment: String,
    doctype_name: String,
    // Pending RAWTEXT/RCDATA switch after a start tag is emitted:
    // (tag name, is_rcdata). Consumed at the top of the run loop.
    pending_raw: Option<(String, bool)>,
    raw_tag: String,
    /// Script-data escape level: 0 = plain script data, 1 = escaped
    /// (after `<!--`), 2 = double-escaped (after a nested `<script`).
    script_escape: u8,
}

impl Tokenizer {
    pub fn new(input: &str) -> Self {
        Tokenizer {
            input: input.chars().collect(),
            pos: 0,
            tokens: Vec::new(),
            text: String::new(),
            tag_is_end: false,
            tag_name: String::new(),
            attrs: Vec::new(),
            attr_name: String::new(),
            attr_value: String::new(),
            have_attr: false,
            self_closing: false,
            comment: String::new(),
            doctype_name: String::new(),
            pending_raw: None,
            raw_tag: String::new(),
            script_escape: 0,
        }
    }

    /// Convenience: tokenize a complete document in one call.
    pub fn tokenize(input: &str) -> Vec<Token> {
        let mut t = Tokenizer::new(input);
        t.run();
        t.tokens
    }

    fn peek(&self) -> Option<char> {
        self.input.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.input.get(self.pos + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek();
        if c.is_some() {
            self.pos += 1;
        }
        c
    }

    fn flush_text(&mut self) {
        if !self.text.is_empty() {
            let s = std::mem::take(&mut self.text);
            self.tokens.push(Token::Character(s));
        }
    }

    fn begin_tag(&mut self, is_end: bool) {
        self.tag_is_end = is_end;
        self.tag_name = String::new();
        self.attrs.clear();
        self.attr_name.clear();
        self.attr_value.clear();
        self.have_attr = false;
        self.self_closing = false;
    }

    fn start_new_attr(&mut self) {
        self.finalize_attr();
        self.attr_name = String::new();
        self.attr_value = String::new();
        self.have_attr = true;
    }

    fn finalize_attr(&mut self) {
        if self.have_attr {
            let name = std::mem::take(&mut self.attr_name);
            let value = std::mem::take(&mut self.attr_value);
            // WHATWG: later duplicates of an attribute name are dropped.
            if !self.attrs.iter().any(|(n, _)| *n == name) {
                self.attrs.push((name, value));
            }
            self.have_attr = false;
        }
    }

    fn emit_tag(&mut self) {
        self.finalize_attr();
        self.flush_text();
        if self.tag_is_end {
            self.tokens.push(Token::EndTag {
                name: std::mem::take(&mut self.tag_name),
            });
        } else {
            let name = std::mem::take(&mut self.tag_name);
            // Switch to the appropriate raw-text state for these
            // elements: script/style/xmp/iframe/noembed/noframes are
            // RAWTEXT, title/textarea are RCDATA, and plaintext consumes
            // the rest of the input. The self-closing flag is ignored
            // for HTML elements here, per spec.
            let rcdata = matches!(name.as_str(), "title" | "textarea");
            if rcdata
                || matches!(
                    name.as_str(),
                    "script" | "style" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext"
                )
            {
                self.pending_raw = Some((name.clone(), rcdata));
            }
            self.tokens.push(Token::StartTag {
                name,
                attributes: std::mem::take(&mut self.attrs),
                self_closing: self.self_closing,
            });
        }
        self.self_closing = false;
        self.tag_is_end = false;
    }

    fn emit_comment(&mut self) {
        self.flush_text();
        let data = std::mem::take(&mut self.comment);
        self.tokens.push(Token::Comment(data));
    }

    fn handle_eof(&mut self, state: State) {
        match state {
            State::TagOpen => self.text.push('<'),
            State::EndTagOpen => self.text.push_str("</"),
            State::Comment
            | State::CommentStart
            | State::CommentEndDash
            | State::CommentEnd
            | State::CommentEndBang
            | State::BogusComment => {
                let data = std::mem::take(&mut self.comment);
                self.flush_text();
                self.tokens.push(Token::Comment(data));
                self.tokens.push(Token::Eof);
                return;
            }
            State::DoctypeBeforeName | State::DoctypeName | State::DoctypeAfterName => {
                let name = if self.doctype_name.is_empty() {
                    None
                } else {
                    Some(std::mem::take(&mut self.doctype_name))
                };
                self.flush_text();
                self.tokens.push(Token::Doctype { name });
                self.tokens.push(Token::Eof);
                return;
            }
            _ => {}
        }
        self.flush_text();
        self.tokens.push(Token::Eof);
    }

    /// Consumes a character reference after a consumed `&`.
    fn consume_char_ref(&mut self, in_attr: bool) -> String {
        if self.peek() == Some('#') {
            self.bump();
            let hex = matches!(self.peek(), Some('x') | Some('X'));
            if hex {
                self.bump();
            }
            let start = self.pos;
            while let Some(c) = self.peek() {
                let ok = if hex {
                    c.is_ascii_hexdigit()
                } else {
                    c.is_ascii_digit()
                };
                if !ok {
                    break;
                }
                self.bump();
            }
            if start == self.pos {
                return if hex {
                    "&#x".to_string()
                } else {
                    "&#".to_string()
                };
            }
            let digits: String = self.input[start..self.pos].iter().collect();
            if self.peek() == Some(';') {
                self.bump();
            }
            let value = u64::from_str_radix(&digits, if hex { 16 } else { 10 })
                .unwrap_or(u64::MAX);
            if value == 0 || value > 0x10FFFF || (0xD800..=0xDFFF).contains(&value) {
                return "\u{FFFD}".to_string();
            }
            if (0x80..=0x9F).contains(&value) {
                if let Some(mapped) = windows_1252(value as u32) {
                    return mapped.to_string();
                }
            }
            return char::from_u32(value as u32)
                .map(|c| c.to_string())
                .unwrap_or_else(|| "\u{FFFD}".to_string());
        }

        // Named reference: consume the longest prefix of the remaining
        // input that is a known entity name (WHATWG named character
        // reference matching). Table keys include the trailing ';' for
        // most references and omit it for the legacy set. A
        // semicolon-terminated match can only occur at the end of the
        // alphanumeric run (a ';' inside the run would end the run),
        // and it always beats a shorter semicolon-less match.
        let start = self.pos;
        let mut end = start;
        while end < self.input.len() && self.input[end].is_ascii_alphanumeric() {
            end += 1;
        }
        if end == start {
            return "&".to_string();
        }
        let run: String = self.input[start..end].iter().collect();
        let mut best: Option<(usize, &'static str, bool)> = None;
        if end < self.input.len() && self.input[end] == ';' {
            if let Some(value) = lookup_named(&format!("{};", run)) {
                best = Some((run.len() + 1, value, true));
            }
        }
        if best.is_none() {
            for len in (1..=run.len()).rev() {
                if let Some(value) = lookup_named(&run[..len]) {
                    best = Some((len, value, false));
                    break;
                }
            }
        }
        match best {
            Some((consumed, value, had_semi)) => {
                if !had_semi && in_attr {
                    // In attributes, a semicolon-less match followed by
                    // '=' or an alphanumeric is literal text (WHATWG).
                    if let Some(&nc) = self.input.get(start + consumed) {
                        if nc == '=' || nc.is_ascii_alphanumeric() {
                            return "&".to_string();
                        }
                    }
                }
                self.pos = start + consumed;
                value.to_string()
            }
            None => {
                self.pos = end;
                format!("&{}", run)
            }
        }
    }

    pub fn run(&mut self) {
        let mut state = State::Data;
        loop {
            if let Some((raw_name, rcdata)) = self.pending_raw.take() {
                self.raw_tag = raw_name;
                state = if self.raw_tag == "plaintext" {
                    State::Plaintext
                } else if rcdata {
                    State::Rcdata
                } else {
                    State::Rawtext
                };
            }
            let c = self.peek();
            if c.is_none() {
                self.handle_eof(state);
                break;
            }
            let c = c.unwrap();
            match state {
                State::Data => match c {
                    '&' => {
                        self.bump();
                        let s = self.consume_char_ref(false);
                        self.text.push_str(&s);
                    }
                    '<' => {
                        self.bump();
                        state = State::TagOpen;
                    }
                    '\0' => {
                        self.bump();
                        self.text.push('\u{FFFD}');
                    }
                    _ => {
                        self.bump();
                        self.text.push(c);
                    }
                },
                State::TagOpen => match c {
                    _ if c.is_ascii_alphabetic() => {
                        self.begin_tag(false);
                        state = State::TagName; // reconsume
                    }
                    '/' => {
                        self.bump();
                        state = State::EndTagOpen;
                    }
                    '!' => {
                        self.bump();
                        state = State::MarkupDecl;
                    }
                    '?' => {
                        self.comment = String::new();
                        state = State::BogusComment; // reconsume
                    }
                    _ => {
                        self.text.push('<');
                        state = State::Data; // reconsume
                    }
                },
                State::EndTagOpen => match c {
                    _ if c.is_ascii_alphabetic() => {
                        self.begin_tag(true);
                        state = State::TagName;
                    }
                    '>' => {
                        // "</>" is dropped entirely.
                        self.bump();
                        state = State::Data;
                    }
                    _ => {
                        self.comment = String::new();
                        state = State::BogusComment;
                    }
                },
                State::TagName => match c {
                    '\t' | '\n' | '\x0C' | ' ' => {
                        self.bump();
                        state = State::BeforeAttrName;
                    }
                    '/' => {
                        self.bump();
                        state = State::SelfClosing;
                    }
                    '>' => {
                        self.bump();
                        self.emit_tag();
                        state = State::Data;
                    }
                    _ => {
                        self.bump();
                        self.tag_name.push(c.to_ascii_lowercase());
                    }
                },
                State::BeforeAttrName => match c {
                    '\t' | '\n' | '\x0C' | ' ' => {
                        self.bump();
                    }
                    '/' => {
                        self.bump();
                        state = State::SelfClosing;
                    }
                    '>' => {
                        self.bump();
                        self.emit_tag();
                        state = State::Data;
                    }
                    '=' => {
                        self.start_new_attr();
                        self.attr_name.push('=');
                        self.bump();
                        state = State::AttrName;
                    }
                    _ => {
                        self.start_new_attr();
                        state = State::AttrName; // reconsume
                    }
                },
                State::AttrName => match c {
                    '\t' | '\n' | '\x0C' | ' ' | '/' | '>' => {
                        state = State::AfterAttrName; // reconsume
                    }
                    '=' => {
                        self.bump();
                        state = State::BeforeAttrValue;
                    }
                    _ => {
                        self.bump();
                        self.attr_name.push(c.to_ascii_lowercase());
                    }
                },
                State::AfterAttrName => match c {
                    '\t' | '\n' | '\x0C' | ' ' => {
                        self.bump();
                    }
                    '/' => {
                        self.bump();
                        state = State::SelfClosing;
                    }
                    '=' => {
                        self.bump();
                        state = State::BeforeAttrValue;
                    }
                    '>' => {
                        self.bump();
                        self.emit_tag();
                        state = State::Data;
                    }
                    _ => {
                        self.start_new_attr();
                        state = State::AttrName; // reconsume
                    }
                },
                State::BeforeAttrValue => match c {
                    '\t' | '\n' | '\x0C' | ' ' => {
                        self.bump();
                    }
                    '"' => {
                        self.bump();
                        state = State::AttrDouble;
                    }
                    '\'' => {
                        self.bump();
                        state = State::AttrSingle;
                    }
                    '>' => {
                        self.bump();
                        self.emit_tag();
                        state = State::Data;
                    }
                    _ => {
                        state = State::AttrUnquoted; // reconsume
                    }
                },
                State::AttrDouble => match c {
                    '"' => {
                        self.bump();
                        state = State::AfterAttrQuoted;
                    }
                    '&' => {
                        self.bump();
                        let s = self.consume_char_ref(true);
                        self.attr_value.push_str(&s);
                    }
                    '\0' => {
                        self.bump();
                        self.attr_value.push('\u{FFFD}');
                    }
                    _ => {
                        self.bump();
                        self.attr_value.push(c);
                    }
                },
                State::AttrSingle => match c {
                    '\'' => {
                        self.bump();
                        state = State::AfterAttrQuoted;
                    }
                    '&' => {
                        self.bump();
                        let s = self.consume_char_ref(true);
                        self.attr_value.push_str(&s);
                    }
                    '\0' => {
                        self.bump();
                        self.attr_value.push('\u{FFFD}');
                    }
                    _ => {
                        self.bump();
                        self.attr_value.push(c);
                    }
                },
                State::AttrUnquoted => match c {
                    '\t' | '\n' | '\x0C' | ' ' => {
                        self.bump();
                        state = State::BeforeAttrName;
                    }
                    '&' => {
                        self.bump();
                        let s = self.consume_char_ref(true);
                        self.attr_value.push_str(&s);
                    }
                    '>' => {
                        self.bump();
                        self.emit_tag();
                        state = State::Data;
                    }
                    '\0' => {
                        self.bump();
                        self.attr_value.push('\u{FFFD}');
                    }
                    _ => {
                        self.bump();
                        self.attr_value.push(c);
                    }
                },
                State::AfterAttrQuoted => match c {
                    '\t' | '\n' | '\x0C' | ' ' => {
                        self.bump();
                        state = State::BeforeAttrName;
                    }
                    '/' => {
                        self.bump();
                        state = State::SelfClosing;
                    }
                    '>' => {
                        self.bump();
                        self.emit_tag();
                        state = State::Data;
                    }
                    _ => {
                        state = State::BeforeAttrName; // reconsume
                    }
                },
                State::SelfClosing => match c {
                    '>' => {
                        self.bump();
                        self.self_closing = true;
                        self.emit_tag();
                        state = State::Data;
                    }
                    _ => {
                        state = State::BeforeAttrName; // reconsume
                    }
                },
                State::MarkupDecl => {
                    if c == '-' && self.peek_at(1) == Some('-') {
                        self.bump();
                        self.bump();
                        self.comment = String::new();
                        state = State::CommentStart;
                    } else if self.matches_doctype_keyword() {
                        for _ in 0..7 {
                            self.bump();
                        }
                        self.doctype_name = String::new();
                        state = State::DoctypeBeforeName;
                    } else {
                        self.comment = String::new();
                        state = State::BogusComment; // reconsume
                    }
                }
                State::CommentStart => match c {
                    '-' => {
                        self.bump();
                        state = State::CommentEndDash;
                    }
                    '>' => {
                        self.bump();
                        self.emit_comment();
                        state = State::Data;
                    }
                    _ => {
                        state = State::Comment; // reconsume
                    }
                },
                State::Comment => match c {
                    '-' => {
                        self.bump();
                        state = State::CommentEndDash;
                    }
                    '\0' => {
                        self.bump();
                        self.comment.push('\u{FFFD}');
                    }
                    _ => {
                        self.bump();
                        self.comment.push(c);
                    }
                },
                State::CommentEndDash => match c {
                    '-' => {
                        self.bump();
                        state = State::CommentEnd;
                    }
                    _ => {
                        self.comment.push('-');
                        state = State::Comment; // reconsume
                    }
                },
                State::CommentEnd => match c {
                    '>' => {
                        self.bump();
                        self.emit_comment();
                        state = State::Data;
                    }
                    '-' => {
                        self.bump();
                        self.comment.push('-');
                    }
                    '!' => {
                        self.bump();
                        state = State::CommentEndBang;
                    }
                    _ => {
                        self.comment.push_str("--");
                        state = State::Comment; // reconsume
                    }
                },
                State::CommentEndBang => match c {
                    '-' => {
                        self.bump();
                        self.comment.push_str("--!");
                        state = State::CommentEndDash;
                    }
                    '>' => {
                        self.bump();
                        self.emit_comment();
                        state = State::Data;
                    }
                    _ => {
                        self.comment.push_str("--!");
                        state = State::Comment; // reconsume
                    }
                },
                State::DoctypeBeforeName => match c {
                    '\t' | '\n' | '\x0C' | ' ' => {
                        self.bump();
                    }
                    '>' => {
                        self.bump();
                        self.flush_text();
                        self.tokens.push(Token::Doctype { name: None });
                        state = State::Data;
                    }
                    _ => {
                        state = State::DoctypeName; // reconsume
                    }
                },
                State::DoctypeName => match c {
                    '\t' | '\n' | '\x0C' | ' ' => {
                        self.bump();
                        state = State::DoctypeAfterName;
                    }
                    '>' => {
                        self.bump();
                        let name = std::mem::take(&mut self.doctype_name);
                        self.flush_text();
                        self.tokens.push(Token::Doctype {
                            name: Some(name),
                        });
                        state = State::Data;
                    }
                    _ => {
                        self.bump();
                        self.doctype_name.push(c.to_ascii_lowercase());
                    }
                },
                State::DoctypeAfterName => match c {
                    '>' => {
                        self.bump();
                        let name = std::mem::take(&mut self.doctype_name);
                        self.flush_text();
                        self.tokens.push(Token::Doctype {
                            name: Some(name),
                        });
                        state = State::Data;
                    }
                    _ => {
                        self.bump(); // skip the rest (public/system ids)
                    }
                },
                State::Rawtext | State::Rcdata => {
                    // Script-data escaped states: `<!--` escapes, a
                    // nested `<script` double-escapes, and `</script>`
                    // in the double-escaped state only drops back to
                    // escaped instead of closing the element.
                    if state == State::Rawtext && self.raw_tag == "script" {
                        match self.script_escape {
                            0 if self.at_script_comment_start() => self.script_escape = 1,
                            1 if self.at_script_start_keyword() => self.script_escape = 2,
                            2 if self.at_raw_end_tag() => self.script_escape = 1,
                            _ => {}
                        }
                    }
                    if self.at_raw_end_tag() && self.script_escape != 2 {
                        self.flush_text();
                        self.bump(); // '<'
                        self.bump(); // '/'
                        self.begin_tag(true);
                        self.tag_name = self.raw_tag.clone();
                        for _ in 0..self.raw_tag.len() {
                            self.bump();
                        }
                        // Consume the rest of the end tag up to '>'
                        // (attributes on end tags are dropped, per spec).
                        let mut quote: Option<char> = None;
                        let mut closed = false;
                        while let Some(ch) = self.bump() {
                            match quote {
                                Some(q) => {
                                    if ch == q {
                                        quote = None;
                                    }
                                }
                                None => {
                                    if ch == '"' || ch == '\'' {
                                        quote = Some(ch);
                                    } else if ch == '>' {
                                        closed = true;
                                        break;
                                    }
                                }
                            }
                        }
                        if closed {
                            self.emit_tag();
                        }
                        self.script_escape = 0;
                        state = State::Data;
                    } else if state == State::Rcdata && c == '&' {
                        self.bump();
                        let s = self.consume_char_ref(false);
                        self.text.push_str(&s);
                    } else {
                        self.bump();
                        self.text.push(if c == '\0' { '\u{FFFD}' } else { c });
                    }
                }
                State::Plaintext => {
                    self.bump();
                    self.text.push(if c == '\0' { '\u{FFFD}' } else { c });
                }
                State::BogusComment => match c {
                    '>' => {
                        self.bump();
                        self.emit_comment();
                        state = State::Data;
                    }
                    '\0' => {
                        self.bump();
                        self.comment.push('\u{FFFD}');
                    }
                    _ => {
                        self.bump();
                        self.comment.push(c);
                    }
                },
            }
        }
    }

    /// True when the input at the cursor is the matching raw-text end
    /// tag: `</` + tag name (ASCII case-insensitive) followed by tab,
    /// LF, FF, space, `/`, `>` or EOF (WHATWG "appropriate end tag").
    fn at_raw_end_tag(&self) -> bool {
        if self.peek() != Some('<') || self.peek_at(1) != Some('/') {
            return false;
        }
        let name_len = self.raw_tag.len();
        for i in 0..name_len {
            let expected = self.raw_tag.chars().nth(i).unwrap_or('\0');
            match self.peek_at(2 + i) {
                Some(c) if c.to_ascii_lowercase() == expected.to_ascii_lowercase() => {}
                _ => return false,
            }
        }
        match self.peek_at(2 + name_len) {
            None => true,
            Some(c) => matches!(c, '\t' | '\n' | '\x0C' | ' ' | '/' | '>'),
        }
    }

    /// True when the input at the cursor starts with `<!--`.
    fn at_script_comment_start(&self) -> bool {
        self.peek() == Some('<')
            && self.peek_at(1) == Some('!')
            && self.peek_at(2) == Some('-')
            && self.peek_at(3) == Some('-')
    }

    /// True when the input at the cursor is a `<script` start-tag
    /// opener: `<' + "script"` (case-insensitive) followed by tab,
    /// LF, FF, space, `/`, `>` or EOF.
    fn at_script_start_keyword(&self) -> bool {
        if self.peek() != Some('<') {
            return false;
        }
        for (i, k) in b"script".iter().enumerate() {
            match self.peek_at(1 + i) {
                Some(c) if c.to_ascii_lowercase() == (*k as char) => {}
                _ => return false,
            }
        }
        match self.peek_at(1 + "script".len()) {
            None => true,
            Some(c) => matches!(c, '\t' | '\n' | '\x0C' | ' ' | '/' | '>'),
        }
    }

    fn matches_doctype_keyword(&self) -> bool {
        let kw = ['d', 'o', 'c', 't', 'y', 'p', 'e'];
        for (i, k) in kw.iter().enumerate() {
            match self.peek_at(i) {
                Some(c) if c.to_ascii_lowercase() == *k => {}
                _ => return false,
            }
        }
        true
    }
}

/// Looks up a full entity name (including any trailing ';') in the
/// WHATWG named character references table.
fn lookup_named(name: &str) -> Option<&'static str> {
    entities::NAMED_ENTITIES
        .binary_search_by(|(key, _)| (*key).cmp(name))
        .ok()
        .map(|idx| entities::NAMED_ENTITIES[idx].1)
}

/// WHATWG numeric-reference mapping for 0x80..=0x9F (Windows-1252).
/// Unmapped values pass through as the original code point.
fn windows_1252(value: u32) -> Option<char> {
    Some(match value {
        0x80 => '\u{20AC}',
        0x82 => '\u{201A}',
        0x83 => '\u{0192}',
        0x84 => '\u{201E}',
        0x85 => '\u{2026}',
        0x86 => '\u{2020}',
        0x87 => '\u{2021}',
        0x88 => '\u{02C6}',
        0x89 => '\u{2030}',
        0x8A => '\u{0160}',
        0x8B => '\u{2039}',
        0x8C => '\u{0152}',
        0x8E => '\u{017D}',
        0x91 => '\u{2018}',
        0x92 => '\u{2019}',
        0x93 => '\u{201C}',
        0x94 => '\u{201D}',
        0x95 => '\u{2022}',
        0x96 => '\u{2013}',
        0x97 => '\u{2014}',
        0x98 => '\u{02DC}',
        0x99 => '\u{2122}',
        0x9A => '\u{0161}',
        0x9B => '\u{203A}',
        0x9C => '\u{0153}',
        0x9E => '\u{017E}',
        0x9F => '\u{0178}',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text() {
        assert_eq!(
            Tokenizer::tokenize("hello"),
            vec![Token::Character("hello".to_string()), Token::Eof]
        );
    }

    #[test]
    fn simple_element() {
        assert_eq!(
            Tokenizer::tokenize("<p>Hi</p>"),
            vec![
                Token::StartTag {
                    name: "p".to_string(),
                    attributes: vec![],
                    self_closing: false
                },
                Token::Character("Hi".to_string()),
                Token::EndTag {
                    name: "p".to_string()
                },
                Token::Eof,
            ]
        );
    }

    #[test]
    fn case_folding_and_unquoted_attr() {
        assert_eq!(
            Tokenizer::tokenize("<DIV CLASS=Box>x</DIV>"),
            vec![
                Token::StartTag {
                    name: "div".to_string(),
                    attributes: vec![("class".to_string(), "Box".to_string())],
                    self_closing: false
                },
                Token::Character("x".to_string()),
                Token::EndTag {
                    name: "div".to_string()
                },
                Token::Eof,
            ]
        );
    }

    #[test]
    fn quoted_and_valueless_attrs() {
        assert_eq!(
            Tokenizer::tokenize("<a href='x.html' title=\"Hi there\" disabled>go</a>"),
            vec![
                Token::StartTag {
                    name: "a".to_string(),
                    attributes: vec![
                        ("href".to_string(), "x.html".to_string()),
                        ("title".to_string(), "Hi there".to_string()),
                        ("disabled".to_string(), String::new()),
                    ],
                    self_closing: false
                },
                Token::Character("go".to_string()),
                Token::EndTag {
                    name: "a".to_string()
                },
                Token::Eof,
            ]
        );
    }

    #[test]
    fn character_references() {
        assert_eq!(
            Tokenizer::tokenize("a &amp; b &lt; &#65; &#x42; &copy; &unknown; &amp x"),
            vec![
                Token::Character("a & b < A B \u{A9} &unknown; & x".to_string()),
                Token::Eof,
            ]
        );
        // Windows-1252 mapping for numeric refs in 0x80..0x9F.
        assert_eq!(
            Tokenizer::tokenize("&#128;"),
            vec![Token::Character("\u{20AC}".to_string()), Token::Eof]
        );
    }

    #[test]
    fn comment_and_self_closing() {
        assert_eq!(
            Tokenizer::tokenize("<!-- hi --><br/>"),
            vec![
                Token::Comment(" hi ".to_string()),
                Token::StartTag {
                    name: "br".to_string(),
                    attributes: vec![],
                    self_closing: true
                },
                Token::Eof,
            ]
        );
        // Abrupt comment close and empty end tag.
        assert_eq!(
            Tokenizer::tokenize("<!-->x</>y"),
            vec![
                Token::Comment(String::new()),
                Token::Character("xy".to_string()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn doctype() {
        assert_eq!(
            Tokenizer::tokenize("<!DOCTYPE html><html></html>"),
            vec![
                Token::Doctype {
                    name: Some("html".to_string())
                },
                Token::StartTag {
                    name: "html".to_string(),
                    attributes: vec![],
                    self_closing: false
                },
                Token::EndTag {
                    name: "html".to_string()
                },
                Token::Eof,
            ]
        );
    }

    #[test]
    fn duplicate_attributes_first_wins() {
        assert_eq!(
            Tokenizer::tokenize("<a x=1 x=2>"),
            vec![
                Token::StartTag {
                    name: "a".to_string(),
                    attributes: vec![("x".to_string(), "1".to_string())],
                    self_closing: false
                },
                Token::Eof,
            ]
        );
    }

    #[test]
    fn attr_character_reference() {
        assert_eq!(
            Tokenizer::tokenize("<a title=\"a &amp; b\">"),
            vec![
                Token::StartTag {
                    name: "a".to_string(),
                    attributes: vec![("title".to_string(), "a & b".to_string())],
                    self_closing: false
                },
                Token::Eof,
            ]
        );

    #[test]
    fn script_rawtext() {
        assert_eq!(
            Tokenizer::tokenize("<script>if (a<b) c(\"</div>\");</script>after"),
            vec![
                Token::StartTag {
                    name: "script".to_string(),
                    attributes: vec![],
                    self_closing: false
                },
                Token::Character("if (a<b) c(\"</div>\");".to_string()),
                Token::EndTag {
                    name: "script".to_string()
                },
                Token::Character("after".to_string()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn style_rawtext_and_case_insensitive_end() {
        assert_eq!(
            Tokenizer::tokenize("<STYLE>a > b { x: 1 }</STYLE>ok"),
            vec![
                Token::StartTag {
                    name: "style".to_string(),
                    attributes: vec![],
                    self_closing: false
                },
                Token::Character("a > b { x: 1 }".to_string()),
                Token::EndTag {
                    name: "style".to_string()
                },
                Token::Character("ok".to_string()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn rawtext_end_tag_with_attributes() {
        assert_eq!(
            Tokenizer::tokenize("<script>1</script type=\"x\">2"),
            vec![
                Token::StartTag {
                    name: "script".to_string(),
                    attributes: vec![],
                    self_closing: false
                },
                Token::Character("1".to_string()),
                Token::EndTag {
                    name: "script".to_string()
                },
                Token::Character("2".to_string()),
                Token::Eof,
            ]
        );
    }

    #[test]
    fn title_and_textarea_rcdata() {
        assert_eq!(
            Tokenizer::tokenize("<title>a &amp; <b> c</title>"),
            vec![
                Token::StartTag {
                    name: "title".to_string(),
                    attributes: vec![],
                    self_closing: false
                },
                Token::Character("a & <b> c".to_string()),
                Token::EndTag {
                    name: "title".to_string()
                },
                Token::Eof,
            ]
        );
        assert_eq!(
            Tokenizer::tokenize("<textarea>x &lt; y</textarea>"),
            vec![
                Token::StartTag {
                    name: "textarea".to_string(),
                    attributes: vec![],
                    self_closing: false
                },
                Token::Character("x < y".to_string()),
                Token::EndTag {
                    name: "textarea".to_string()
                },
                Token::Eof,
            ]
        );
    }

    #[test]
    fn plaintext_and_unclosed_script() {
        assert_eq!(
            Tokenizer::tokenize("<plaintext>a<b>c"),
            vec![
                Token::StartTag {
                    name: "plaintext".to_string(),
                    attributes: vec![],
                    self_closing: false
                },
                Token::Character("a<b>c".to_string()),
                Token::Eof,
            ]
        );
        assert_eq!(
            Tokenizer::tokenize("<script>abc"),
            vec![
                Token::StartTag {
                    name: "script".to_string(),
                    attributes: vec![],
                    self_closing: false
                },
                Token::Character("abc".to_string()),
                Token::Eof,
            ]
        );
    }


    #[test]
    fn named_reference_longest_match() {
        // Full-table match with semicolon wins over the legacy prefix.
        assert_eq!(
            Tokenizer::tokenize("&notin;"),
            vec![Token::Character("\u{2209}".to_string()), Token::Eof]
        );
        // No full match: the legacy "not" prefix matches, rest is text.
        assert_eq!(
            Tokenizer::tokenize("&notit;"),
            vec![Token::Character("\u{AC}it;".to_string()), Token::Eof]
        );
        assert_eq!(
            Tokenizer::tokenize("&frac12; &CounterClockwiseContourIntegral;"),
            vec![
                Token::Character("\u{BD} \u{2233}".to_string()),
                Token::Eof,
            ]
        );
        // Multi-codepoint replacement and multi-character ligature.
        assert_eq!(
            Tokenizer::tokenize("&NotEqualTilde;"),
            vec![
                Token::Character("\u{2242}\u{338}".to_string()),
                Token::Eof,
            ]
        );
        assert_eq!(
            Tokenizer::tokenize("&fjlig;"),
            vec![Token::Character("fj".to_string()), Token::Eof]
        );
    }

    #[test]
    fn named_reference_in_attribute_rule() {
        // Semicolon-less match followed by an alphanumeric stays literal
        // inside attribute values (WHATWG attribute rule).
        assert_eq!(
            Tokenizer::tokenize("<a title=\"&notit;\">"),
            vec![
                Token::StartTag {
                    name: "a".to_string(),
                    attributes: vec![("title".to_string(), "&notit;".to_string())],
                    self_closing: false
                },
                Token::Eof,
            ]
        );
        // The semicolon form still applies in attributes.
        assert_eq!(
            Tokenizer::tokenize("<a title=\"&not;\">"),
            vec![
                Token::StartTag {
                    name: "a".to_string(),
                    attributes: vec![("title".to_string(), "\u{AC}".to_string())],
                    self_closing: false
                },
                Token::Eof,
            ]
        );
    }


    #[test]
    fn script_data_double_escaped() {
        // Inside a double-escaped script, the inner </script> is text.
        assert_eq!(
            Tokenizer::tokenize("<script><!--<script></script>--></script>after"),
            vec![
                Token::StartTag {
                    name: "script".to_string(),
                    attributes: vec![],
                    self_closing: false
                },
                Token::Character("<!--<script></script>-->".to_string()),
                Token::EndTag {
                    name: "script".to_string()
                },
                Token::Character("after".to_string()),
                Token::Eof,
            ]
        );
        // In the merely escaped state, </script> still closes.
        assert_eq!(
            Tokenizer::tokenize("<script><!--</script>"),
            vec![
                Token::StartTag {
                    name: "script".to_string(),
                    attributes: vec![],
                    self_closing: false
                },
                Token::Character("<!--".to_string()),
                Token::EndTag {
                    name: "script".to_string()
                },
                Token::Eof,
            ]
        );
        // And a plain script is unaffected by the escape machinery.
        assert_eq!(
            Tokenizer::tokenize("<script>1 < 2</script>"),
            vec![
                Token::StartTag {
                    name: "script".to_string(),
                    attributes: vec![],
                    self_closing: false
                },
                Token::Character("1 < 2".to_string()),
                Token::EndTag {
                    name: "script".to_string()
                },
                Token::Eof,
            ]
        );
    }

    }
}
