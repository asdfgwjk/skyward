//! A page of the web, read as text and pictures.
//!
//! A recovery has no browser engine and no framework to put one on, so what
//! is read here is what a page is made of rather than how it was styled: its
//! title, its words in the order they come, where its pictures stand, and the
//! links it holds. The character set a page declares and the compression a
//! server gives it are read here too, without a network, as reading them is
//! what makes a page readable at all.

use anyhow::{Context, Result};
use brotli_decompressor::Decompressor;
use encoding_rs::{BIG5, Encoding, GB18030, UTF_8, WINDOWS_1252};
use flate2::read::{DeflateDecoder, GzDecoder, ZlibDecoder};
use std::io::Read;

/// How much a page may weigh, once its compression is undone. What is
/// larger is not a page a recovery should hold.
const PAGE: usize = 8 << 20;

/// How many characters of a page have to be words before the page is taken
/// as one that holds its content: a page whose content a script draws
/// leaves little more than the frame it is drawn into.
const WORDS: usize = 200;

/// How far into a page its `<meta>` tags are read for their character set,
/// which is about as far as browsers look for one.
const META: usize = 1024;

/// What a page says, as the pages show it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// The address the page came from, which is where it was sent on to.
    pub url: String,
    pub title: String,
    /// What the page is made of, in the order it comes. A picture is kept as
    /// its address, made whole against the page, for the screen to fetch.
    pub blocks: Vec<Block>,
    pub links: Vec<Link>,
}

/// One thing a page is made of, in the order it comes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Text(String),
    /// A picture, by the address it is at.
    Picture(String),
}

/// A link the page holds: what it says, and where it goes, made whole
/// against the address of the page it was found on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub text: String,
    pub url: String,
}

impl Page {
    /// Whether the page came back with too few words to be a page: what a
    /// script draws leaves little else than the frame around it, and saying
    /// so is better than showing an empty page.
    pub fn scripted(&self) -> bool {
        let words: usize = self
            .blocks
            .iter()
            .filter_map(|block| match block {
                Block::Text(text) => Some(text),
                Block::Picture(_) => None,
            })
            .map(|text| text.chars().filter(|c| !c.is_whitespace()).count())
            .chain(
                self.links
                    .iter()
                    .map(|link| link.text.chars().filter(|c| !c.is_whitespace()).count()),
            )
            .sum();
        words < WORDS
    }
}

/// `url` with the scheme a person leaves out put back.
pub fn whole(url: &str) -> String {
    let trimmed = url.trim();
    match trimmed.split_once("://") {
        Some(_) => trimmed.to_string(),
        None => format!("https://{trimmed}"),
    }
}

/// `url` over plain HTTP, for an address typed without a scheme that was
/// answered by something which does not speak TLS; `None` when the address
/// names a scheme of its own, which is not guessed at.
pub fn plain(url: &str) -> Option<String> {
    let trimmed = url.trim();
    match trimmed.split_once("://") {
        Some(_) => None,
        None => Some(format!("http://{trimmed}")),
    }
}

/// Read `html`, which came from `url`, as a page.
pub fn read(url: &str, html: &str) -> Page {
    let base = match find_ci(html, "<base").and_then(|at| {
        let tail = &html[at..];
        let end = tail.find('>')?;
        attribute(&tail[..end], "href")
    }) {
        Some(href) => resolve(url, &href).unwrap_or_else(|| url.to_string()),
        None => url.to_string(),
    };
    let title = between_ci(html, "<title", "</title>")
        .map(|t| text_of(&t))
        .unwrap_or_default();
    Page {
        url: url.to_string(),
        title,
        blocks: blocks_of(&base, html),
        links: links_in(&base, html),
    }
}

/// The words of `body`, read in the character set it declares: the
/// `Content-Type` the server gave, else the document's own `<meta>`, else
/// UTF-8. A byte-order mark settles it first, as it does everywhere.
pub fn decode(body: &[u8], content_type: Option<&str>) -> String {
    if let Some((encoding, bom)) = Encoding::for_bom(body) {
        return encoding.decode(&body[bom..]).0.into_owned();
    }
    let encoding = content_type
        .and_then(header_charset)
        .or_else(|| meta_charset(body))
        .unwrap_or(UTF_8);
    encoding.decode(body).0.into_owned()
}

