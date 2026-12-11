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
    Markdown,
    Plain,
}

impl Language {
    /// Resolves a Markdown fence info string (e.g. `rs`, `tsx`, `bash`, `md`) into a language.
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
            "md" | "markdown" | "mdx" => Self::Markdown,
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
    Arg,
    Plain,
}

/// Rendered Capy-web two-zone code card lines plus optional `⧉ Copy` button coordinates.
#[derive(Debug, Clone)]
pub struct RenderedCodeCard {
    pub lines: Vec<Line<'static>>,
    /// Relative `(row_offset, col_offset, width)` of the clickable `⧉ Copy` control inside the card.
    pub copy_button: Option<(usize, u16, u16)>,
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

/// Renders a fenced code block as a Capy-web two-zone rounded code card.
pub fn render_code_card(
    lang_raw: &str,
    code: &str,
    closed: bool,
    max_width: u16,
    theme: Theme,
) -> Vec<Line<'static>> {
    render_code_card_with_meta(lang_raw, code, closed, max_width, theme).lines
}

/// Renders a Capy-web two-zone rounded code card with header bar (`lang` + `⧉ Copy`),
/// `├───┤` hairline divider, syntax-highlighted body, and exact copy-button hit coordinates.
#[allow(clippy::too_many_lines)]
pub fn render_code_card_with_meta(
    lang_raw: &str,
    code: &str,
    closed: bool,
    max_width: u16,
    theme: Theme,
) -> RenderedCodeCard {
    const COPY_LABEL: &str = "⧉ Copy";
    const COPY_COLS: usize = 6;

    let card_width = usize::from(max_width.max(12));
    let inner_box = card_width.saturating_sub(2);
    let h_pad = if card_width >= 24 { 2 } else { 1 };
    let inner_width = inner_box.saturating_sub(h_pad * 2).max(4);
    let border_style = theme.code_card_border();
    let header_fill = theme.on_code_header_bg(Style::new());
    let bg_fill = theme.syn_plain();
    let lang = Language::from_info(lang_raw);

    let mut out = Vec::new();

    // Row 0: Top rounded border ╭──────────────╮
    out.push(Line::from(Span::styled(
        format!("╭{}╮", "─".repeat(inner_box)),
        border_style,
    )));

    // Row 1: Header bar │  sh           ⧉ Copy  │
    let base_label = if lang_raw.trim().is_empty() {
        "code".to_owned()
    } else {
        lang_raw.trim().to_owned()
    };
    let show_copy = inner_width >= COPY_COLS + 3;
    let label_cap = if show_copy {
        inner_width.saturating_sub(COPY_COLS + 1).max(1)
    } else {
        inner_width
    };
    let streaming_tag = if !closed && base_label.chars().count() + 12 <= label_cap {
        " · streaming"
    } else {
        ""
    };
    let raw_header_label = format!("{base_label}{streaming_tag}");
    let header_label = truncate_code_label(&raw_header_label, label_cap);
    let label_cols = header_label.chars().count();

    let pad_str = " ".repeat(h_pad);
    let mut header_spans = vec![
        Span::styled("│", border_style),
        Span::styled(pad_str.clone(), header_fill),
        Span::styled(header_label, theme.code_lang_badge()),
    ];
    let copy_button = if show_copy {
        let gap = inner_width.saturating_sub(label_cols + COPY_COLS);
        if gap > 0 {
            header_spans.push(Span::styled(" ".repeat(gap), header_fill));
        }
        let copy_col = 1 + h_pad + label_cols + gap;
        header_spans.push(Span::styled(COPY_LABEL, theme.code_copy_button()));
        header_spans.push(Span::styled(pad_str.clone(), header_fill));
        header_spans.push(Span::styled("│", border_style));
        let col_u16 = u16::try_from(copy_col).unwrap_or(0);
        let width_u16 = u16::try_from(COPY_COLS).unwrap_or(6);
        Some((1usize, col_u16, width_u16))
    } else {
        let trail = inner_width.saturating_sub(label_cols);
        if trail > 0 {
            header_spans.push(Span::styled(" ".repeat(trail), header_fill));
        }
        header_spans.push(Span::styled(pad_str.clone(), header_fill));
        header_spans.push(Span::styled("│", border_style));
        None
    };
    out.push(Line::from(header_spans));

    // Row 2: Header/body hairline divider ├──────────────┤
    out.push(Line::from(Span::styled(
        format!("├{}┤", "─".repeat(inner_box)),
        border_style,
    )));

    // Code body rows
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

            let mut spans = Vec::with_capacity(row_spans.len() + 5);
            spans.push(Span::styled("│", border_style));
            spans.push(Span::styled(pad_str.clone(), bg_fill));
            spans.extend(row_spans);
            if pad > 0 {
                spans.push(Span::styled(" ".repeat(pad), bg_fill));
            }
            spans.push(Span::styled(pad_str.clone(), bg_fill));
            spans.push(Span::styled("│", border_style));
            out.push(Line::from(spans));
        }
    }

    // Footer: ╰──────────────╯
    out.push(Line::from(Span::styled(
        format!("╰{}╯", "─".repeat(inner_box)),
        border_style,
    )));

    RenderedCodeCard {
        lines: out,
        copy_button,
    }
}

