//! Markdown inline link, bare URL, and GitHub `owner/repo#N` reference parser.
//!
//! Replaces `[label](https://...)`, `<https://...>`, bare `https://...` URLs,
//! and `owner/repo#N` PR/issue references outside inline code spans with
//! sentinel-wrapped labels so `tui-markdown` never emits verbose `(https://...)`
//! suffixes and every visible link carries exact cell coordinates for both
//! OSC 8 `Cmd+click` and plain left-click hit-testing.

use ratatui::text::{Line, Span};

use crate::term::osc8::LinkSpan;
use crate::term::sanitize::validate_http_url;

/// Unicode noncharacter sentinel opening a link label before `tui-markdown` parsing.
pub(crate) const LINK_START: char = '\u{FDD0}';
/// Unicode noncharacter sentinel closing a link label before `tui-markdown` parsing.
pub(crate) const LINK_END: char = '\u{FDD1}';

/// Exact column span and target URL for one visible link segment on a rendered row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowLink {
    pub col_offset: u16,
    pub width: u16,
    pub url: String,
    pub id: String,
}

/// Preprocesses Markdown prose (already split away from fenced code blocks),
/// extracting Markdown inline links `[label](https://...)`, autolinks `<https://...>`,
/// bare `https://...` URLs, and GitHub `owner/repo#N` references outside inline code spans.
///
/// Returns `(transformed_markdown, urls)` where each `LINK_START .. LINK_END` pair
/// corresponds sequentially to an entry in `urls`.
pub fn preprocess_prose_links(prose: &str) -> (String, Vec<String>) {
    let bytes = prose.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut urls = Vec::new();
    let mut i = 0usize;

    while i < len {
        let b = bytes[i];

        // 1. Inline code spans (`...`, ``...``, etc.): copy verbatim, never linkify inside.
        if b == b'`' {
            let tick_count = count_run(bytes, i, b'`');
            if let Some(end_idx) = find_closing_backticks(bytes, i + tick_count, tick_count) {
                out.push_str(&prose[i..end_idx]);
                i = end_idx;
            } else {
                out.push_str(&prose[i..i + tick_count]);
                i += tick_count;
            }
            continue;
        }

        // 2. Backslash escape: copy escaped char verbatim so `\[` doesn't start a link.
        if b == b'\\' && i + 1 < len {
            let next_ch = prose[i + 1..].chars().next().unwrap_or('\\');
            let step = 1 + next_ch.len_utf8();
            out.push_str(&prose[i..i + step]);
            i += step;
            continue;
        }

        // 3. Markdown image `![alt](dest)`: keep untouched so we never treat it as a link.
        if b == b'!'
            && i + 1 < len
            && bytes[i + 1] == b'['
            && let Some((_, _, end_idx)) = parse_markdown_link(prose, i + 1)
        {
            out.push_str(&prose[i..end_idx]);
            i = end_idx;
            continue;
        }

        // 4. Markdown inline link `[label](https://...)`.
        if b == b'['
            && let Some((label, dest, end_idx)) = parse_markdown_link(prose, i)
            && !label.trim().is_empty()
            && let Ok(valid_url) = validate_http_url(dest)
        {
            urls.push(valid_url.to_owned());
            out.push(LINK_START);
            if label.trim() == valid_url {
                push_escaped_markdown(&mut out, valid_url);
            } else {
                out.push_str(label);
            }
            out.push(LINK_END);
            i = end_idx;
            continue;
        }

        // 5. Autolink `<https://...>` or `<http://...>`.
        if b == b'<'
            && (prose[i + 1..].starts_with("https://") || prose[i + 1..].starts_with("http://"))
            && let Some(rel_gt) = prose[i + 1..].find('>')
        {
            let candidate = &prose[i + 1..i + 1 + rel_gt];
            if !candidate.chars().any(char::is_whitespace)
                && let Ok(valid_url) = validate_http_url(candidate)
            {
                urls.push(valid_url.to_owned());
                out.push(LINK_START);
                push_escaped_markdown(&mut out, valid_url);
                out.push(LINK_END);
                i = i + 2 + rel_gt;
                continue;
            }
        }

        // 6. Bare `https://...` or `http://...` URL.
        if (prose[i..].starts_with("https://") || prose[i..].starts_with("http://"))
            && is_url_start_boundary(&prose[..i])
            && let Some((valid_url, byte_len)) = parse_bare_url(&prose[i..])
        {
            urls.push(valid_url.to_owned());
            out.push(LINK_START);
            push_escaped_markdown(&mut out, valid_url);
            out.push(LINK_END);
            i += byte_len;
            continue;
        }

        // 7. GitHub `owner/repo#N` reference.
        if b.is_ascii_alphanumeric()
            && is_github_ref_boundary(&prose[..i])
            && let Some((matched, gh_url, byte_len)) = parse_github_ref(&prose[i..])
        {
            urls.push(gh_url);
            out.push(LINK_START);
            push_escaped_markdown(&mut out, matched);
            out.push(LINK_END);
            i += byte_len;
            continue;
        }

        let ch = prose[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }

    (out, urls)
}

/// Scans a plain rendered Ratatui `Line` for bare `http(s)://` URLs and `owner/repo#N`
/// references and appends validated `LinkSpan`s using terminal cell display widths.
pub(crate) fn extract_plain_line_links(
    line: &Line<'_>,
    base_x: u16,
    y: u16,
    max_width: u16,
    links: &mut Vec<LinkSpan>,
) {
    let mut col = 0usize;
    for span in &line.spans {
        let text = span.content.as_ref();
        let bytes = text.as_bytes();
        let mut i = 0usize;

        while i < bytes.len() {
            if (text[i..].starts_with("https://") || text[i..].starts_with("http://"))
                && is_url_start_boundary(&text[..i])
                && let Some((valid_url, byte_len)) = parse_bare_url(&text[i..])
            {
                let start_col = col + display_width(&text[..i]);
                let width = display_width(&text[i..i + byte_len]);
                push_link_span(base_x, y, max_width, start_col, width, valid_url, links);
                i += byte_len;
                continue;
            }

            if bytes[i].is_ascii_alphanumeric()
                && is_github_ref_boundary(&text[..i])
                && let Some((_, gh_url, byte_len)) = parse_github_ref(&text[i..])
            {
                let start_col = col + display_width(&text[..i]);
                let width = display_width(&text[i..i + byte_len]);
                push_link_span(base_x, y, max_width, start_col, width, &gh_url, links);
                i += byte_len;
                continue;
            }

            let ch = text[i..].chars().next().unwrap_or(' ');
            i += ch.len_utf8();
        }
        col += display_width(text);
    }
}

/// Computes terminal cell display width of `s` using Ratatui's own width rules.
pub(crate) fn display_width(s: &str) -> usize {
    Span::raw(s).width()
}

fn push_link_span(
    base_x: u16,
    y: u16,
    max_width: u16,
    char_offset: usize,
    char_len: usize,
    url: &str,
    links: &mut Vec<LinkSpan>,
) {
    if let (Ok(off_u16), Ok(len_u16)) = (u16::try_from(char_offset), u16::try_from(char_len))
        && off_u16 < max_width
    {
        let clamped_w = len_u16.min(max_width.saturating_sub(off_u16));
        if clamped_w > 0
            && let Ok(link_span) = LinkSpan::new(base_x.saturating_add(off_u16), y, clamped_w, url)
        {
            links.push(link_span);
        }
    }
}

fn count_run(bytes: &[u8], start: usize, target: u8) -> usize {
    let mut n = 0usize;
    while start + n < bytes.len() && bytes[start + n] == target {
        n += 1;
    }
    n
}

fn find_closing_backticks(bytes: &[u8], from: usize, count: usize) -> Option<usize> {
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let run = count_run(bytes, i, b'`');
            if run == count {
                return Some(i + run);
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

/// Parses `[label](dest)` starting at `start` (which must point to `[`).
/// Returns `(label, destination_url, end_byte_idx)`.
fn parse_markdown_link(input: &str, start: usize) -> Option<(&str, &str, usize)> {
    let bytes = input.as_bytes();
    let label_end = find_link_label_end(bytes, start)?;
    let label = &input[start + 1..label_end];
    let (dest, end_idx) = parse_link_destination(input, label_end + 1)?;
    Some((label, dest, end_idx))
}

fn find_link_label_end(bytes: &[u8], start: usize) -> Option<usize> {
    if *bytes.get(start)? != b'[' {
        return None;
    }
    let mut i = start + 1;
    let mut bracket_depth = 1usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() => i += 2,
            b'`' => {
                let run = count_run(bytes, i, b'`');
                i = find_closing_backticks(bytes, i + run, run).unwrap_or(i + run);
            }
            b'[' => {
                bracket_depth += 1;
                i += 1;
            }
            b']' => {
                bracket_depth -= 1;
                if bracket_depth == 0 {
                    return Some(i);
                }
                i += 1;
            }
            b'\n' if i + 1 < bytes.len() && bytes[i + 1] == b'\n' => return None,
            _ => i += 1,
        }
    }
    None
}

fn parse_link_destination(input: &str, paren_open: usize) -> Option<(&str, usize)> {
    let bytes = input.as_bytes();
    if *bytes.get(paren_open)? != b'(' {
        return None;
    }

    let mut j = paren_open + 1;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t') {
        j += 1;
    }
    if j >= bytes.len() {
        return None;
    }

    let (dest, after_dest) = if bytes[j] == b'<' {
        let rel_gt = input[j + 1..].find('>')?;
        let d = &input[j + 1..j + 1 + rel_gt];
        if d.contains('\n') {
            return None;
        }
        (d, j + 2 + rel_gt)
    } else {
        let dest_start = j;
        let mut paren_depth = 0usize;
        while j < bytes.len() {
            match bytes[j] {
                b'(' => {
                    paren_depth += 1;
                    j += 1;
                }
                b')' if paren_depth == 0 => break,
                b')' => {
                    paren_depth -= 1;
                    j += 1;
                }
                b' ' | b'\t' | b'\n' | b'\r' => break,
                _ => j += 1,
            }
        }
        (&input[dest_start..j], j)
    };

    let mut k = after_dest;
    while k < bytes.len() && bytes[k] != b')' {
        if bytes[k] == b'\n' {
            return None;
        }
        if matches!(bytes[k], b'"' | b'\'') {
            let quote = bytes[k];
            k += 1;
            while k < bytes.len() && bytes[k] != quote {
                k += if bytes[k] == b'\\' && k + 1 < bytes.len() {
                    2
                } else {
                    1
                };
            }
            if k < bytes.len() {
                k += 1;
            }
        } else {
            k += 1;
        }
    }
    if *bytes.get(k)? != b')' {
        return None;
    }

    Some((dest.trim(), k + 1))
}