/// `body` with the compression `content_encoding` names undone.
pub fn decompressed(body: &[u8], content_encoding: Option<&str>) -> Result<Vec<u8>> {
    let encoding = content_encoding
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match encoding.as_str() {
        "" | "identity" => Ok(body.to_vec()),
        "gzip" | "x-gzip" => inflate(GzDecoder::new(body)),
        // The name says a zlib stream, though plenty of servers send the
        // bare one, so both are tried.
        "deflate" => match inflate(ZlibDecoder::new(body)) {
            Ok(out) => Ok(out),
            Err(_) => inflate(DeflateDecoder::new(body)),
        },
        "br" => inflate(Decompressor::new(body, 4096)),
        other => anyhow::bail!("the page is compressed as {other}, which a recovery cannot undo"),
    }
}

/// Everything `reader` gives, up to the size of a page.
fn inflate(mut reader: impl Read) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    reader
        .by_ref()
        .take(PAGE as u64 + 1)
        .read_to_end(&mut out)
        .context("unpack the page")?;
    anyhow::ensure!(
        out.len() <= PAGE,
        "the page unpacks to more than {PAGE} bytes"
    );
    Ok(out)
}

/// The encoding `label` names, or UTF-8 when it names one this recovery
/// does not read.
fn named(label: &str) -> &'static Encoding {
    let label = label.trim_start_matches(['"', '\'']);
    let label = label
        .split(|c: char| {
            c == '"'
                || c == '\''
                || c == ';'
                || c == ','
                || c == '/'
                || c == '>'
                || c.is_whitespace()
        })
        .next()
        .unwrap_or("");
    match label.to_ascii_lowercase().as_str() {
        // A page calling itself GBK often carries the four-byte sequences
        // of GB18030, which a GBK decoder refuses, so both are read as the
        // wider one.
        "gbk" | "x-gbk" | "gb2312" | "gb_2312-80" | "csgb2312" | "gb18030" | "chinese" => GB18030,
        "big5" | "big5-hkscs" | "cn-big5" | "csbig5" => BIG5,
        "iso-8859-1" | "latin1" | "us-ascii" | "ascii" | "windows-1252" | "cp1252" => WINDOWS_1252,
        // A document without a byte-order mark cannot be UTF-16, whatever
        // it calls itself.
        "utf-16" | "utf-16le" | "utf-16be" => UTF_8,
        _ => Encoding::for_label(label.as_bytes()).unwrap_or(UTF_8),
    }
}

/// The encoding a `Content-Type` header names.
fn header_charset(content_type: &str) -> Option<&'static Encoding> {
    let at = find_ci(content_type, "charset")?;
    let after = content_type[at + "charset".len()..].trim_start();
    let value = after.strip_prefix('=')?.trim_start();
    Some(named(value))
}

/// The encoding a page's own `<meta>` names, if one does.
fn meta_charset(body: &[u8]) -> Option<&'static Encoding> {
    let head = String::from_utf8_lossy(&body[..body.len().min(META)]);
    let mut rest: &str = &head;
    loop {
        let at = find_ci(rest, "<meta")?;
        let tail = &rest[at..];
        let end = tail.find('>')?;
        let tag = &tail[..end];
        if let Some(at) = find_ci(tag, "charset") {
            let after = tag[at + "charset".len()..].trim_start();
            if let Some(value) = after.strip_prefix('=') {
                return Some(named(value));
            }
        }
        rest = &tail[end + 1..];
    }
}

/// The blocks of `html`, in the order they come.
fn blocks_of(base: &str, html: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut rest = html;
    loop {
        match find_ci(rest, "<img") {
            Some(at) => {
                let text = text_of(&rest[..at]);
                if !text.is_empty() {
                    out.push(Block::Text(text));
                }
                let tail = &rest[at..];
                let end = tail.find('>').map_or(tail.len(), |i| i + 1);
                if let Some(src) = attribute(&tail[..end], "src")
                    && let Some(url) = resolve(base, &src)
                {
                    out.push(Block::Picture(url));
                }
                rest = &tail[end..];
            }
            None => {
                let text = text_of(rest);
                if !text.is_empty() {
                    out.push(Block::Text(text));
                }
                break;
            }
        }
    }
    out
}

