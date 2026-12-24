//! Shared transport. Only the native trusted catalog can provide a URL, size and digest.
//! No public URL-taking IPC. A partial is never opened as an installable package.
use crate::mods;
use anyhow::{Context, Result, bail, ensure};
use reqwest::{StatusCode, Url, blocking::Client, header};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Seek, Write},
    os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(crate) struct Package<'a> {
    pub url: &'a str,
    pub size: u64,
    pub sha256: &'a str,
}

#[derive(Clone, Copy)]
enum Source {
    Catalog,
    Github,
}

fn github_release_host(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some("github.com" | "release-assets.githubusercontent.com" | "objects.githubusercontent.com")
        )
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Action {
    Continue,
    Pause,
    Cancel,
}

#[derive(serde::Serialize)]
pub(crate) struct Progress {
    pub received: u64,
    pub remaining: u64,
    pub speed: u64,
    pub eta: Option<u64>,
    pub verifying: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Outcome {
    Paused,
    Cancelled,
    Verified(PathBuf),
}

fn exclusive(path: &Path) -> Result<File> {
    use windows::Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle},
    };
    mods::metadata(path)?;
    let file = File::options()
        .read(true)
        .write(true)
        .truncate(false)
        .create(true)
        .share_mode(0)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the exclusively opened handle stays live through the synchronous query.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }?;
    ensure!(
        info.nNumberOfLinks == 1,
        "Linked download files are unsupported"
    );
    Ok(file)
}

