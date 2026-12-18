//! Skyward's own releases on GitHub: which is the newest, and the build in
//! it for one phone, as the release workflow names each phone's.

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;

/// The repository Skyward asks for its newest release where the device's
/// configuration names none: this port's own, not upstream's, whose zips are
/// for other phones.
pub const DEFAULT_REPO: &str = "asdfgwjk/skyward";

/// Where GitHub answers which release of Skyward is the newest, in the
/// repository `repo` names as `owner/repo`.
pub fn latest(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases/latest")
}

/// The version of GitHub's API the answer is read as.
const API_VERSION: &str = "2022-11-28";

/// The newest release, as the build of Skyward that asked sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newest {
    /// Its version, such as 0.1.4 or 0.6.2-r25.
    pub version: String,
    /// It is newer than the build that asked.
    pub newer: bool,
    /// Its build for the phone; none when it has none.
    pub build: Option<Build>,
}

/// A phone's build in a release, which is Skyward's image for the phone,
/// either zipped or as the raw partition image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Build {
    /// The file's own name, such as
    /// skyward-v0.1.4-ishtar-OS3.0.308.0.WMACNXM.zip or
    /// skyward-0.6.2-ossi-ace6-theme-home-r25.img.
    pub name: String,
    /// Where GitHub's API hands it out, which [`locate`] asks for where the
    /// file itself is.
    pub url: String,
    /// The release's own link to it on github.com.
    pub link: String,
    pub size: u64,
    /// Its SHA-256 as GitHub gives it, in hex.
    pub sha256: String,
}

/// Mirror prefixes that hand a github.com file over themselves. A build is a
/// release asset, so these pass the whole link through; a mirror that
/// cannot reach it is passed over by the download when it is too slow.
///
/// 2026-12-02 实测（同一时段，256 KB / 3 秒）：直连 github.com 0 字节、
/// ghfast.top 满额、cdn.crashmc.com 195 KB，其余多数 0。gh-proxy.com 与
/// ghproxy.net 长期为 0 已换掉；ghproxy.cn 与 gh-proxy.net 当天有量补进来。
/// 这类站在不同时段活的不一样，所以留八个做多样性，靠下载中测速挑快的。
const MIRRORS: [&str; 8] = [
    "https://ghfast.top/",
    "https://cdn.crashmc.com/",
    "https://ghproxy.cn/",
    "https://gh-proxy.net/",
    "https://gh.llkk.cc/",
    "https://gh.zwy.one/",
    "https://github.moeyy.xyz/",
    "https://ghproxy.homeboyc.cn/",
];

