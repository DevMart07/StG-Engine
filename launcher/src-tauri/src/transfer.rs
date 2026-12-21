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
        mut report: impl FnMut(Progress) -> Result<()>,
    ) -> Result<Outcome> {
        ensure!(
            self.sha256.len() == 64
                && self.sha256.bytes().all(|c| c.is_ascii_hexdigit())
                && (1..=512u64 << 30).contains(&self.size),
            "Invalid trusted package metadata"
        );
        let url = Url::parse(self.url)?;
        let mut allowed = url.scheme() == "https";
        if cfg!(test) && url.scheme() == "http" && url.host_str() == Some("127.0.0.1") {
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
            let client = Client::builder()
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(120))
                .redirect(reqwest::redirect::Policy::none())
                .build()?;
            let start = Instant::now();
            let original = received;
            while received < self.size {
                checkpoint!();
                // Bound each response and require byte ranges for reliable restart.
                let end = (received + 8 * 1024 * 1024).min(self.size) - 1;
                let mut response = client
                    .get(url.clone())
                    .header(header::RANGE, format!("bytes={received}-{end}"))
                    .header(header::ACCEPT_ENCODING, "identity")
                    .send()
                    .map_err(|e| e.without_url())?;
                let full =
                    received == 0 && end + 1 == self.size && response.status() == StatusCode::OK;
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
                    let n = response.read(&mut buf)?;
                    ensure!(
                        n > 0 && n as u64 <= end + 1 - received,
                        "Interrupted or oversized response"
                    );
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
