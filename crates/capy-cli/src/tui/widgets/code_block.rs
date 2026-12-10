//! Fenced Markdown code-block splitter, pure-Rust syntax tokenizer, and bordered code card renderer.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::tui::theme::Theme;

/// One contiguous segment extracted from a Markdown message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownBlock {
    Prose(String),
    CodeFence {
        lang: String,
        code: String,
        closed: bool,
    },
}

/// Supported syntax highlighting languages (zero external dependencies).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Rust,
    TypeScript,
    Python,
    Go,
    Lua,
    Shell,
    Json,
    Toml,
    Yaml,
    Sql,
    Plain,
}

impl Language {
    /// Resolves a Markdown fence info string (e.g. `rs`, `tsx`, `bash`) into a language.
    pub fn from_info(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rs" | "rust" => Self::Rust,
            "ts" | "tsx" | "js" | "jsx" | "typescript" | "javascript" | "mjs" | "cjs" => {
                Self::TypeScript
            }
            "py" | "python" | "py3" => Self::Python,
            "go" | "golang" => Self::Go,
            "lua" => Self::Lua,
            "sh" | "bash" | "zsh" | "shell" | "fish" => Self::Shell,
            "json" | "jsonc" => Self::Json,
            "toml" => Self::Toml,
            "yaml" | "yml" => Self::Yaml,
            "sql" => Self::Sql,
            _ => Self::Plain,
        }
    }

    const fn uses_c_comments(self) -> bool {
        matches!(self, Self::Rust | Self::TypeScript | Self::Go | Self::Json)
    }

    const fn uses_hash_comments(self) -> bool {
        matches!(self, Self::Python | Self::Shell | Self::Toml | Self::Yaml)
    }

    const fn uses_dash_comments(self) -> bool {
        matches!(self, Self::Lua | Self::Sql)
    }
}

/// Semantic syntax token kind emitted by [`tokenize_line`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Keyword,
    Type,
    String,
    Comment,
    Number,
    Macro,
    Plain,
}

/// Splits Markdown into alternating prose segments and fenced code blocks.
///
/// Unclosed fences (e.g. during live streaming) are emitted with `closed: false`
/// so the code card renders and syntax-highlights incrementally without flicker.
pub fn parse_markdown_blocks(input: &str) -> Vec<MarkdownBlock> {
    let mut blocks = Vec::new();
    let mut prose = String::new();
    let mut in_fence: Option<(char, usize, String, String)> = None;

    for raw_line in input.split('\n') {
        if let Some((fence_ch, fence_len, ref lang, ref mut code)) = in_fence {
            if is_closing_fence(raw_line, fence_ch, fence_len) {
                let finished_lang = lang.clone();
                let finished_code = std::mem::take(code);
                in_fence = None;
                blocks.push(MarkdownBlock::CodeFence {
                    lang: finished_lang,
                    code: finished_code,
                    closed: true,
                });
            } else {
                if !code.is_empty() {
                    code.push('\n');
                }
                code.push_str(raw_line);
            }
        } else if let Some((fence_ch, fence_len, lang)) = parse_opening_fence(raw_line) {
            if !prose.is_empty() {
                blocks.push(MarkdownBlock::Prose(std::mem::take(&mut prose)));
            }
            in_fence = Some((fence_ch, fence_len, lang, String::new()));
        } else {
            if !prose.is_empty() {
                prose.push('\n');
            }
            prose.push_str(raw_line);
        }
    }

    if let Some((_, _, lang, code)) = in_fence {
        blocks.push(MarkdownBlock::CodeFence {
            lang,
            code,
            closed: false,
        });
    } else if !prose.is_empty() {
        blocks.push(MarkdownBlock::Prose(prose));
    }

    blocks
}

fn parse_opening_fence(line: &str) -> Option<(char, usize, String)> {
    let trimmed = trim_up_to_3_spaces(line);
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let fence_len = 1 + chars.take_while(|&c| c == first).count();
    if fence_len < 3 {
        return None;
    }
    let rest = &trimmed[fence_len..];
    // Backtick fences cannot contain backticks in the info string (CommonMark).
    if first == '`' && rest.contains('`') {
        return None;
    }
    let lang = rest
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '+')
        .to_owned();
    Some((first, fence_len, lang))
}