impl Build {
    /// Where to download the build from, in the order to try: the file's own
    /// short-lived address, where GitHub's API gave one, then the release's
    /// link on github.com, which some networks do not reach, and then the
    /// same link handed over by the mirrors.
    pub fn sources(&self, located: Option<String>) -> Vec<String> {
        located
            .into_iter()
            .chain([self.link.clone()])
            .chain(MIRRORS.iter().map(|m| format!("{m}{}", self.link)))
            .collect()
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    url: String,
    name: String,
    size: u64,
    /// The digest GitHub took of the file as it was uploaded, such as
    /// `sha256:` and the SHA-256 in hex.
    digest: Option<String>,
    browser_download_url: String,
}

/// Why GitHub turned a question down, as it says.
#[derive(Deserialize)]
struct Message {
    message: String,
}

/// A version written in a tag, such as `0.1.4` in `v0.1.4` or in
/// `theme-home-0.6.2-r25-popup-control`.
fn version_in_tag(tag: &str) -> Option<&str> {
    let b = tag.as_bytes();
    for start in 0..b.len() {
        if !b[start].is_ascii_digit() || (start > 0 && b[start - 1].is_ascii_digit()) {
            continue;
        }
        let mut at = start;
        let mut parts = 0;
        while parts < 3 {
            let from = at;
            while at < b.len() && b[at].is_ascii_digit() {
                at += 1;
            }
            if at == from {
                break;
            }
            parts += 1;
            if parts < 3 {
                if at < b.len() && b[at] == b'.' {
                    at += 1;
                } else {
                    break;
                }
            }
        }
        if parts == 3 {
            return Some(&tag[start..at]);
        }
    }
    None
}

/// The `rNN` build revision a port's release tag carries, such as 25 in
/// `theme-home-0.6.2-r25-popup-control`.
fn revision_in_tag(tag: &str) -> Option<u64> {
    tag.split(|c: char| !c.is_ascii_alphanumeric()).find_map(|part| {
        let digits = part.strip_prefix('r')?;
        (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.parse().ok()).flatten()
    })
}

/// Whether an asset's name names `codename` as a whole word, so that
/// `ish` is not taken for `ishtar`.
fn names_phone(name: &str, codename: &str) -> bool {
    name.split(|c: char| !c.is_ascii_alphanumeric()).any(|part| part.eq_ignore_ascii_case(codename))
}

/// The newest release that `answer`, GitHub's answer at [`latest`], tells
/// of, and its build for the phone `codename` names, as the build of version
/// `running` sees it.
pub fn newest(answer: &str, codename: &str, running: &str) -> Result<Newest> {
    newest_with(answer, codename, running, None, None)
}

/// As [`newest`], with the build number this image carries and, for the
/// production check, the repository the release is expected to come from.
fn newest_with(answer: &str, codename: &str, running: &str, installed: Option<u64>, repo: Option<&str>) -> Result<Newest> {
    let release: Release = serde_json::from_str(answer).context("read GitHub's answer")?;
    let tag = release.tag_name;
    let text = version_in_tag(&tag).with_context(|| format!("the newest release is tagged {tag}, which has no version"))?;
    let newest = semver::Version::parse(text).with_context(|| format!("the newest release is tagged {tag}"))?;
    let this = semver::Version::parse(running).with_context(|| format!("this build's version is {running}"))?;
    let revision = revision_in_tag(&tag);
    // A port's tag carries the phone's name after the version, as
    // `v0.3.2-ossi`, which is not a prerelease of 0.3.2. Such tags are read
    // as their release version. A port's `theme-home-…-rNN-…` tag names a
    // build of the same version: its revision is compared with the revision
    // of the tag this build was made from.
    let (newer, version) = match revision {
        Some(revision) => {
            let current = semver::Version::new(this.major, this.minor, this.patch);
            let newer = newest > current || (newest == current && installed.is_some_and(|made| revision > made));
            (newer, format!("{newest}-r{revision}"))
        }
        None => (newest > this, newest.to_string()),
    };
    // A release can hold each phone's build as a zip or as the raw image.
    // Upstream names the zips with the codename and the tag either way about;
    // this port names the raw image with the version, the codename and its
    // own tag, as skyward-0.6.2-ossi-ace6-theme-home-r25.img. A zip is
    // preferred where both are there.
    let zips: Vec<&Asset> = release
        .assets
        .iter()
        .filter(|a| {
            let name = a.name.to_ascii_lowercase();
            name.starts_with("skyward-") && name.ends_with(".zip") && names_phone(&a.name, codename)
        })
        .collect();
    let images: Vec<&Asset> = release
        .assets
        .iter()
        .filter(|a| {
            let name = a.name.to_ascii_lowercase();
            name.starts_with("skyward-") && name.ends_with(".img") && names_phone(&a.name, codename)
        })
        .collect();
    let (kind, candidates) = if zips.is_empty() { ("image", images) } else { ("zip", zips) };
    ensure!(candidates.len() <= 1, "release {tag} has {} Skyward {kind}s for {codename}", candidates.len());
    let build = match candidates.first().copied() {
        None => None,
        Some(a) => {
            if let Some(repo) = repo {
                let api = format!("https://api.github.com/repos/{repo}/releases/assets/");
                ensure!(
                    a.url.strip_prefix(&api).is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())),
                    "GitHub gives {} the asset address {}, not one from {repo}",
                    a.name,
                    a.url
                );
                let link = format!("https://github.com/{repo}/releases/download/{tag}/{}", a.name);
                ensure!(a.browser_download_url == link, "GitHub gives {} the link {}, not one under {tag}", a.name, a.browser_download_url);
            }
            ensure!(a.size > 0 && a.size <= 512 * 1024 * 1024, "GitHub gives {} the size {}", a.name, a.size);
            let sha256 = a.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).with_context(|| format!("GitHub gives no SHA-256 of {}", a.name))?;
            ensure!(sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()), "GitHub gives {} the SHA-256 {sha256}", a.name);
            Some(Build {
                sha256: sha256.to_lowercase(),
                name: a.name.clone(),
                url: a.url.clone(),
                link: a.browser_download_url.clone(),
                size: a.size,
            })
        }
    };
    Ok(Newest { version, newer, build })
}