/// The words of `html`, one line per block, with the scripts, the styles,
/// the templates and the title left out and the entities read back as
/// themselves.
fn text_of(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 2);
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(end) = tail.find('>') else { break };
        let tag = &tail[1..end];
        let closing = tag.starts_with('/');
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        rest = &tail[end + 1..];
        match name.as_str() {
            // Their contents are either not words or the page's title,
            // which the page shows of its own.
            "script" | "style" | "template" | "title" if !closing => {
                let end_tag = format!("</{name}");
                match find_ci(rest, &end_tag) {
                    Some(i) => {
                        rest = &rest[i..];
                        if let Some(j) = rest.find('>') {
                            rest = &rest[j + 1..];
                        }
                    }
                    None => rest = "",
                }
            }
            "br" | "p" | "div" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote"
            | "pre" | "section" | "article" | "header" | "footer" | "table" | "ul" | "ol" => {
                out.push('\n')
            }
            "li" => out.push_str("\n• "),
            "td" | "th" => out.push(' '),
            _ => {}
        }
    }
    out.push_str(rest);
    tidy(&unescape(&out))
}

/// The links `html` holds, each with its address made whole against `base`.
fn links_in(base: &str, html: &str) -> Vec<Link> {
    let mut links = Vec::new();
    let mut rest = html;
    while let Some(at) = anchor_at(rest) {
        let tail = &rest[at..];
        let Some(end) = tail.find('>') else { break };
        let open = &tail[..end];
        rest = &tail[end + 1..];
        let Some(href) = attribute(open, "href") else {
            continue;
        };
        let close = find_ci(rest, "</a>").unwrap_or(rest.len().min(400));
        let said = tidy(&text_of(&rest[..close])).replace('\n', " ");
        let said = said.trim();
        if said.is_empty() {
            continue;
        }
        let Some(url) = resolve(base, &href) else {
            continue;
        };
        links.push(Link {
            text: said.to_string(),
            url,
        });
        if links.len() >= 120 {
            break;
        }
    }
    links
}

/// Where the next link's opening tag starts in `html`.
fn anchor_at(html: &str) -> Option<usize> {
    let mut rest = html;
    let mut offset = 0;
    loop {
        let at = find_ci(rest, "<a")?;
        let after = rest[at + 2..].chars().next();
        if after.is_some_and(|c| c.is_whitespace() || c == '>') {
            return Some(offset + at);
        }
        offset += at + 2;
        rest = &rest[at + 2..];
    }
}

/// The value of the attribute named `name` in a tag's text, without its
/// quotes, or `None` when the tag does not carry it.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        let at = find_ci(rest, name)?;
        let before = rest[..at].chars().next_back();
        let after = rest[at + name.len()..].trim_start();
        if before.is_none_or(|c| c.is_whitespace() || c == '<')
            && let Some(value) = after.strip_prefix('=')
        {
            let value = value.trim_start();
            let (body, close) = match value.chars().next()? {
                quote @ ('"' | '\'') => {
                    let body = &value[1..];
                    (body, body.find(quote)?)
                }
                _ => {
                    let end = value
                        .find(|c: char| c.is_whitespace() || c == '>')
                        .unwrap_or(value.len());
                    (value, end)
                }
            };
            return Some(unescape(&body[..close]));
        }
        rest = &rest[at + name.len()..];
    }
}

/// `href` made whole against `base`, or `None` when it names nothing this
/// recovery can open: another scheme, or a place on the page itself.
pub fn resolve(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    // What a page's links can have and a recovery cannot use: another
    // scheme, a place on the page itself, or nothing at all.
    let href = href.split('#').next().unwrap_or("");
    if href.is_empty() {
        return None;
    }
    let (scheme, rest) = base.split_once("://")?;
    let lower = href.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(href.to_string());
    }
    if let Some(host) = href.strip_prefix("//") {
        return Some(format!("{scheme}://{host}"));
    }
    if let Some(colon) = href.find(':') {
        let name = &href[..colon];
        let scheme_like = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        if scheme_like {
            return None;
        }
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = (&rest[..end], &rest[end..]);
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let path = if path.is_empty() { "/" } else { path };
    if let Some(query) = href.strip_prefix('?') {
        return Some(format!("{scheme}://{host}{path}?{query}"));
    }
    let joined = match href.strip_prefix('/') {
        Some(root) => format!("/{root}"),
        None => {
            let folder = path.rfind('/').map_or("/", |at| &path[..=at]);
            format!("{folder}{href}")
        }
    };
    let (path, query) = match joined.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (joined.as_str(), None),
    };
    let mut url = format!("{scheme}://{host}{}", normalised(path));
    if let Some(query) = query {
        url.push('?');
        url.push_str(query);
    }
    Some(url)
}