fn is_closing_fence(line: &str, fence_ch: char, min_len: usize) -> bool {
    let trimmed = trim_up_to_3_spaces(line);
    let count = trimmed.chars().take_while(|&c| c == fence_ch).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

fn trim_up_to_3_spaces(line: &str) -> &str {
    let spaces = line.bytes().take(3).take_while(|&b| b == b' ').count();
    &line[spaces..]
}

/// Renders a fenced code block as a bordered, tinted, syntax-highlighted card.
pub fn render_code_card(
    lang_raw: &str,
    code: &str,
    closed: bool,
    max_width: u16,
    theme: Theme,
) -> Vec<Line<'static>> {
    let card_width = usize::from(max_width.max(10));
    let inner_width = card_width.saturating_sub(4).max(4);
    let border_style = theme.code_card_border();
    let bg_fill = theme.syn_plain();
    let lang = Language::from_info(lang_raw);

    let mut out = Vec::new();

    // Header: ╭─ rust ──────────╮
    let label = if lang_raw.trim().is_empty() {
        "code".to_owned()
    } else {
        lang_raw.trim().to_owned()
    };
    let streaming_tag = if !closed && card_width >= label.chars().count() + 18 {
        " · streaming"
    } else {
        ""
    };
    let badge_text = format!(" {label}{streaming_tag} ");
    let badge_len = badge_text.chars().count();
    let dash_fill = card_width.saturating_sub(badge_len + 3);
    out.push(Line::from(vec![
        Span::styled("╭─", border_style),
        Span::styled(badge_text, theme.code_lang_badge()),
        Span::styled(format!("{}╮", "─".repeat(dash_fill)), border_style),
    ]));

    let mut in_block_comment = false;
    let code_lines: Vec<&str> = if code.is_empty() {
        vec![""]
    } else {
        code.split('\n').collect()
    };

    for raw_line in code_lines {
        let expanded = expand_tabs(raw_line);
        let tokens = tokenize_line(lang, &expanded, &mut in_block_comment);
        let styled_spans: Vec<Span<'static>> = tokens
            .into_iter()
            .map(|(text, kind)| Span::styled(text, token_style(lang, kind, theme)))
            .collect();

        let wrapped = wrap_code_spans(&styled_spans, inner_width);
        for row_spans in wrapped {
            let used: usize = row_spans.iter().map(|s| s.content.chars().count()).sum();
            let pad = inner_width.saturating_sub(used);

            let mut spans = Vec::with_capacity(row_spans.len() + 4);
            spans.push(Span::styled("│", border_style));
            spans.push(Span::styled(" ", bg_fill));
            spans.extend(row_spans);
            if pad > 0 {
                spans.push(Span::styled(" ".repeat(pad), bg_fill));
            }
            spans.push(Span::styled(" ", bg_fill));
            spans.push(Span::styled("│", border_style));
            out.push(Line::from(spans));
        }
    }

    // Footer: ╰─────────────────╯
    let bottom_fill = card_width.saturating_sub(2);
    out.push(Line::from(Span::styled(
        format!("╰{}╯", "─".repeat(bottom_fill)),
        border_style,
    )));

    out
}

