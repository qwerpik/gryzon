//! Finding the configuration interface in sysfs and talking to it through hidraw.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::proto::{self, FRAME, Reply, cmd};

const VENDORS: [u16; 2] = [0x373B, 0x3554];

#[derive(Debug)]
pub enum Error {
    /// No receiver or cable.
    Missing,
    /// udev did not grant access.
    Denied(PathBuf),
    /// The receiver is there, the mouse does not answer.
    Asleep,
    Io(std::io::Error),
    /// A write went through but reads back as something else.
    NotKept,
    /// The change would leave no button on left click.
    NoLeftClick,
    /// Not possible on this mouse.
    Rejected(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Missing => write!(f, "no ATK or VXE mouse or receiver found"),
            Error::Denied(p) => write!(f, "no permission for {} (udev rule missing?)", p.display()),
            Error::Asleep => write!(f, "the mouse is asleep; move it and try again"),
            Error::Io(e) => write!(f, "{e}"),
            Error::NotKept => write!(f, "the mouse did not keep the new value"),
            Error::NoLeftClick => {
                write!(
                    f,
                    "that would leave no left click; put it on another button first"
                )
            }
            Error::Rejected(s) => write!(f, "{s}"),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub path: PathBuf,
    pub vendor: u16,
    pub product: u16,
    pub name: String,
}

impl Node {
    /// Receivers name themselves; a mouse on its cable does not say "dongle".
    pub fn is_receiver(&self) -> bool {
        let n = self.name.to_lowercase();
        ["dongle", "receiver"].iter().any(|w| n.contains(w))
    }

    /// Highest polling rate of the link, as far as the USB name tells.
    pub fn max_polling(&self) -> u32 {
        let n = self.name.to_lowercase();
        if n.contains("1k") || !self.is_receiver() {
            1000
        } else if n.contains("4k") {
            4000
        } else {
            8000
        }
    }
}

/// Usage page 0xFF02, usage 2, report 8 with 16 bytes: the collection this protocol lives on.
fn is_config(descriptor: &[u8]) -> bool {
    let has = |needle: &[u8]| descriptor.windows(needle.len()).any(|w| w == needle);
    has(&[0x06, 0x02, 0xFF, 0x09, 0x02]) && has(&[0x85, 0x08]) && has(&[0x95, 0x10])
}

pub fn discover() -> Vec<Node> {
    discover_in(Path::new("/sys/class/hidraw"))
}

fn discover_in(root: &Path) -> Vec<Node> {
    let mut found: Vec<Node> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let dev = e.path().join("device");
            let uevent = fs::read_to_string(dev.join("uevent")).ok()?;
            let field = |k: &str| uevent.lines().find_map(|l| l.strip_prefix(k));
            let mut ids = field("HID_ID=")?.split(':').skip(1);
            let mut id = || u16::try_from(u32::from_str_radix(ids.next()?, 16).ok()?).ok();
            let (vendor, product) = (id()?, id()?);
            if !VENDORS.contains(&vendor)
                || !is_config(&fs::read(dev.join("report_descriptor")).ok()?)
            {
                return None;
            }
            Some(Node {
                path: Path::new("/dev").join(e.file_name()),
                vendor,
                product,
                name: field("HID_NAME=").unwrap_or("mouse").trim().to_owned(),
            })
        })
        .collect();
    // A mouse on its cable wins over a receiver whose mouse is on the cable.
    found.sort_by_key(|n| (n.is_receiver(), n.path.clone()));
    found
}

pub fn runtime_dir() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("gryzon")
}

/// Open (creating) a lock file in the runtime directory.
pub fn lock_file(name: &str) -> std::io::Result<File> {
    let dir = runtime_dir();
    fs::create_dir_all(&dir)?;
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(name))
}

/// Wait until one of `fds` has data or hung up. Returns the ready ones.
pub fn wait(fds: &[(i32, i16)], timeout: Duration) -> Vec<(i32, i16)> {
    let mut p: Vec<libc::pollfd> = fds
        .iter()
        .map(|&(fd, events)| libc::pollfd {
            fd,
            events,
            revents: 0,
        })
        .collect();
    let ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: `p` is a valid array of `p.len()` pollfd for the whole call.
    let n = unsafe { libc::poll(p.as_mut_ptr(), p.len() as libc::nfds_t, ms) };
    if n <= 0 {
        return Vec::new();
    }
    p.iter()
        .filter(|p| p.revents != 0)
        .map(|p| (p.fd, p.revents))
        .collect()
}

/// Set next to the mouse's own `CHANGED` bits when another program wrote a setting.
pub const WRITTEN: u8 = 0x80;

/// What the mouse layer needs from a link; tests put a fake mouse behind it.
pub trait Link {
    fn exchange(&mut self, request: [u8; FRAME], wait: Duration, tries: u32) -> Result<Reply>;
}