/// Ask GitHub for Skyward's newest release, and its build for the phone
/// `codename` names, as the build of version `running` with build number
/// `installed` sees it.
pub fn ask(agent: &ureq::Agent, repo: &str, codename: &str, running: &str, installed: Option<u64>) -> Result<Newest> {
    let url = latest(repo);
    let mut response = agent
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", API_VERSION)
        .header("User-Agent", format!("Skyward/{running}"))
        .call()
        .with_context(|| format!("ask {url}"))?;
    let status = response.status();
    let body = response.body_mut().read_to_string().with_context(|| format!("read the answer of {url}"))?;
    if !status.is_success() {
        bail!(refusal(status, &body));
    }
    newest_with(&body, codename, running, installed, Some(repo))
}

/// Where the file a build's `url` hands out is now, as GitHub's API sends
/// the build of version `running` that asks for it on: a short-lived
/// address of the file itself, away from github.com.
pub fn locate(agent: &ureq::Agent, url: &str, running: &str) -> Result<String> {
    let mut response = agent
        .get(url)
        .header("Accept", "application/octet-stream")
        .header("X-GitHub-Api-Version", API_VERSION)
        .header("User-Agent", format!("Skyward/{running}"))
        .config()
        .max_redirects(0)
        .build()
        .call()
        .with_context(|| format!("ask {url}"))?;
    let status = response.status();
    if status.is_redirection() {
        let location = response.headers().get(ureq::http::header::LOCATION).with_context(|| format!("GitHub answered {status}, and names no address"))?;
        return Ok(location.to_str().context("GitHub names an address that is not text")?.to_string());
    }
    ensure!(!status.is_success(), "GitHub sends the file itself in its answer, at no address of its own");
    let body = response.body_mut().read_to_string().with_context(|| format!("read the answer of {url}"))?;
    bail!(refusal(status, &body))
}