/// Tokenizes one source line into `(text, TokenKind)` slices, tracking C-style block comments.
#[allow(clippy::too_many_lines)]
pub fn tokenize_line(
    lang: Language,
    line: &str,
    in_block_comment: &mut bool,
) -> Vec<(String, TokenKind)> {
    if line.is_empty() {
        return Vec::new();
    }
    if lang == Language::Plain {
        return vec![(line.to_owned(), TokenKind::Plain)];
    }

    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    let mut i = 0usize;
    let mut tokens: Vec<(String, TokenKind)> = Vec::new();

    // TOML section headers: [table] or [[array]]
    if lang == Language::Toml {
        let first_non_ws = chars.iter().position(|c| !c.is_whitespace());
        if let Some(pos) = first_non_ws
            && chars[pos] == '['
        {
            if pos > 0 {
                push_token(&mut tokens, chars[..pos].iter().collect(), TokenKind::Plain);
            }
            let comment_pos = chars[pos..].iter().position(|&c| c == '#').map(|p| pos + p);
            let end = comment_pos.unwrap_or(n);
            push_token(
                &mut tokens,
                chars[pos..end].iter().collect(),
                TokenKind::Macro,
            );
            if let Some(cpos) = comment_pos {
                push_token(
                    &mut tokens,
                    chars[cpos..].iter().collect(),
                    TokenKind::Comment,
                );
            }
            return tokens;
        }
    }

    while i < n {
        if *in_block_comment {
            let start = i;
            while i < n {
                if i + 1 < n && chars[i] == '*' && chars[i + 1] == '/' {
                    i += 2;
                    *in_block_comment = false;
                    break;
                }
                i += 1;
            }
            push_token(
                &mut tokens,
                chars[start..i].iter().collect(),
                TokenKind::Comment,
            );
            continue;
        }

        let ch = chars[i];

        // Line & block comments.
        if lang.uses_c_comments() && i + 1 < n && ch == '/' && chars[i + 1] == '/' {
            push_token(&mut tokens, chars[i..].iter().collect(), TokenKind::Comment);
            break;
        }
        if lang.uses_c_comments() && i + 1 < n && ch == '/' && chars[i + 1] == '*' {
            let start = i;
            i += 2;
            *in_block_comment = true;
            while i < n {
                if i + 1 < n && chars[i] == '*' && chars[i + 1] == '/' {
                    i += 2;
                    *in_block_comment = false;
                    break;
                }
                i += 1;
            }
            push_token(
                &mut tokens,
                chars[start..i].iter().collect(),
                TokenKind::Comment,
            );
            continue;
        }
        if lang.uses_hash_comments() && ch == '#' {
            push_token(&mut tokens, chars[i..].iter().collect(), TokenKind::Comment);
            break;
        }
        if lang.uses_dash_comments() && i + 1 < n && ch == '-' && chars[i + 1] == '-' {
            push_token(&mut tokens, chars[i..].iter().collect(), TokenKind::Comment);
            break;
        }

        // Rust attributes: #[...] / #![...]
        if lang == Language::Rust && ch == '#' && i + 1 < n && matches!(chars[i + 1], '[' | '!') {
            let start = i;
            let mut depth = 0usize;
            while i < n {
                if chars[i] == '[' {
                    depth += 1;
                } else if chars[i] == ']' {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                i += 1;
            }
            push_token(
                &mut tokens,
                chars[start..i].iter().collect(),
                TokenKind::Macro,
            );
            continue;
        }

        // Python / TypeScript decorators: @name
        if matches!(lang, Language::Python | Language::TypeScript)
            && ch == '@'
            && i + 1 < n
            && is_ident_start(chars[i + 1])
        {
            let start = i;
            i += 1;
            while i < n && (is_ident_cont(chars[i]) || chars[i] == '.') {
                i += 1;
            }
            push_token(
                &mut tokens,
                chars[start..i].iter().collect(),
                TokenKind::Macro,
            );
            continue;
        }

        // Shell variables ($VAR / ${VAR}) and CLI flags (--flag).
        if lang == Language::Shell && ch == '$' {
            let start = i;
            i += 1;
            if i < n && chars[i] == '{' {
                while i < n && chars[i] != '}' {
                    i += 1;
                }
                if i < n {
                    i += 1;
                }
            } else {
                while i < n && is_ident_cont(chars[i]) {
                    i += 1;
                }
            }
            push_token(
                &mut tokens,
                chars[start..i].iter().collect(),
                TokenKind::Macro,
            );
            continue;
        }
        if lang == Language::Shell
            && ch == '-'
            && (i == 0 || chars[i - 1].is_whitespace())
            && i + 1 < n
            && (chars[i + 1] == '-' || chars[i + 1].is_ascii_alphabetic())
        {
            let start = i;
            while i < n && !chars[i].is_whitespace() && chars[i] != '=' {
                i += 1;
            }
            push_token(
                &mut tokens,
                chars[start..i].iter().collect(),
                TokenKind::Macro,
            );
            continue;
        }

        // Quoted strings (double, single, backtick). Avoid Rust lifetimes like `'a`.
        if ch == '"'
            || (ch == '`' && matches!(lang, Language::TypeScript | Language::Go | Language::Shell))
            || (ch == '\'' && !is_rust_lifetime(lang, &chars, i))
        {
            let quote = ch;
            let start = i;
            i += 1;
            while i < n {
                if chars[i] == '\\' && i + 1 < n && quote != '`' {
                    i += 2;
                    continue;
                }
                if chars[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            // In JSON, object keys ("key":) highlight distinctly as Macro/Key.
            let kind = if lang == Language::Json && next_non_ws_is(&chars, i, ':') {
                TokenKind::Macro
            } else {
                TokenKind::String
            };
            push_token(&mut tokens, chars[start..i].iter().collect(), kind);
            continue;
        }

        // Numbers (decimal, hex, binary, octal, floats).
        if ch.is_ascii_digit() && (i == 0 || !is_ident_cont(chars[i - 1])) {
            let start = i;
            i += 1;
            while i < n
                && (chars[i].is_ascii_alphanumeric()
                    || chars[i] == '_'
                    || (chars[i] == '.' && i + 1 < n && chars[i + 1].is_ascii_digit()))
            {
                i += 1;
            }
            push_token(
                &mut tokens,
                chars[start..i].iter().collect(),
                TokenKind::Number,
            );
            continue;
        }

        // Identifiers, keywords, types, Rust macros (`foo!`), YAML/TOML keys.
        if is_ident_start(ch) {
            let start = i;
            while i < n && is_ident_cont(chars[i]) {
                i += 1;
            }
            // Rust macro invocation: `println!`
            if lang == Language::Rust && i < n && chars[i] == '!' {
                i += 1;
                push_token(
                    &mut tokens,
                    chars[start..i].iter().collect(),
                    TokenKind::Macro,
                );
                continue;
            }
            let word: String = chars[start..i].iter().collect();
            let kind = classify_word(lang, &word, &chars, i);
            push_token(&mut tokens, word, kind);
            continue;
        }

        // Punctuation / whitespace.
        push_token(&mut tokens, ch.to_string(), TokenKind::Plain);
        i += 1;
    }

    tokens
}

fn classify_word(lang: Language, word: &str, chars: &[char], next_idx: usize) -> TokenKind {
    // YAML / TOML keys before `:` or `=`.
    if lang == Language::Yaml && next_non_ws_is(chars, next_idx, ':') {
        return TokenKind::Macro;
    }
    if lang == Language::Toml && next_non_ws_is(chars, next_idx, '=') {
        return TokenKind::Macro;
    }
    if is_keyword(lang, word) {
        return TokenKind::Keyword;
    }
    if is_builtin_type(lang, word) {
        return TokenKind::Type;
    }
    if matches!(
        lang,
        Language::Rust | Language::TypeScript | Language::Go | Language::Python
    ) && word.chars().next().is_some_and(char::is_uppercase)
        && word.chars().any(char::is_lowercase)
    {
        return TokenKind::Type;
    }
    TokenKind::Plain
}

#[allow(clippy::too_many_lines)]
fn is_keyword(lang: Language, word: &str) -> bool {
    match lang {
        Language::Rust => matches!(
            word,
            "as" | "async"
                | "await"
                | "break"
                | "const"
                | "continue"
                | "crate"
                | "dyn"
                | "else"
                | "enum"
                | "extern"
                | "false"
                | "fn"
                | "for"
                | "if"
                | "impl"
                | "in"
                | "let"
                | "loop"
                | "match"
                | "mod"
                | "move"
                | "mut"
                | "pub"
                | "ref"
                | "return"
                | "self"
                | "Self"
                | "static"
                | "struct"
                | "super"
                | "trait"
                | "true"
                | "type"
                | "unsafe"
                | "use"
                | "where"
                | "while"
        ),
        Language::TypeScript => matches!(
            word,
            "as" | "async"
                | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "default"
                | "delete"
                | "do"
                | "else"
                | "enum"
                | "export"
                | "extends"
                | "false"
                | "finally"
                | "for"
                | "from"
                | "function"
                | "if"
                | "implements"
                | "import"
                | "in"
                | "instanceof"
                | "interface"
                | "let"
                | "new"
                | "null"
                | "of"
                | "private"
                | "protected"
                | "public"
                | "readonly"
                | "return"
                | "static"
                | "switch"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "type"
                | "typeof"
                | "undefined"
                | "var"
                | "void"
                | "while"
                | "yield"
        ),
        Language::Python => matches!(
            word,
            "False"
                | "None"
                | "True"
                | "and"
                | "as"
                | "assert"
                | "async"
                | "await"
                | "break"
                | "class"
                | "continue"
                | "def"
                | "del"
                | "elif"
                | "else"
                | "except"
                | "finally"
                | "for"
                | "from"
                | "global"
                | "if"
                | "import"
                | "in"
                | "is"
                | "lambda"
                | "match"
                | "nonlocal"
                | "not"
                | "or"
                | "pass"
                | "raise"
                | "return"
                | "try"
                | "while"
                | "with"
                | "yield"
        ),
        Language::Go => matches!(
            word,
            "break"
                | "case"
                | "chan"
                | "const"
                | "continue"
                | "default"
                | "defer"
                | "else"
                | "fallthrough"
                | "false"
                | "for"
                | "func"
                | "go"
                | "goto"
                | "if"
                | "import"
                | "interface"
                | "map"
                | "nil"
                | "package"
                | "range"
                | "return"
                | "select"
                | "struct"
                | "switch"
                | "true"
                | "type"
                | "var"
        ),
        Language::Lua => matches!(
            word,
            "and"
                | "break"
                | "do"
                | "else"
                | "elseif"
                | "end"
                | "false"
                | "for"
                | "function"
                | "goto"
                | "if"
                | "in"
                | "local"
                | "nil"
                | "not"
                | "or"
                | "repeat"
                | "return"
                | "then"
                | "true"
                | "until"
                | "while"
        ),
        Language::Shell => matches!(
            word,
            "case"
                | "do"
                | "done"
                | "elif"
                | "else"
                | "esac"
                | "export"
                | "fi"
                | "for"
                | "function"
                | "if"
                | "in"
                | "local"
                | "readonly"
                | "return"
                | "set"
                | "then"
                | "unset"
                | "until"
                | "while"
        ),
        Language::Json | Language::Toml | Language::Yaml => {
            matches!(word, "true" | "false" | "null" | "yes" | "no")
        }
        Language::Sql => {
            let up = word.to_ascii_uppercase();
            matches!(
                up.as_str(),
                "ADD"
                    | "ALL"
                    | "ALTER"
                    | "AND"
                    | "AS"
                    | "ASC"
                    | "BEGIN"
                    | "BETWEEN"
                    | "BY"
                    | "CASE"
                    | "COMMIT"
                    | "CREATE"
                    | "DELETE"
                    | "DESC"
                    | "DISTINCT"
                    | "DROP"
                    | "ELSE"
                    | "END"
                    | "EXISTS"
                    | "FALSE"
                    | "FROM"
                    | "GROUP"
                    | "HAVING"
                    | "IN"
                    | "INDEX"
                    | "INNER"
                    | "INSERT"
                    | "INTO"
                    | "IS"
                    | "JOIN"
                    | "LEFT"
                    | "LIKE"
                    | "LIMIT"
                    | "NOT"
                    | "NULL"
                    | "OFFSET"
                    | "ON"
                    | "OR"
                    | "ORDER"
                    | "OUTER"
                    | "PRIMARY"
                    | "RETURNING"
                    | "RIGHT"
                    | "ROLLBACK"
                    | "SELECT"
                    | "SET"
                    | "TABLE"
                    | "THEN"
                    | "TRUE"
                    | "UNION"
                    | "UPDATE"
                    | "VALUES"
                    | "WHEN"
                    | "WHERE"
                    | "WITH"
            )
        }
        Language::Plain => false,
    }
}

fn is_builtin_type(lang: Language, word: &str) -> bool {
    match lang {
        Language::Rust => matches!(
            word,
            "bool"
                | "char"
                | "str"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "isize"
                | "f32"
                | "f64"
                | "String"
                | "Vec"
                | "Option"
                | "Result"
                | "Box"
                | "Arc"
                | "Rc"
        ),
        Language::TypeScript => matches!(
            word,
            "string" | "number" | "boolean" | "any" | "unknown" | "never" | "object" | "bigint"
        ),
        Language::Python => matches!(
            word,
            "int" | "float" | "str" | "bool" | "bytes" | "list" | "dict" | "set" | "tuple"
        ),
        Language::Go => matches!(
            word,
            "bool"
                | "byte"
                | "error"
                | "float32"
                | "float64"
                | "int"
                | "int8"
                | "int16"
                | "int32"
                | "int64"
                | "rune"
                | "string"
                | "uint"
                | "uint8"
                | "uint16"
                | "uint32"
                | "uint64"
                | "uintptr"
        ),
        Language::Sql => {
            let up = word.to_ascii_uppercase();
            matches!(
                up.as_str(),
                "INT"
                    | "INTEGER"
                    | "BIGINT"
                    | "SMALLINT"
                    | "TEXT"
                    | "VARCHAR"
                    | "BOOLEAN"
                    | "BOOL"
                    | "TIMESTAMP"
                    | "UUID"
                    | "JSON"
                    | "JSONB"
                    | "NUMERIC"
                    | "REAL"
            )
        }
        _ => false,
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_cont(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_rust_lifetime(lang: Language, chars: &[char], quote_idx: usize) -> bool {
    if lang != Language::Rust {
        return false;
    }
    let next = chars.get(quote_idx + 1).copied();
    if next == Some('\\') {
        return false;
    }
    if chars.get(quote_idx + 2) == Some(&'\'') {
        return false;
    }
    next.is_some_and(is_ident_start)
}

fn next_non_ws_is(chars: &[char], mut idx: usize, target: char) -> bool {
    while idx < chars.len() && chars[idx].is_whitespace() {
        idx += 1;
    }
    chars.get(idx) == Some(&target)
}

fn push_token(tokens: &mut Vec<(String, TokenKind)>, text: String, kind: TokenKind) {
    if text.is_empty() {
        return;
    }
    if let Some((last_text, last_kind)) = tokens.last_mut()
        && *last_kind == kind
    {
        last_text.push_str(&text);
        return;
    }
    tokens.push((text, kind));
}

const fn token_style(lang: Language, kind: TokenKind, theme: Theme) -> Style {
    if matches!(lang, Language::Plain) {
        return theme.syn_monochrome();
    }
    match kind {
        TokenKind::Keyword => theme.syn_keyword(),
        TokenKind::Type => theme.syn_type(),
        TokenKind::String => theme.syn_string(),
        TokenKind::Comment => theme.syn_comment(),
        TokenKind::Number => theme.syn_number(),
        TokenKind::Macro => theme.syn_macro(),
        TokenKind::Plain => theme.syn_plain(),
    }
}

fn expand_tabs(line: &str) -> String {
    if !line.contains('\t') {
        return line.to_owned();
    }
    line.replace('\t', "    ")
}

fn wrap_code_spans(spans: &[Span<'static>], max_cols: usize) -> Vec<Vec<Span<'static>>> {
    if spans.is_empty() {
        return vec![Vec::new()];
    }
    let mut rows: Vec<Vec<Span<'static>>> = Vec::new();
    let mut current: Vec<Span<'static>> = Vec::new();
    let mut col = 0usize;

    for span in spans {
        let style = span.style;
        let mut buf = String::new();
        for ch in span.content.chars() {
            if col >= max_cols {
                if !buf.is_empty() {
                    current.push(Span::styled(std::mem::take(&mut buf), style));
                }
                rows.push(std::mem::take(&mut current));
                col = 0;
            }
            buf.push(ch);
            col += 1;
        }
        if !buf.is_empty() {
            current.push(Span::styled(buf, style));
        }
    }

    if !current.is_empty() || rows.is_empty() {
        rows.push(current);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::ColorSupport;

    #[test]
    fn parses_closed_and_unclosed_streaming_fences() {
        let md = "Intro\n```rust\nfn main() {}\n```\nMiddle\n```json\n{\"ok\": true";
        let blocks = parse_markdown_blocks(md);
        assert_eq!(
            blocks,
            vec![
                MarkdownBlock::Prose("Intro".to_owned()),
                MarkdownBlock::CodeFence {
                    lang: "rust".to_owned(),
                    code: "fn main() {}".to_owned(),
                    closed: true,
                },
                MarkdownBlock::Prose("Middle".to_owned()),
                MarkdownBlock::CodeFence {
                    lang: "json".to_owned(),
                    code: "{\"ok\": true".to_owned(),
                    closed: false,
                },
            ]
        );
    }

    #[test]
    fn tokenizes_rust_json_shell_and_unknown_cleanly() {
        let mut bc = false;
        let rs = tokenize_line(
            Language::Rust,
            "#[derive(Debug)] fn run(n: usize) -> String { println!(\"hi\", 42); // ok",
            &mut bc,
        );
        assert!(
            rs.iter()
                .any(|(t, k)| t == "#[derive(Debug)]" && *k == TokenKind::Macro)
        );
        assert!(
            rs.iter()
                .any(|(t, k)| t == "fn" && *k == TokenKind::Keyword)
        );
        assert!(
            rs.iter()
                .any(|(t, k)| t == "usize" && *k == TokenKind::Type)
        );
        assert!(
            rs.iter()
                .any(|(t, k)| t == "println!" && *k == TokenKind::Macro)
        );
        assert!(
            rs.iter()
                .any(|(t, k)| t == "\"hi\"" && *k == TokenKind::String)
        );
        assert!(rs.iter().any(|(t, k)| t == "42" && *k == TokenKind::Number));
        assert!(
            rs.iter()
                .any(|(t, k)| t.starts_with("//") && *k == TokenKind::Comment)
        );

        let mut bc2 = false;
        let js = tokenize_line(Language::Json, "{\"count\": 7, \"ok\": true}", &mut bc2);
        assert!(
            js.iter()
                .any(|(t, k)| t == "\"count\"" && *k == TokenKind::Macro)
        );
        assert!(js.iter().any(|(t, k)| t == "7" && *k == TokenKind::Number));
        assert!(
            js.iter()
                .any(|(t, k)| t == "true" && *k == TokenKind::Keyword)
        );

        let mut bc3 = false;
        let sh = tokenize_line(
            Language::Shell,
            "export FOO=$HOME --verbose # note",
            &mut bc3,
        );
        assert!(
            sh.iter()
                .any(|(t, k)| t == "export" && *k == TokenKind::Keyword)
        );
        assert!(
            sh.iter()
                .any(|(t, k)| t == "$HOME" && *k == TokenKind::Macro)
        );
        assert!(
            sh.iter()
                .any(|(t, k)| t == "--verbose" && *k == TokenKind::Macro)
        );
        assert!(
            sh.iter()
                .any(|(t, k)| t == "# note" && *k == TokenKind::Comment)
        );

        let mut bc4 = false;
        let plain = tokenize_line(Language::from_info("brainfuck"), "++[>++<-]", &mut bc4);
        assert_eq!(plain, vec![("++[>++<-]".to_owned(), TokenKind::Plain)]);
    }

    #[test]
    fn renders_bordered_code_card_with_background_tint_and_no_color_fallback() {
        let tc = Theme::new(true, ColorSupport::TrueColor);
        let lines = render_code_card("rust", "let x = 1;", true, 40, tc);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].to_string().starts_with("╭─ rust "));
        assert!(lines[2].to_string().starts_with("╰"));
        let has_kw_color = lines[1]
            .spans
            .iter()
            .any(|s| s.content == "let" && s.style.fg.is_some() && s.style.bg.is_some());
        assert!(has_kw_color, "expected colored keyword on tinted card bg");

        let no_color = Theme::new(false, ColorSupport::TrueColor);
        let mono_lines = render_code_card("rust", "let x = 1;", true, 40, no_color);
        let has_any_bg = mono_lines[1].spans.iter().any(|s| s.style.bg.is_some());
        assert!(
            !has_any_bg,
            "no-color mode must never emit background fills"
        );
    }
}