fn parse_bare_url(slice: &str) -> Option<(&str, usize)> {
    let mut end = 0usize;
    let mut paren_depth = 0usize;
    for (idx, ch) in slice.char_indices() {
        if ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\'' | '`') {
            break;
        }
        if ch == '(' {
            paren_depth += 1;
        } else if ch == ')' {
            if paren_depth == 0 {
                break;
            }
            paren_depth -= 1;
        } else if matches!(ch, ']' | '}') {
            break;
        }
        end = idx + ch.len_utf8();
    }

    let mut candidate = &slice[..end];
    while let Some(last) = candidate.chars().last() {
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?') {
            candidate = &candidate[..candidate.len() - last.len_utf8()];
        } else {
            break;
        }
    }

    let valid = validate_http_url(candidate).ok()?;
    Some((valid, valid.len()))
}

fn parse_github_ref(slice: &str) -> Option<(&str, String, usize)> {
    let bytes = slice.as_bytes();
    let mut i = 0usize;

    // Owner: 1..=39 ASCII alnum/hyphen, starting with alnum, not ending with hyphen.
    while i < bytes.len() && i < 39 && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
        i += 1;
    }
    if i == 0 || bytes[i - 1] == b'-' || *bytes.get(i)? != b'/' {
        return None;
    }
    let owner = &slice[..i];
    i += 1;

    // Repo: 1..=100 ASCII alnum / '.' / '_' / '-', not "." or "..", not ending with '.'.
    let repo_start = i;
    while i < bytes.len()
        && (i - repo_start) < 100
        && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'.' | b'_' | b'-'))
    {
        i += 1;
    }
    let repo = &slice[repo_start..i];
    if repo.is_empty()
        || repo == "."
        || repo == ".."
        || repo.ends_with('.')
        || *bytes.get(i)? != b'#'
    {
        return None;
    }
    i += 1;

    // Number: 1..=10 ASCII digits starting with 1..=9.
    let num_start = i;
    if !bytes.get(i).is_some_and(|b| matches!(b, b'1'..=b'9')) {
        return None;
    }
    while i < bytes.len() && (i - num_start) < 10 && bytes[i].is_ascii_digit() {
        i += 1;
    }
    // Must end at a clean non-word boundary (not followed by alnum, '_', or '/').
    if let Some(&next) = bytes.get(i)
        && (next.is_ascii_alphanumeric() || matches!(next, b'_' | b'/'))
    {
        return None;
    }

    let num = &slice[num_start..i];
    let matched = &slice[..i];
    let url = format!("https://github.com/{owner}/{repo}/pull/{num}");
    let _ = validate_http_url(&url).ok()?;
    Some((matched, url, i))
}

fn is_url_start_boundary(prefix: &str) -> bool {
    match prefix.chars().last() {
        None => true,
        Some(ch) => !ch.is_alphanumeric(),
    }
}

fn is_github_ref_boundary(prefix: &str) -> bool {
    match prefix.chars().last() {
        None => true,
        Some(ch) => !ch.is_alphanumeric() && !matches!(ch, '/' | '.' | '-' | '_' | '@' | '#'),
    }
}

/// Backslash-escapes Markdown inline punctuation so `pulldown-cmark` renders literal URLs
/// and `owner/repo#N` strings without turning `_` or `*` into emphasis.
fn push_escaped_markdown(out: &mut String, text: &str) {
    for ch in text.chars() {
        if matches!(ch, '\\' | '_' | '*' | '~' | '`' | '[' | ']' | '<' | '>') {
            out.push('\\');
        }
        out.push(ch);
    }
}