/// Why GitHub turned a question down, as it says, as when too many questions
/// came from the address that asked.
fn refusal(status: ureq::http::StatusCode, body: &str) -> String {
    match serde_json::from_str::<Message>(body) {
        Ok(m) => format!("GitHub answered {status}: {}", m.message),
        Err(_) => format!("GitHub answered {status}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What GitHub answered of the newest release on 2026-11-07, with the
    /// parts that do not matter here left out.
    const ANSWERED_013: &str = r#"{"url":"https://api.github.com/repos/kirklin/skyward/releases/437365758","tag_name":"v0.1.3","name":"v0.1.3","draft":false,"prerelease":false,"assets":[{"url":"https://api.github.com/repos/kirklin/skyward/releases/assets/719751468","id":719751468,"name":"SHA256SUMS","label":"","content_type":"application/octet-stream","state":"uploaded","size":2337,"digest":"sha256:052f9ca757baeb2eac78c8e546bcc54178f6bb9bf9e5bde53fa81b3f48448957","browser_download_url":"https://github.com/kirklin/skyward/releases/download/v0.1.3/SHA256SUMS"},{"url":"https://api.github.com/repos/kirklin/skyward/releases/assets/719751598","id":719751598,"name":"skyward-v0.1.3-ishtar-OS3.0.308.0.WMACNXM.zip","label":"Xiaomi 13 Ultra (ishtar)","content_type":"application/zip","state":"uploaded","size":42739608,"digest":"sha256:62b66f7d13a0eb6c9af3359b5ec6f9c223fd9a86b1f8abab3e9d2646cb2ce534","browser_download_url":"https://github.com/kirklin/skyward/releases/download/v0.1.3/skyward-v0.1.3-ishtar-OS3.0.308.0.WMACNXM.zip"},{"url":"https://api.github.com/repos/kirklin/skyward/releases/assets/719751747","id":719751747,"name":"skyward-v0.1.3-nezha-OS4.0.4.0.XPACNXM.zip","label":"Xiaomi 17 Ultra (nezha)","content_type":"application/zip","state":"uploaded","size":43145196,"digest":"sha256:9f6165079529418d8f6635beddfdd9abf9a70c89d69eb467a9922b0db69bfaf1","browser_download_url":"https://github.com/kirklin/skyward/releases/download/v0.1.3/skyward-v0.1.3-nezha-OS4.0.4.0.XPACNXM.zip"}]}"#;

    #[test]
    fn the_default_release_repository_is_the_ports_own() {
        assert_eq!(latest(DEFAULT_REPO), "https://api.github.com/repos/asdfgwjk/skyward/releases/latest");
    }

    /// The port's own release: a `theme-home-...-rNN-...` tag and a raw image
    /// for the phone beside its checksum and patch.
    const ANSWERED_PORT: &str = r#"{"tag_name":"theme-home-0.6.2-r25-popup-control","assets":[{"url":"https://api.github.com/repos/asdfgwjk/skyward/releases/assets/900961543","name":"skyward-0.6.2-ossi-ace6-theme-home-r25.img","size":104857600,"digest":"sha256:4ca0446c71b89a03bc3ae34f7bbe0a950806ead8cce56072f4e913b5ecc4f857","browser_download_url":"https://github.com/asdfgwjk/skyward/releases/download/theme-home-0.6.2-r25-popup-control/skyward-0.6.2-ossi-ace6-theme-home-r25.img"},{"url":"https://api.github.com/repos/asdfgwjk/skyward/releases/assets/900961544","name":"skyward-0.6.2-ossi-ace6-theme-home-r25.img.sha256","size":123,"digest":"sha256:02410438b4445988a5ee8cbbb1dfd4d8ec245dea425e7c78aa23fcbcdf7c88d8","browser_download_url":"https://github.com/asdfgwjk/skyward/releases/download/theme-home-0.6.2-r25-popup-control/skyward-0.6.2-ossi-ace6-theme-home-r25.img.sha256"},{"url":"https://api.github.com/repos/asdfgwjk/skyward/releases/assets/900961545","name":"skyward-0.6.2-ossi.patch","size":3319278,"digest":"sha256:0c5657f0c2b9927070863ff7f2159db22dee5f174d10843a233ac3be8d3fec20","browser_download_url":"https://github.com/asdfgwjk/skyward/releases/download/theme-home-0.6.2-r25-popup-control/skyward-0.6.2-ossi.patch"}]}"#;

    #[test]
    fn a_ports_tag_offers_its_raw_image_and_orders_its_revisions() {
        let n = newest_with(ANSWERED_PORT, "ossi", "0.6.2-ossi", Some(27), Some("asdfgwjk/skyward")).unwrap();
        assert_eq!(n.version, "0.6.2-r25");
        assert!(!n.newer, "r25 is older than the build's r27");
        let build = n.build.expect("the raw image is offered");
        assert_eq!(build.name, "skyward-0.6.2-ossi-ace6-theme-home-r25.img");
        assert_eq!(build.sha256, "4ca0446c71b89a03bc3ae34f7bbe0a950806ead8cce56072f4e913b5ecc4f857");
        assert_eq!(build.size, 104857600);
        assert_eq!(build.link, "https://github.com/asdfgwjk/skyward/releases/download/theme-home-0.6.2-r25-popup-control/skyward-0.6.2-ossi-ace6-theme-home-r25.img");
        assert!(newest_with(ANSWERED_PORT, "ossi", "0.6.2-ossi", Some(24), Some("asdfgwjk/skyward")).unwrap().newer, "r25 follows r24");
        assert!(!newest_with(ANSWERED_PORT, "ossi", "0.6.2-ossi", Some(25), Some("asdfgwjk/skyward")).unwrap().newer, "the release this build is");
        assert!(!newest_with(ANSWERED_PORT, "ossi", "0.6.2-ossi", None, Some("asdfgwjk/skyward")).unwrap().newer, "a build without a build number is not known to be older");
        assert_eq!(newest_with(ANSWERED_PORT, "ishtar", "0.6.2-ossi", Some(27), Some("asdfgwjk/skyward")).unwrap().build, None, "the image is for ossi only");
        assert!(newest_with(ANSWERED_PORT, "ossi", "0.6.2-ossi", Some(27), Some("other/skyward")).is_err(), "an asset from another repository is refused");
    }

    #[test]
    fn a_newer_version_outranks_a_lower_revision() {
        let next = ANSWERED_PORT.replace("theme-home-0.6.2-r25-popup-control", "theme-home-0.6.3-r1-next");
        let n = newest_with(&next, "ossi", "0.6.2-ossi", Some(27), Some("asdfgwjk/skyward")).unwrap();
        assert_eq!(n.version, "0.6.3-r1");
        assert!(n.newer, "a newer version is newer than every build of the old one");
    }

    #[test]
    fn the_version_and_revision_are_read_from_the_tag() {
        assert_eq!(version_in_tag("theme-home-0.6.2-r25-popup-control"), Some("0.6.2"));
        assert_eq!(version_in_tag("v0.1.4"), Some("0.1.4"));
        assert_eq!(version_in_tag("nightly"), None);
        assert_eq!(revision_in_tag("theme-home-0.6.2-r25-popup-control"), Some(25));
        assert_eq!(revision_in_tag("v0.3.2-ossi"), None);
        assert_eq!(revision_in_tag("theme-home-0.6.2-r0-rc1"), Some(0));
    }

    #[test]
    fn the_newest_release_gives_the_zip_for_the_phone() {
        let n = newest(ANSWERED_013, "ishtar", "0.1.2").unwrap();
        assert_eq!(n.version, "0.1.3");
        assert!(n.newer);
        assert_eq!(
            n.build,
            Some(Build {
                name: "skyward-v0.1.3-ishtar-OS3.0.308.0.WMACNXM.zip".into(),
                url: "https://api.github.com/repos/kirklin/skyward/releases/assets/719751598".into(),
                link: "https://github.com/kirklin/skyward/releases/download/v0.1.3/skyward-v0.1.3-ishtar-OS3.0.308.0.WMACNXM.zip".into(),
                size: 42739608,
                sha256: "62b66f7d13a0eb6c9af3359b5ec6f9c223fd9a86b1f8abab3e9d2646cb2ce534".into(),
            })
        );
        assert_eq!(newest(ANSWERED_013, "nezha", "0.1.2").unwrap().build.unwrap().size, 43145196);
    }

    #[test]
    fn a_zip_is_downloaded_from_where_github_sends_it_then_from_its_link() {
        let build = newest(ANSWERED_013, "ishtar", "0.1.2").unwrap().build.unwrap();
        let link = "https://github.com/kirklin/skyward/releases/download/v0.1.3/skyward-v0.1.3-ishtar-OS3.0.308.0.WMACNXM.zip";
        let sources = build.sources(Some("https://release-assets.githubusercontent.com/a?sig=1".into()));
        assert_eq!(sources[0], "https://release-assets.githubusercontent.com/a?sig=1");
        assert_eq!(sources[1], link);
        assert_eq!(sources.len(), 2 + MIRRORS.len(), "the mirrors hand the link over after it");
        assert_eq!(sources[2], format!("{}{link}", MIRRORS[0]));
        assert_eq!(build.sources(None)[0], link, "where GitHub's API gave no address");
    }

    /// A server on this computer that answers one request with `answer`,
    /// and gives the request it had.
    fn server(answer: String) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/repos/kirklin/skyward/releases/assets/719751598", listener.local_addr().unwrap());
        let held = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0u8; 512];
            while !request.ends_with(b"\r\n\r\n") {
                let n = s.read(&mut chunk).unwrap();
                request.extend_from_slice(&chunk[..n]);
            }
            s.write_all(answer.as_bytes()).unwrap();
            String::from_utf8(request).unwrap()
        });
        (url, held)
    }

    #[test]
    fn github_s_api_sends_a_zip_on_to_where_the_file_is() {
        let agent = crate::http::agent(Default::default());
        let sent_on = "HTTP/1.1 302 Found\r\nLocation: https://release-assets.githubusercontent.com/a?sig=1\r\nContent-Length: 0\r\n\r\n";
        let (url, held) = server(sent_on.into());
        assert_eq!(locate(&agent, &url, "0.1.2").unwrap(), "https://release-assets.githubusercontent.com/a?sig=1", "the address, not followed");
        let request = held.join().unwrap().to_lowercase();
        assert!(request.contains("accept: application/octet-stream\r\n"), "asked for the file itself: {request}");
        assert!(request.contains("user-agent: skyward/0.1.2\r\n"), "{request}");
        let why = r#"{"message":"API rate limit exceeded for 203.0.113.7"}"#;
        let (url, _) = server(format!("HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{why}", why.len()));
        assert_eq!(locate(&agent, &url, "0.1.2").unwrap_err().to_string(), "GitHub answered 403 Forbidden: API rate limit exceeded for 203.0.113.7");
        let (url, _) = server("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nPK".into());
        assert!(locate(&agent, &url, "0.1.2").is_err(), "the file itself, with no address to download it from again");
    }

    #[test]
    fn a_release_is_newer_only_than_an_older_build() {
        assert!(!newest(ANSWERED_013, "ishtar", "0.1.3").unwrap().newer, "the same version");
        assert!(!newest(ANSWERED_013, "ishtar", "0.2.0").unwrap().newer, "a build ahead of every release");
        assert!(newest(ANSWERED_013, "ishtar", "0.1.3-rc.1").unwrap().newer, "a build before the release it led to");
        assert!(newest(ANSWERED_013, "ishtar", "0.1").is_err(), "a version this build cannot have");
    }

    #[test]
    fn a_phone_is_found_by_its_whole_codename() {
        assert_eq!(newest(ANSWERED_013, "fuxi", "0.1.2").unwrap().build, None, "a phone the release has no zip for");
        assert_eq!(newest(ANSWERED_013, "ish", "0.1.2").unwrap().build, None, "the start of another phone's codename");
        assert_eq!(newest(ANSWERED_013, "SHA256SUMS", "0.1.2").unwrap().build, None);
    }

    #[test]
    fn a_zip_needs_its_sha256_and_a_release_its_version() {
        let unsummed = ANSWERED_013.replace("\"digest\":\"sha256:62b66f7d13a0eb6c9af3359b5ec6f9c223fd9a86b1f8abab3e9d2646cb2ce534\"", "\"digest\":null");
        let e = newest(&unsummed, "ishtar", "0.1.2").unwrap_err();
        assert_eq!(e.to_string(), "GitHub gives no SHA-256 of skyward-v0.1.3-ishtar-OS3.0.308.0.WMACNXM.zip");
        assert!(newest(&unsummed, "nezha", "0.1.2").is_ok(), "another phone's zip has its own");
        let untagged = ANSWERED_013.replace("\"tag_name\":\"v0.1.3\"", "\"tag_name\":\"nightly\"");
        assert!(newest(&untagged, "ishtar", "0.1.2").is_err());
        assert!(newest("{}", "ishtar", "0.1.2").is_err());
    }
}