fn truncate_code_label(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    if max_chars <= 1 {
        return s.chars().take(max_chars).collect();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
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
    if lang == Language::Markdown {
        return tokenize_markdown_line(line);
    }

    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    let mut i = 0usize;
    let mut tokens: Vec<(String, TokenKind)> = Vec::new();
    let mut shell_cmd_pos = lang == Language::Shell;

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
            shell_cmd_pos = false;
            push_token(
                &mut tokens,
                chars[start..i].iter().collect(),
                TokenKind::Macro,
            );
            continue;
        }
        // Shell paths starting with ./, ../, ~/, or / (e.g. ./scripts/build.sh, ~/.capy).
        if lang == Language::Shell
            && (i == 0 || chars[i - 1].is_whitespace() || chars[i - 1] == '=')
            && matches!(ch, '.' | '~' | '/')
            && i + 1 < n
            && !chars[i + 1].is_whitespace()
        {
            let start = i;
            while i < n
                && !chars[i].is_whitespace()
                && !matches!(chars[i], ';' | '|' | '&' | ')' | '(' | '"' | '\'')
            {
                i += 1;
            }
            shell_cmd_pos = false;
            push_token(
                &mut tokens,
                chars[start..i].iter().collect(),
                TokenKind::Arg,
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

        // Identifiers, keywords, types, Rust macros (`foo!`), YAML/TOML keys, Shell cmds & paths.
        if is_ident_start(ch) {
            let start = i;
            if lang == Language::Shell {
                while i < n
                    && (is_ident_cont(chars[i]) || matches!(chars[i], '-' | '/' | '.' | ':'))
                {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                let is_assign = i < n && chars[i] == '=';
                let kind = if is_assign {
                    TokenKind::Plain
                } else if is_keyword(Language::Shell, &word)
                    || (shell_cmd_pos && !word.contains('/'))
                    || is_shell_command(&word)
                {
                    shell_cmd_pos = matches!(word.as_str(), "sudo" | "env" | "time" | "exec");
                    TokenKind::Keyword
                } else {
                    shell_cmd_pos = false;
                    TokenKind::Arg
                };
                push_token(&mut tokens, word, kind);
                continue;
            }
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
        if lang == Language::Shell && matches!(ch, '|' | ';' | '&') {
            shell_cmd_pos = true;
        } else if lang == Language::Shell && !ch.is_whitespace() && ch != '=' {
            shell_cmd_pos = false;
        }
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
        Language::Markdown | Language::Plain => false,
    }
}

fn is_shell_command(word: &str) -> bool {
    matches!(
        word,
        "git"
            | "cargo"
            | "rustc"
            | "rustup"
            | "capy"
            | "ls"
            | "cd"
            | "cp"
            | "mv"
            | "rm"
            | "mkdir"
            | "touch"
            | "cat"
            | "echo"
            | "printf"
            | "curl"
            | "wget"
            | "gh"
            | "npm"
            | "npx"
            | "pnpm"
            | "yarn"
            | "bun"
            | "uv"
            | "pip"
            | "python"
            | "python3"
            | "node"
            | "go"
            | "docker"
            | "kubectl"
            | "make"
            | "rg"
            | "fd"
            | "grep"
            | "sed"
            | "awk"
            | "find"
            | "chmod"
            | "chown"
            | "ssh"
            | "scp"
            | "tar"
            | "brew"
            | "apt"
            | "sudo"
            | "env"
            | "which"
            | "head"
            | "tail"
            | "wc"
            | "sort"
            | "uniq"
            | "xargs"
            | "jq"
    )
}

/// Pure-Rust single-line Markdown tokenizer for ```markdown / ```md code cards.
#[allow(clippy::too_many_lines)]
fn tokenize_markdown_line(line: &str) -> Vec<(String, TokenKind)> {
    let chars: Vec<char> = line.chars().collect();
    let n = chars.len();
    let mut tokens: Vec<(String, TokenKind)> = Vec::new();
    let indent = chars.iter().take_while(|c| c.is_whitespace()).count();
    if indent > 0 {
        push_token(
            &mut tokens,
            chars[..indent].iter().collect(),
            TokenKind::Plain,
        );
    }
    if indent >= n {
        return tokens;
    }

    let rest = &chars[indent..];
    // ATX headings: # .. ###### followed by space or end-of-line
    if rest[0] == '#' {
        let hashes = rest.iter().take_while(|&&c| c == '#').count();
        if hashes <= 6 && (hashes == rest.len() || rest[hashes].is_whitespace()) {
            push_token(&mut tokens, rest.iter().collect(), TokenKind::Keyword);
            return tokens;
        }
    }

    // Blockquotes: > ...
    if rest[0] == '>' {
        push_token(&mut tokens, rest.iter().collect(), TokenKind::Comment);
        return tokens;
    }

    // Horizontal rules: ---, ***, ___
    if matches!(rest[0], '-' | '*' | '_') {
        let marker = rest[0];
        let count = rest.iter().filter(|&&c| c == marker).count();
        if count >= 3 && rest.iter().all(|&c| c == marker || c.is_whitespace()) {
            push_token(&mut tokens, rest.iter().collect(), TokenKind::Comment);
            return tokens;
        }
    }

    // Unordered list bullets (-, *, +) and ordered list markers (1., 2))
    let mut inline_start = indent;
    if matches!(rest[0], '-' | '*' | '+') && rest.get(1).is_some_and(|c| c.is_whitespace()) {
        push_token(&mut tokens, rest[..2].iter().collect(), TokenKind::Macro);
        inline_start = indent + 2;
    } else if rest[0].is_ascii_digit() {
        let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
        if digits < rest.len()
            && matches!(rest[digits], '.' | ')')
            && rest.get(digits + 1).is_some_and(|c| c.is_whitespace())
        {
            let marker_len = digits + 2;
            push_token(
                &mut tokens,
                rest[..marker_len].iter().collect(),
                TokenKind::Macro,
            );
            inline_start = indent + marker_len;
        }
    }

    tokenize_markdown_inline(&chars, inline_start, &mut tokens);
    tokens
}

fn tokenize_markdown_inline(chars: &[char], mut i: usize, tokens: &mut Vec<(String, TokenKind)>) {
    let n = chars.len();
    while i < n {
        let ch = chars[i];

        // Inline code: `...`
        if ch == '`' {
            let start = i;
            i += 1;
            while i < n && chars[i] != '`' {
                i += 1;
            }
            if i < n {
                i += 1;
            }
            push_token(tokens, chars[start..i].iter().collect(), TokenKind::Type);
            continue;
        }

        // Bold: **...** or __...__
        if (ch == '*' || ch == '_')
            && i + 1 < n
            && chars[i + 1] == ch
            && let Some(close) = find_double_delim(chars, i + 2, ch)
        {
            let end = close + 2;
            push_token(tokens, chars[i..end].iter().collect(), TokenKind::String);
            i = end;
            continue;
        }

        // Italic: *...* or _..._ (avoid mid-identifier underscores like foo_bar)
        if (ch == '*' || (ch == '_' && (i == 0 || !is_ident_cont(chars[i - 1]))))
            && i + 1 < n
            && !chars[i + 1].is_whitespace()
            && let Some(close) = find_single_delim(chars, i + 1, ch)
        {
            let end = close + 1;
            push_token(tokens, chars[i..end].iter().collect(), TokenKind::String);
            i = end;
            continue;
        }

        // Markdown link: [label](url)
        if ch == '['
            && let Some(rb) = chars[i + 1..]
                .iter()
                .position(|&c| c == ']')
                .map(|p| i + 1 + p)
            && rb + 1 < n
            && chars[rb + 1] == '('
            && let Some(rp) = chars[rb + 2..]
                .iter()
                .position(|&c| c == ')')
                .map(|p| rb + 2 + p)
        {
            push_token(tokens, chars[i..=rb].iter().collect(), TokenKind::Arg);
            push_token(
                tokens,
                chars[rb + 1..=rp].iter().collect(),
                TokenKind::Comment,
            );
            i = rp + 1;
            continue;
        }

        push_token(tokens, ch.to_string(), TokenKind::Plain);
        i += 1;
    }
}

fn find_double_delim(chars: &[char], mut idx: usize, delim: char) -> Option<usize> {
    while idx + 1 < chars.len() {
        if chars[idx] == delim && chars[idx + 1] == delim {
            return Some(idx);
        }
        idx += 1;
    }
    None
}

fn find_single_delim(chars: &[char], mut idx: usize, delim: char) -> Option<usize> {
    while idx < chars.len() {
        if chars[idx] == delim && !chars[idx - 1].is_whitespace() {
            return Some(idx);
        }
        idx += 1;
    }
    None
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
        TokenKind::Arg => theme.syn_arg(),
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
    fn renders_two_zone_capy_web_code_card_with_copy_button_and_no_color_fallback() {
        let tc = Theme::new(true, ColorSupport::TrueColor);
        let card = render_code_card_with_meta(
            "sh",
            "git pull\ncargo install --path crates/capy-cli --locked",
            true,
            56,
            tc,
        );
        // Top border + header bar + divider + 2 code rows + bottom border = 6 rows.
        assert_eq!(card.lines.len(), 6);
        assert!(card.lines[0].to_string().starts_with("╭───"));
        assert!(card.lines[0].to_string().ends_with('╮'));
        let header = card.lines[1].to_string();
        assert!(header.contains("sh"), "header missing lang: {header}");
        assert!(
            header.contains("⧉ Copy"),
            "header missing Copy button: {header}"
        );
        assert!(card.lines[2].to_string().starts_with("├───"));
        assert!(card.lines[2].to_string().ends_with('┤'));
        assert!(card.lines[5].to_string().starts_with("╰───"));

        let (copy_row, copy_col, copy_w) = card.copy_button.expect("copy button rect");
        assert_eq!(copy_row, 1);
        assert_eq!(copy_w, 6);
        let header_chars: Vec<char> = header.chars().collect();
        let slice: String = header_chars[usize::from(copy_col)..usize::from(copy_col + copy_w)]
            .iter()
            .collect();
        assert_eq!(slice, "⧉ Copy");

        let has_kw_color = card.lines[3]
            .spans
            .iter()
            .any(|s| s.content == "git" && s.style.fg.is_some() && s.style.bg.is_some());
        assert!(
            has_kw_color,
            "expected colored shell command on tinted card bg"
        );

        let no_color = Theme::new(false, ColorSupport::TrueColor);
        let mono_lines = render_code_card("rust", "let x = 1;", true, 40, no_color);
        let has_any_bg = mono_lines
            .iter()
            .flat_map(|l| l.spans.iter())
            .any(|s| s.style.bg.is_some());
        assert!(
            !has_any_bg,
            "no-color mode must never emit background fills"
        );
    }

    #[test]
    fn tokenizes_shell_commands_flags_paths_and_markdown_syntax() {
        let mut bc = false;
        let sh = tokenize_line(
            Language::Shell,
            "cargo install --path crates/capy-cli --locked",
            &mut bc,
        );
        assert!(
            sh.iter()
                .any(|(t, k)| t == "cargo" && *k == TokenKind::Keyword)
        );
        assert!(
            sh.iter()
                .any(|(t, k)| t == "install" && *k == TokenKind::Arg)
        );
        assert!(
            sh.iter()
                .any(|(t, k)| t == "--path" && *k == TokenKind::Macro)
        );
        assert!(
            sh.iter()
                .any(|(t, k)| t == "crates/capy-cli" && *k == TokenKind::Arg)
        );
        assert!(
            sh.iter()
                .any(|(t, k)| t == "--locked" && *k == TokenKind::Macro)
        );

        assert_eq!(Language::from_info("md"), Language::Markdown);
        assert_eq!(Language::from_info("markdown"), Language::Markdown);

        let mut mbc = false;
        let h = tokenize_line(Language::Markdown, "## Design Notes", &mut mbc);
        assert_eq!(h, vec![("## Design Notes".to_owned(), TokenKind::Keyword)]);

        let q = tokenize_line(Language::Markdown, "> Calm craft wins", &mut mbc);
        assert_eq!(
            q,
            vec![("> Calm craft wins".to_owned(), TokenKind::Comment)]
        );

        let li = tokenize_line(
            Language::Markdown,
            "- **Bold** *italic* `code` [Capy](https://capy.ai)",
            &mut mbc,
        );
        assert!(li.iter().any(|(t, k)| t == "- " && *k == TokenKind::Macro));
        assert!(
            li.iter()
                .any(|(t, k)| t == "**Bold**" && *k == TokenKind::String)
        );
        assert!(
            li.iter()
                .any(|(t, k)| t == "*italic*" && *k == TokenKind::String)
        );
        assert!(
            li.iter()
                .any(|(t, k)| t == "`code`" && *k == TokenKind::Type)
        );
        assert!(
            li.iter()
                .any(|(t, k)| t == "[Capy]" && *k == TokenKind::Arg)
        );
        assert!(
            li.iter()
                .any(|(t, k)| t == "(https://capy.ai)" && *k == TokenKind::Comment)
        );
    }
}