impl Package<'_> {
    pub(crate) fn fetch(
        &self,
        dir: &Path,
        control: impl Fn() -> Action,
        report: impl FnMut(Progress) -> Result<()>,
    ) -> Result<Outcome> {
        self.fetch_from(dir, Source::Catalog, control, report)
    }

    pub(crate) fn fetch_github(
        &self,
        dir: &Path,
        control: impl Fn() -> Action,
        report: impl FnMut(Progress) -> Result<()>,
    ) -> Result<Outcome> {
        self.fetch_from(dir, Source::Github, control, report)
    }

    fn fetch_from(
        &self,
        dir: &Path,
        source: Source,
        control: impl Fn() -> Action,
        mut report: impl FnMut(Progress) -> Result<()>,
    ) -> Result<Outcome> {
        ensure!(
            self.sha256.len() == 64
                && self.sha256.bytes().all(|c| c.is_ascii_hexdigit())
                && (1..=512u64 << 30).contains(&self.size),
            "Invalid trusted package metadata"
        );
        let url = Url::parse(self.url)?;
        let mut allowed = match source {
            Source::Catalog => url.scheme() == "https",
            Source::Github => github_release_host(&url) && url.host_str() == Some("github.com"),
        };
        if cfg!(test) && matches!(source, Source::Catalog) && url.scheme() == "http" && url.host_str() == Some("127.0.0.1") {
            allowed = true
        }
        ensure!(
            allowed && url.username().is_empty() && url.password().is_none(),
            "Expected an HTTPS package URL"
        );
        ensure!(mods::check_dir(dir)?, "Download folder unavailable");
        let digest = self.sha256.to_ascii_lowercase();
        let partial = dir.join(format!("{digest}.part"));
        let ready = dir.join(format!("{digest}.verified"));
        let cached = mods::metadata(&ready)?.is_some();
        let path = if cached { &ready } else { &partial };
        let mut file = exclusive(path)?;
        let mut received = file.metadata()?.len();
        if received > self.size || (cached && received != self.size) {
            drop(file);
            fs::remove_file(path)?;
            bail!("Package length mismatch. Retry from the beginning.")
        }
        let free = crate::platform::checks::free_gb(dir).context("Cannot check space")?;
        ensure!(
            free * (1u64 << 30) as f64 >= (self.size - received) as f64,
            "Not enough free space for the remaining download"
        );
        let mut buf = vec![0u8; 256 * 1024];
        let mut sha = Sha256::new();
        macro_rules! checkpoint {
            () => {
                match control() {
                    Action::Continue => {}
                    Action::Pause => {
                        file.sync_data()?;
                        return Ok(Outcome::Paused);
                    }
                    Action::Cancel => {
                        drop(file);
                        fs::remove_file(path)?;
                        return Ok(Outcome::Cancelled);
                    }
                }
            };
        }
        checkpoint!();
        let mut checked = 0;
        let mut last = Instant::now();
        while checked < received {
            checkpoint!();
            let n = file.read(&mut buf)?;
            ensure!(n != 0, "Partial disappeared");
            sha.update(&buf[..n]);
            checked += n as u64;
            if last.elapsed() >= Duration::from_millis(300) {
                report(Progress {
                    received: checked,
                    remaining: received - checked,
                    speed: 0,
                    eta: None,
                    verifying: true,
                })?;
                last = Instant::now();
            }
        }
        if received < self.size {
            let redirects = match source {
                Source::Catalog => reqwest::redirect::Policy::none(),
                Source::Github => reqwest::redirect::Policy::custom(|attempt| {
                    if attempt.previous().len() < 5 && github_release_host(attempt.url()) {
                        attempt.follow()
                    } else {
                        attempt.stop()
                    }
                }),
            };
            let client = Client::builder()
                .user_agent("StG-Engine-package-transfer")
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(120))
                .redirect(redirects)
                .build()?;
            let start = Instant::now();
            let original = received;
            let mut retries = 0;
            macro_rules! backoff {
                () => {{
                    if retries >= 2 {
                        file.sync_data()?;
                        bail!("Transfer interrupted after retries. Resume when connected.");
                    }
                    retries += 1;
                    for _ in 0..(5 << retries) {
                        checkpoint!();
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }};
            }
            'download: while received < self.size {
                checkpoint!();
                // Bound each response and require byte ranges for reliable restart.
                let end = (received + 8 * 1024 * 1024).min(self.size) - 1;
                let request = client
                    .get(url.clone())
                    .header(header::RANGE, format!("bytes={received}-{end}"))
                    .header(header::ACCEPT_ENCODING, "identity")
                    .send();
                let mut response = match request {
                    Err(error) if error.is_connect() || error.is_timeout() => {
                        backoff!();
                        continue;
                    }
                    Err(error) => return Err(error.without_url().into()),
                    Ok(response) if matches!(response.status().as_u16(), 408 | 500 | 502 | 503 | 504)
                        && !response.headers().contains_key(header::RETRY_AFTER) =>
                    {
                        backoff!();
                        continue;
                    }
                    Ok(response) => response,
                };
                let full = received == 0
                    && (matches!(source, Source::Github) || end + 1 == self.size)
                    && response.status() == StatusCode::OK;
                let end = if full { self.size - 1 } else { end };
                ensure!(
                    full || (response.status() == StatusCode::PARTIAL_CONTENT
                        && response
                            .headers()
                            .get(header::CONTENT_RANGE)
                            .and_then(|v| v.to_str().ok())
                            == Some(&format!("bytes {received}-{end}/{}", self.size))),
                    "Server did not confirm the requested byte range. Partial preserved."
                );
                ensure!(
                    response.content_length() == Some(end + 1 - received),
                    "Invalid response length"
                );
                while received <= end {
                    checkpoint!();
                    let n = match response.read(&mut buf) {
                        Ok(0) | Err(_) => {
                            backoff!();
                            continue 'download;
                        }
                        Ok(n) => n,
                    };
                    ensure!(n as u64 <= end + 1 - received, "Oversized response");
                    file.write_all(&buf[..n])?;
                    sha.update(&buf[..n]);
                    received += n as u64;
                    if last.elapsed() >= Duration::from_millis(300) || received == self.size {
                        let elapsed = start.elapsed().as_secs_f64();
                        let speed = ((received - original) as f64 / elapsed.max(0.001)) as u64;
                        let remaining = self.size - received;
                        let eta = (elapsed >= 2.0 && speed > 0).then(|| remaining.div_ceil(speed));
                        report(Progress {
                            received,
                            remaining,
                            speed,
                            eta,
                            verifying: false,
                        })?;
                        last = Instant::now();
                    }
                }
            }
        }
        checkpoint!();
        file.sync_all()?;
        ensure!(file.stream_position()? == self.size, "Incomplete file");
        drop(file);
        if format!("{:x}", sha.finalize()) != digest {
            fs::remove_file(path)?;
            bail!("Package SHA-256 mismatch. File rejected.")
        }
        if !cached {
            mods::rename_new(&partial, &ready)?;
        }
        Ok(Outcome::Verified(ready))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::Cell,
        io::{BufRead, BufReader},
        net::TcpListener,
    };
    fn server(data: &'static [u8], offset: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let lines = BufReader::new(&socket)
                .lines()
                .map(|l| l.unwrap())
                .take_while(|l| !l.is_empty())
                .collect::<Vec<_>>();
            assert!(
                lines.iter().any(
                    |l| l.to_lowercase() == format!("range: bytes={offset}-{}", data.len() - 1)
                )
            );
            write!(socket,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {offset}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",data.len()-1,data.len(),data.len()-offset).unwrap();
            socket.write_all(&data[offset..]).unwrap();
        });
        format!("http://{addr}/fixture")
    }
    #[test]
    fn github_redirects_are_limited_to_official_https_assets() {
        for url in [
            "https://github.com/owner/repo/releases/download/v1/archive.zip",
            "https://release-assets.githubusercontent.com/asset?temporary=credential",
            "https://objects.githubusercontent.com/asset",
        ] {
            assert!(github_release_host(&Url::parse(url).unwrap()));
        }
        for url in [
            "http://github.com/asset", "https://github.com:444/asset",
            "https://user@github.com/asset", "https://github.com.invalid/asset",
            "https://raw.githubusercontent.com/asset",
        ] {
            assert!(!github_release_host(&Url::parse(url).unwrap()));
        }
    }

    #[test]
    fn transient_http_failure_retries_without_losing_the_existing_partial() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let data = b"abcdefgh";
        let digest = format!("{:x}", Sha256::digest(data));
        let part = root.join(format!("{digest}.part"));
        fs::write(&part, b"abc")?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let peer = std::thread::spawn(move || {
            for transient in [true, false] {
                let (mut socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let request = BufReader::new(&socket)
                    .lines()
                    .map(|line| line.unwrap())
                    .take_while(|line| !line.is_empty())
                    .collect::<Vec<_>>();
                assert!(request.iter().any(|l| l.eq_ignore_ascii_case("range: bytes=3-7")));
                if transient {
                    socket.write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
                } else {
                    socket.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 3-7/8\r\nContent-Length: 5\r\nConnection: close\r\n\r\ndefgh").unwrap();
                }
            }
        });
        let url = format!("http://{addr}/fixture");
        let pkg = Package { url: &url, size: 8, sha256: &digest };
        let Outcome::Verified(path) = pkg.fetch(root, || Action::Continue, |_| Ok(()))? else {
            bail!("Transfer did not resume");
        };
        peer.join().unwrap();
        assert_eq!(fs::read(path)?, data);
        assert!(!part.exists());
        Ok(())
    }
    #[test]
    fn transfer_resume_rehash_and_reject() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let digest = format!("{:x}", Sha256::digest(b"abcdefgh"));
        let part = root.join(format!("{digest}.part"));
        fs::write(&part, b"abc")?;
        let url = server(b"abcdefgh", 3);
        let mut pkg = Package {
            url: &url,
            size: 8,
            sha256: &digest,
        };
        let run = |cmd| pkg.fetch(root, || cmd, |_| Ok(()));
        assert_eq!(run(Action::Pause)?, Outcome::Paused);
        assert_eq!(fs::read(&part)?, b"abc");
        let Outcome::Verified(path) = run(Action::Continue)? else {
            panic!()
        };
        assert_eq!(fs::read(&path)?, b"abcdefgh");
        fs::write(&path, b"ABCDEFGH")?;
        assert!(run(Action::Continue).is_err());
        assert!(!path.exists());
        fs::write(&part, b"a")?;
        assert_eq!(run(Action::Cancel)?, Outcome::Cancelled);
        assert!(!part.exists());
        let bad = server(b"abcdFAIL", 0);
        pkg.url = &bad;
        let seen = Cell::new(false);
        assert!(
            pkg.fetch(
                root,
                || Action::Continue,
                |p| {
                    seen.set(p.received == 8);
                    Ok(())
                }
            )
            .is_err()
        );
        assert!(seen.get() && !part.exists() && !path.exists());
        pkg.url = "http://example.invalid/";
        assert!(pkg.fetch(root, || Action::Continue, |_| Ok(())).is_err());
        Ok(())
    }
}
