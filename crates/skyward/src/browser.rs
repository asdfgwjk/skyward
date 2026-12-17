//! A page of the web, fetched and drawn as text and pictures.
//!
//! A recovery has no browser engine and no framework to put one on, so what
//! this shows is what a page is made of rather than how it was styled: its
//! title, its words in the order they come, its pictures scaled to the width
//! a page gives them, and the links it holds. That is enough to read a
//! release note, follow a download page, or look at what a page is showing.
//!
//! What the page says is read in `skyward-web`, away from a network, and
//! only fetched here; the fetching happens on a thread of its own, so that a
//! page slow to answer does not hold the screen.

use anyhow::{Context, Result};
use skyward_net::http::Servers;
use skyward_sys::worker::{self, Teller};
use skyward_web as web;
use std::os::fd::RawFd;
use ureq::ResponseExt;

/// The widest a picture is kept, in pixels: a page gives it the width of the
/// screen, and a picture kept wider costs memory the pages need.
const IMAGE_WIDTH: u32 = 720;
/// How many pictures one page shows. A page with more is read for its words
/// and its first few pictures.
const IMAGES: usize = 6;
/// What one picture may weigh before it is not fetched.
const IMAGE_BYTES: usize = 4 << 20;
/// What one page may weigh before it is not read.
const PAGE_BYTES: usize = 8 << 20;

/// What a page is made of, in the order it comes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Text(String),
    Image(Image),
}

/// A picture, scaled to [`IMAGE_WIDTH`] and kept as straight-alpha RGBA8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// What a page says, as the pages show it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub url: String,
    pub title: String,
    pub blocks: Vec<Block>,
    pub links: Vec<Link>,
    /// Too little of the page came as words to be read: its content is
    /// drawn by scripts, which a recovery cannot run.
    pub scripted: bool,
}

/// A link the page holds: what it says, and where it goes, made whole
/// against the address of the page it was found on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub text: String,
    pub url: String,
}

/// What the screen asks of the browser.
pub enum Command {
    Fetch(String),
}

/// What the thread tells the screen.
pub enum Report {
    /// The page, or why it did not come.
    Loaded(Box<Result<Page, Failure>>),
}

/// Why a page did not come.
#[derive(Debug)]
pub enum Failure {
    /// The address did not answer over HTTPS: the host may speak plain HTTP,
    /// or may not be that kind of server.
    Https,
    /// The page did not come for any other reason, in the words it came with.
    Said(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Https => f.write_str("the address did not answer over HTTPS"),
            Failure::Said(why) => f.write_str(why),
        }
    }
}

pub struct Worker {
    inbox: Teller<Command>,
    worker: worker::Worker<Report>,
}

impl Worker {
    pub fn start(servers: Servers) -> Result<Worker> {
        let (inbox, asked) = worker::telling().context("make the browser thread's inbox")?;
        let agent = skyward_net::http::agent(servers);
        let worker = worker::Worker::start("browser", move |tell| {
            loop {
                let mut fds = [libc::pollfd {
                    fd: asked.fd(),
                    events: libc::POLLIN,
                    revents: 0,
                }];
                if unsafe { libc::poll(fds.as_mut_ptr(), 1, -1) } < 0 {
                    let e = std::io::Error::last_os_error();
                    if e.kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    return;
                }
                for command in asked.take() {
                    match command {
                        Command::Fetch(url) => {
                            tell.tell(Report::Loaded(Box::new(open(&agent, &url))));
                        }
                    }
                }
            }
        })?;
        Ok(Worker { inbox, worker })
    }

    pub fn send(&self, command: Command) {
        self.inbox.tell(command);
    }

    pub fn told(&self) -> Vec<Report> {
        self.worker.events()
    }

    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }
}