pub struct Hid {
    file: File,
    lock: File,
    /// `CHANGED` bits that arrived while waiting for something else.
    pending: u8,
}

impl Hid {
    pub fn open(node: &Node) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&node.path)
            .map_err(|e| match e.kind() {
                ErrorKind::PermissionDenied => Error::Denied(node.path.clone()),
                ErrorKind::NotFound => Error::Missing,
                _ => Error::Io(e),
            })?;
        Ok(Self {
            file,
            lock: lock_file("device.lock")?,
            pending: 0,
        })
    }

    pub fn fd(&self) -> i32 {
        self.file.as_raw_fd()
    }

    /// Read whatever is queued; returns the bits of any `CHANGED` report seen so far.
    pub fn take_changes(&mut self) -> Result<u8> {
        while self.read()?.is_some() {}
        Ok(std::mem::take(&mut self.pending))
    }

    /// One queued report. `Ok(None)` when the queue is empty.
    fn read(&mut self) -> Result<Option<Option<Reply>>> {
        let mut buf = [0u8; 64];
        match self.file.read(&mut buf) {
            Ok(0) => Err(Error::Missing),
            Ok(n) => {
                let reply = proto::parse(&buf[..n]);
                match reply {
                    Some(r) if r.cmd == cmd::CHANGED => self.pending |= r.data[0],
                    // Every open handle sees every reply, also those to other programs.
                    Some(r) if matches!(r.cmd, cmd::WRITE | cmd::SET_PROFILE) => {
                        self.pending |= WRITTEN;
                    }
                    _ => {}
                }
                Ok(Some(reply))
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(e) if matches!(e.raw_os_error(), Some(libc::ENODEV | libc::EIO)) => {
                Err(Error::Missing)
            }
            Err(e) => Err(e.into()),
        }
    }
}

impl Link for Hid {
    fn exchange(&mut self, request: [u8; FRAME], timeout: Duration, tries: u32) -> Result<Reply> {
        // The bar, the window and the command line may all be running. One question at a time.
        let lock = self.lock.try_clone()?;
        lock.lock()?;
        let result = self.exchange_locked(request, timeout, tries);
        lock.unlock()?;
        result
    }
}

impl Hid {
    fn exchange_locked(
        &mut self,
        req: [u8; FRAME],
        timeout: Duration,
        tries: u32,
    ) -> Result<Reply> {
        let addressed = matches!(req[1], cmd::READ | cmd::WRITE);
        let addr = u16::from_be_bytes([req[3], req[4]]);
        for _ in 0..tries {
            while self.read()?.is_some() {}
            self.file
                .write_all(&req)
                .map_err(|e| match e.raw_os_error() {
                    Some(libc::ENODEV | libc::EIO) => Error::Missing,
                    _ => Error::Io(e),
                })?;
            let end = Instant::now() + timeout;
            while let Some(left) = end.checked_duration_since(Instant::now()) {
                if wait(&[(self.fd(), libc::POLLIN)], left).is_empty() {
                    break;
                }
                while let Some(reply) = self.read()? {
                    if let Some(r) = reply
                        && r.cmd == req[1]
                        && (!addressed || r.addr == addr)
                    {
                        if matches!(req[1], cmd::WRITE | cmd::SET_PROFILE) {
                            self.pending &= !WRITTEN;
                        }
                        // Status 1 is how a receiver says its mouse did not take the command.
                        if r.status == 0 {
                            return Ok(r);
                        }
                    }
                }
            }
        }
        Err(Error::Asleep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_only_the_config_interface() {
        let root = std::env::temp_dir().join(format!("gryzon-sysfs-{}", std::process::id()));
        let config: &[u8] = &[
            0x06, 0x02, 0xFF, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x08, 0x15, 0x00, 0x26, 0xFF, 0x00,
            0x75, 0x08, 0x95, 0x10,
        ];
        for (name, id, desc) in [
            ("hidraw0", "0003:00002972:00000099", config),
            ("hidraw7", "0003:0000373B:00001278", &[0x05, 0x01][..]),
            ("hidraw8", "0003:0000373B:00001278", config),
            ("hidraw9", "garbage", config),
        ] {
            let d = root.join(name).join("device");
            fs::create_dir_all(&d).unwrap();
            fs::write(
                d.join("uevent"),
                format!("HID_ID={id}\nHID_NAME=Wireless mouse 8k dongle-L\n"),
            )
            .unwrap();
            fs::write(d.join("report_descriptor"), desc).unwrap();
        }
        let found = discover_in(&root);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, Path::new("/dev/hidraw8"));
        assert!(found[0].is_receiver());
        assert_eq!(found[0].max_polling(), 8000);
    }
}