/// A path with its `.` and `..` folded as a browser folds them.
fn normalised(path: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "." => {}
            ".." => {
                out.pop();
            }
            _ => out.push(part),
        }
    }
    let mut path = out.join("/");
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    path
}

/// Where `needle` first is in `haystack`, ignoring case.
fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    let (haystack, needle) = (haystack.as_bytes(), needle.as_bytes());
    if needle.len() > haystack.len() {
        return None;
    }
    (0..=haystack.len() - needle.len())
        .find(|&at| haystack[at..at + needle.len()].eq_ignore_ascii_case(needle))
}

/// What is between `open` and `close`, ignoring case.
fn between_ci(haystack: &str, open: &str, close: &str) -> Option<String> {
    let at = find_ci(haystack, open)?;
    let after = &haystack[at..];
    let start = after.find('>')? + 1;
    let body = &after[start..];
    let end = find_ci(body, close)?;
    Some(body[..end].to_string())
}

/// The five entities XML and HTML write, and the numbered ones, read back as
/// themselves.
fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        let (text, skip) = if after.starts_with("&quot;") {
            ("\"", 6)
        } else if after.starts_with("&apos;") {
            ("'", 6)
        } else if after.starts_with("&lt;") {
            ("<", 4)
        } else if after.starts_with("&gt;") {
            (">", 4)
        } else if after.starts_with("&amp;") {
            ("&", 5)
        } else if after.starts_with("&nbsp;") {
            (" ", 6)
        } else if let Some(end) = after.find(';').filter(|e| *e <= 10) {
            let number = &after[1..end];
            let digit = number.strip_prefix('#').map(|n| {
                n.strip_prefix('x')
                    .map(|h| u32::from_str_radix(h, 16))
                    .unwrap_or_else(|| n.parse())
            });
            match digit.and_then(|d| d.ok()).and_then(char::from_u32) {
                Some(c) => {
                    out.push(c);
                    rest = &after[end + 1..];
                    continue;
                }
                None => ("&", 1),
            }
        } else {
            ("&", 1)
        };
        out.push_str(text);
        rest = &after[skip..];
    }
    out.push_str(rest);
    out
}