/// Open `url` and read it, fetching the pictures the page lays out.
fn open(agent: &ureq::Agent, url: &str) -> Result<Page, Failure> {
    let (landed, content_type, body) = reply(agent, url)?;
    let html = web::decode(&body, content_type.as_deref());
    let page = web::read(&landed, &html);
    let scripted = page.scripted();
    let mut blocks = Vec::new();
    let mut shown = 0;
    for block in page.blocks {
        match block {
            web::Block::Text(text) => blocks.push(Block::Text(text)),
            // A picture that does not come is left out rather than said to
            // be missing: a page is read for what it shows.
            web::Block::Picture(at) if shown < IMAGES => {
                if let Ok(image) = picture(agent, &at) {
                    shown += 1;
                    blocks.push(Block::Image(image));
                }
            }
            web::Block::Picture(_) => {}
        }
    }
    Ok(Page {
        url: page.url,
        title: page.title,
        scripted,
        blocks,
        links: page
            .links
            .into_iter()
            .map(|l| Link {
                text: l.text,
                url: l.url,
            })
            .collect(),
    })
}

/// What `url` answers with: the address it came from once any sending on is
/// done, the `Content-Type` it gave, and its body, uncompressed. An address
/// typed without a scheme is asked over HTTPS first, and once more over plain
/// HTTP when something that does not speak TLS answers it.
fn reply(agent: &ureq::Agent, url: &str) -> Result<(String, Option<String>, Vec<u8>), Failure> {
    match fetch(agent, &web::whole(url)) {
        Ok(answer) => Ok(answer),
        // A server that speaks plain HTTP answers a ClientHello in its own
        // words: the address is asked once more over HTTP.
        Err(why) if plaintext(&why) => match web::plain(url) {
            Some(plain) => fetch(agent, &plain).map_err(|_| Failure::Https),
            None => Err(Failure::Https),
        },
        Err(why) => Err(Failure::Said(format!("{why:#}"))),
    }
}

/// What `url`, which names its scheme, answers with.
fn fetch(agent: &ureq::Agent, url: &str) -> Result<(String, Option<String>, Vec<u8>)> {
    let mut response = agent
        .get(url)
        .header("User-Agent", "Skyward")
        .header("Accept-Encoding", "gzip, deflate, br")
        .call()
        .with_context(|| format!("open {url}"))?;
    let status = response.status();
    anyhow::ensure!(status.is_success(), "{url} answered {status}");
    let landed = response.get_uri().to_string();
    let content_type = field(&response, "content-type");
    let encoding = field(&response, "content-encoding");
    let raw = response
        .body_mut()
        .with_config()
        .limit(PAGE_BYTES as u64)
        .read_to_vec()
        .with_context(|| format!("read {url}"))?;
    let body =
        web::decompressed(&raw, encoding.as_deref()).with_context(|| format!("unpack {url}"))?;
    Ok((landed, content_type, body))
}

/// Whether `why` is what something that does not speak TLS answers a
/// ClientHello: rustls calls the message corrupt, and an end that closes
/// before its handshake leaves an unexpected end of file.
fn plaintext(why: &anyhow::Error) -> bool {
    let said = format!("{why:#}");
    [
        "InvalidContentType",
        "InvalidMessage",
        "received corrupt message",
        "Peer disconnected",
        "unexpected end of file",
    ]
    .iter()
    .any(|what| said.contains(what))
}

/// What the response says under `name`, if it says anything.
fn field(response: &ureq::http::Response<ureq::Body>, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

/// The picture at `url`, scaled to the width a page gives it.
fn picture(agent: &ureq::Agent, url: &str) -> Result<Image> {
    let (_, _, bytes) = reply(agent, url).map_err(|why| anyhow::anyhow!("{why}"))?;
    anyhow::ensure!(
        bytes.len() <= IMAGE_BYTES,
        "{url} weighs {} bytes",
        bytes.len()
    );
    let (w, h, rgba) = decode(&bytes).with_context(|| format!("decode {url}"))?;
    let (tw, th) = fit(w, h, IMAGE_WIDTH);
    Ok(Image {
        w: tw,
        h: th,
        rgba: skyward_ui::canvas::scaled(&rgba, w, h, tw, th),
    })
}

/// `w` × `h` brought within `widest` across, its height kept in step.
fn fit(w: u32, h: u32, widest: u32) -> (u32, u32) {
    if w <= widest || w == 0 {
        return (w.max(1), h.max(1));
    }
    let height = (h as u64 * widest as u64 / w as u64).max(1) as u32;
    (widest, height)
}

/// The pixels of `bytes`, which are a PNG or a JPEG, as straight-alpha
/// RGBA8.
fn decode(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return decode_png(bytes);
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        return decode_jpeg(bytes);
    }
    anyhow::bail!("not a picture a recovery can draw")
}