/// The lines of `text`, trimmed, with the blank ones run together and the
/// ends taken off.
fn tidy(text: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() && out.last().is_none_or(|last| last.is_empty()) {
            continue;
        }
        out.push(line);
    }
    while out.last().is_some_and(|line| line.is_empty()) {
        out.pop();
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::{DeflateEncoder, GzEncoder, ZlibEncoder};
    use std::io::Write;

    fn gzipped(text: &str) -> Vec<u8> {
        let mut out = GzEncoder::new(Vec::new(), Compression::default());
        out.write_all(text.as_bytes()).unwrap();
        out.finish().unwrap()
    }

    fn zlibbed(text: &str) -> Vec<u8> {
        let mut out = ZlibEncoder::new(Vec::new(), Compression::default());
        out.write_all(text.as_bytes()).unwrap();
        out.finish().unwrap()
    }

    fn deflated(text: &str) -> Vec<u8> {
        let mut out = DeflateEncoder::new(Vec::new(), Compression::default());
        out.write_all(text.as_bytes()).unwrap();
        out.finish().unwrap()
    }

    fn links(base: &str, html: &str) -> Vec<(String, String)> {
        read(base, html)
            .links
            .into_iter()
            .map(|l| (l.text, l.url))
            .collect()
    }

    #[test]
    fn an_address_without_a_scheme_is_opened_over_https() {
        assert_eq!(whole("example.com/a"), "https://example.com/a");
        assert_eq!(whole("  http://example.com/a  "), "http://example.com/a");
        assert_eq!(whole("https://example.com/a"), "https://example.com/a");
    }

    #[test]
    fn an_address_typed_with_http_is_kept_over_plain_http() {
        assert_eq!(
            whole("http://192.168.186.187:8000/"),
            "http://192.168.186.187:8000/"
        );
        assert_eq!(
            whole("http://192.168.186.187:8000/page"),
            "http://192.168.186.187:8000/page"
        );
        assert_eq!(
            plain("192.168.186.187:8000/page").as_deref(),
            Some("http://192.168.186.187:8000/page")
        );
        assert_eq!(
            plain(" 192.168.186.187:8000/ ").as_deref(),
            Some("http://192.168.186.187:8000/")
        );
        assert_eq!(
            plain("http://192.168.186.187:8000/"),
            None,
            "an address that named its scheme is not guessed at"
        );
        assert_eq!(plain("https://example.com/a"), None);
    }

    #[test]
    fn a_relative_link_is_made_whole_against_its_page() {
        let base = "https://example.com/a/b/page.html";
        let made = |href: &str| resolve(base, href);
        assert_eq!(
            made("c.html").as_deref(),
            Some("https://example.com/a/b/c.html")
        );
        assert_eq!(
            made("../c.html").as_deref(),
            Some("https://example.com/a/c.html")
        );
        assert_eq!(
            made("../../c.html").as_deref(),
            Some("https://example.com/c.html")
        );
        assert_eq!(
            made("../../../c.html").as_deref(),
            Some("https://example.com/c.html"),
            "a path cannot go above the host"
        );
        assert_eq!(
            made("./c.html").as_deref(),
            Some("https://example.com/a/b/c.html")
        );
        assert_eq!(
            made("/c.html").as_deref(),
            Some("https://example.com/c.html")
        );
        assert_eq!(
            made("//cdn.example.com/c.html").as_deref(),
            Some("https://cdn.example.com/c.html")
        );
        assert_eq!(
            made("?q=1").as_deref(),
            Some("https://example.com/a/b/page.html?q=1")
        );
        assert_eq!(
            made("c.html?q=1#top").as_deref(),
            Some("https://example.com/a/b/c.html?q=1")
        );
        assert_eq!(
            made("https://other.example/c.html").as_deref(),
            Some("https://other.example/c.html")
        );
        assert_eq!(
            resolve("http://example.com:8080/a/", "b").as_deref(),
            Some("http://example.com:8080/a/b")
        );
        assert_eq!(
            resolve("https://example.com/a/b/", "../c").as_deref(),
            Some("https://example.com/a/c")
        );
    }

    #[test]
    fn a_link_to_somewhere_a_recovery_cannot_go_is_left_out() {
        let base = "https://example.com/a/";
        assert_eq!(resolve(base, "#top"), None);
        assert_eq!(resolve(base, ""), None);
        assert_eq!(resolve(base, "   "), None);
        assert_eq!(resolve(base, "mailto:a@b.example"), None);
        assert_eq!(resolve(base, "javascript:open()"), None);
        assert_eq!(resolve(base, "tel:+123"), None);
        assert_eq!(resolve(base, "data:text/plain,hi"), None);
    }

    #[test]
    fn the_pages_own_base_moves_the_links_it_holds() {
        assert_eq!(
            links(
                "https://example.com/a/b/page.html",
                r#"<base href="/c/"><a href="d.html">D</a>"#
            ),
            [("D".to_string(), "https://example.com/c/d.html".to_string())]
        );
        assert_eq!(
            links(
                "https://example.com/a/b/page.html",
                r#"<base href="https://cdn.example/x/"><a href="d">D</a>"#
            ),
            [("D".to_string(), "https://cdn.example/x/d".to_string())]
        );
        assert_eq!(
            links(
                "https://example.com/a/",
                r#"<a data-href="no" href="yes.html">Yes</a>"#
            ),
            [(
                "Yes".to_string(),
                "https://example.com/a/yes.html".to_string()
            )],
            "an attribute whose name ends in href is not one"
        );
    }

    #[test]
    fn words_and_pictures_keep_the_order_they_come_in() {
        let page = read(
            "https://example.com/a/b",
            r#"<h1>One</h1><img src="../p.png"><p>Two</p>"#,
        );
        assert_eq!(
            page.blocks,
            [
                Block::Text("One".to_string()),
                Block::Picture("https://example.com/p.png".to_string()),
                Block::Text("Two".to_string())
            ]
        );
        assert_eq!(page.title, "", "a page without a title says nothing of one");
    }

    #[test]
    fn the_character_set_comes_from_the_server_or_the_page() {
        // 中文 in GBK, and in Big5.
        let (gbk, big5) = ([0xd6, 0xd0, 0xce, 0xc4], [0xa4, 0xa4, 0xa4, 0xe5]);
        assert_eq!(decode(&gbk, Some("text/html; charset=gbk")), "中文");
        assert_eq!(
            decode(&gbk, Some("text/html; charset=\"GB2312\"")),
            "中文",
            "a quoted name, in any case"
        );
        assert_eq!(decode(&big5, Some("text/html; charset=big5")), "中文");
        assert_eq!(
            decode(b"caf\xe9", Some("text/html; charset=iso-8859-1")),
            "café"
        );
        assert_eq!(
            decode("中文".as_bytes(), None),
            "中文",
            "UTF-8 when nothing says otherwise"
        );
        assert_eq!(
            decode("中文".as_bytes(), Some("text/html; charset=nonsense")),
            "中文"
        );

        let mut page = b"<meta charset=gb2312>".to_vec();
        page.extend_from_slice(&gbk);
        assert!(
            decode(&page, None).contains("中文"),
            "the page's own meta names the set"
        );
        let mut self_closed = b"<meta charset=gb2312/>".to_vec();
        self_closed.extend_from_slice(&gbk);
        assert!(
            decode(&self_closed, None).contains("中文"),
            "an unquoted name at the tag's end"
        );
        let mut http_equiv =
            b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=big5\">".to_vec();
        http_equiv.extend_from_slice(&big5);
        assert!(decode(&http_equiv, None).contains("中文"));

        let mut meta_says_utf8 = b"<meta charset=utf-8>".to_vec();
        meta_says_utf8.extend_from_slice(&gbk);
        assert_eq!(
            decode(&meta_says_utf8, Some("text/html; charset=gbk")),
            "<meta charset=utf-8>中文",
            "what the server says wins over what the page says"
        );
    }

    #[test]
    fn a_byte_order_mark_settles_the_character_set_first() {
        let mut marked = b"\xef\xbb\xbf".to_vec();
        marked.extend_from_slice("中文".as_bytes());
        assert_eq!(decode(&marked, Some("text/html; charset=gbk")), "中文");
    }

    #[test]
    fn a_page_that_draws_itself_is_known_by_how_few_words_it_has() {
        let drawn = read(
            "https://example.com/",
            r#"<html><body><div id="app"></div><script>draw()</script><footer>© Example</footer></body></html>"#,
        );
        assert!(
            drawn.scripted(),
            "the footer is all a script-drawn page leaves"
        );
        let wordy = read(
            "https://example.com/",
            &format!("<p>{}</p>", "word ".repeat(100)),
        );
        assert!(!wordy.scripted(), "a page of words is a page");
        let linked = read(
            "https://example.com/",
            r#"<a href="/a">A</a><a href="/b">B</a>"#,
        );
        assert!(linked.scripted(), "a couple of links are no page either");
        let directory: String = (0..100)
            .map(|k| format!(r#"<a href="/{k}">Entry {k}</a>"#))
            .collect();
        assert!(
            !read("https://example.com/", &directory).scripted(),
            "a page of links is a page"
        );
    }

    #[test]
    fn compression_is_undone() {
        let text = "a page with 中文 in it";
        assert_eq!(
            decompressed(&gzipped(text), Some("gzip")).unwrap(),
            text.as_bytes()
        );
        assert_eq!(
            decompressed(&gzipped(text), Some("x-gzip")).unwrap(),
            text.as_bytes()
        );
        assert_eq!(
            decompressed(&zlibbed(text), Some("deflate")).unwrap(),
            text.as_bytes()
        );
        assert_eq!(
            decompressed(&deflated(text), Some("deflate")).unwrap(),
            text.as_bytes(),
            "the bare stream some servers send"
        );
        let hello = [0x0b, 0x02, 0x80, b'h', b'e', b'l', b'l', b'o', 0x03];
        assert_eq!(decompressed(&hello, Some("br")).unwrap(), b"hello");
        assert_eq!(decompressed(b"plain", None).unwrap(), b"plain");
        assert_eq!(decompressed(b"plain", Some("identity")).unwrap(), b"plain");
        assert!(decompressed(b"junk", Some("compress")).is_err());
    }
}