fn decode_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info()?;
    // The palette and what of it is transparent live on the file's own
    // information, which the frame's output does not carry.
    let palette = reader.info().palette.clone();
    let trns = reader.info().trns.clone();
    let depth = reader.info().bit_depth;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf)?;
    let (w, h) = (info.width, info.height);
    let pixels = (w as usize) * (h as usize);
    let mut rgba = vec![0u8; pixels * 4];
    match info.color_type {
        png::ColorType::Rgba => rgba.copy_from_slice(&buf[..pixels * 4]),
        png::ColorType::Rgb => {
            for (to, from) in rgba.chunks_exact_mut(4).zip(buf.chunks_exact(3)) {
                to[..3].copy_from_slice(from);
                to[3] = 255;
            }
        }
        png::ColorType::Grayscale => {
            for (to, from) in rgba.chunks_exact_mut(4).zip(buf.iter()) {
                to[..3].fill(*from);
                to[3] = 255;
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for (to, from) in rgba.chunks_exact_mut(4).zip(buf.chunks_exact(2)) {
                to[..3].fill(from[0]);
                to[3] = from[1];
            }
        }
        png::ColorType::Indexed => {
            anyhow::ensure!(
                depth == png::BitDepth::Eight,
                "an indexed picture of {depth:?} is not drawn"
            );
            let palette = palette.context("an indexed picture without its palette")?;
            for (k, to) in rgba.chunks_exact_mut(4).enumerate() {
                let at = buf[k] as usize * 3;
                to[..3].copy_from_slice(&palette[at..at + 3]);
                to[3] = trns
                    .as_ref()
                    .and_then(|a| a.get(buf[k] as usize).copied())
                    .unwrap_or(255);
            }
        }
    }
    Ok((w, h, rgba))
}

fn decode_jpeg(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let mut decoder = jpeg_decoder::Decoder::new(std::io::Cursor::new(bytes));
    let pixels = decoder.decode()?;
    let info = decoder.info().context("a JPEG without its size")?;
    let (w, h) = (info.width as u32, info.height as u32);
    let count = (w as usize) * (h as usize);
    let mut rgba = vec![255u8; count * 4];
    match pixels.len() {
        // Three a pixel, or one.
        n if n == count * 3 => {
            for (to, from) in rgba.chunks_exact_mut(4).zip(pixels.chunks_exact(3)) {
                to[..3].copy_from_slice(from);
            }
        }
        n if n == count => {
            for (to, from) in rgba.chunks_exact_mut(4).zip(pixels.iter()) {
                to[..3].fill(*from);
            }
        }
        n => anyhow::bail!("a JPEG of {n} bytes is not {w} × {h} of them"),
    }
    Ok((w, h, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plaintext_answer_to_a_handshake_is_told_from_another_failure() {
        let said = |why: &str| plaintext(&anyhow::anyhow!("{why}"));
        assert!(said(
            "open https://192.168.186.187:8000: io: received corrupt message of type InvalidContentType"
        ));
        assert!(
            said("io: received corrupt message of type InvalidMessage"),
            "any message rustls calls corrupt"
        );
        assert!(said("io: unexpected end of file"), "a handshake cut short");
        assert!(
            said("io: Peer disconnected"),
            "an end that closes without answering"
        );
        assert!(!said("open https://example.com: io: Connection refused"));
        assert!(!said("https://example.com answered 404 Not Found"));
    }
}
