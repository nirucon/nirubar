//! What wakes an idle bar besides X and the source threads.
//!
//! Most modules used to read their state on a one-second tick. Now the bar
//! sleeps until something can have changed, and these are the "somethings"
//! that have no thread of their own:
//!
//! - files: an inotify watch on the folders that hold the state files the
//!   modules read (a missing folder is watched through its nearest existing
//!   parent until it appears);
//! - device events: uevents (battery and charger, backlight, radio
//!   switches), filtered by subsystem in the kernel where udev runs (see
//!   [`nirux_ipc::uevent`]);
//! - network changes: rtnetlink link, address and route notifications.
//!
//! Each source is optional: without it (an old kernel, a sandbox) the
//! modules that need it keep their one-second refresh (see
//! [`crate::module::Refresh`]), so nothing stops working.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::PathBuf;

/// One thing a module wants to be woken for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Watch {
    /// A file or folder entry inside this folder was created, written,
    /// replaced, removed or had its permissions changed.
    Folder(PathBuf),
    /// A kernel uevent of this subsystem (`power_supply`, `backlight`, ...).
    Uevent(&'static str),
    /// A network link, address or route changed.
    Network,
}

pub struct Watcher {
    inotify: Option<OwnedFd>,
    folders: Vec<PathBuf>,
    uevent: Option<OwnedFd>,
    subsystems: Vec<&'static str>,
    route: Option<OwnedFd>,
}

/// Which of the requested kinds of watch could be set up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub folders: bool,
    pub uevents: bool,
    pub network: bool,
}

impl Coverage {
    /// Whether every watch in `wanted` is in place.
    pub fn covers(&self, wanted: &[Watch]) -> bool {
        wanted.iter().all(|w| match w {
            Watch::Folder(_) => self.folders,
            Watch::Uevent(_) => self.uevents,
            Watch::Network => self.network,
        })
    }
}

fn owned(fd: libc::c_int) -> Option<OwnedFd> {
    // SAFETY: a fresh, valid descriptor (checked) that nothing else owns.
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

fn netlink(protocol: libc::c_int, groups: u32) -> Option<OwnedFd> {
    // SAFETY: plain syscall; the result is checked.
    let fd = owned(unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_RAW | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
            protocol,
        )
    })?;
    // SAFETY: a zeroed sockaddr_nl with family and groups set is valid.
    let bound = unsafe {
        let mut address: libc::sockaddr_nl = std::mem::zeroed();
        address.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        address.nl_groups = groups;
        libc::bind(
            fd.as_raw_fd(),
            (&address as *const libc::sockaddr_nl).cast(),
            std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        ) == 0
    };
    bound.then_some(fd)
}

/// Read every pending datagram or event; call `each` with each one.
fn drain(fd: RawFd, mut each: impl FnMut(&[u8])) {
    let mut buf = vec![0u8; 8192];
    loop {
        // SAFETY: reads into a local buffer of the given length; every
        // descriptor here is non-blocking (a netlink read is one datagram).
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            return;
        }
        each(&buf[..n as usize]);
    }
}

/// The `SUBSYSTEM=` of a kernel uevent datagram (`action@path\0KEY=value\0...`).
pub fn uevent_subsystem(datagram: &[u8]) -> Option<&str> {
    datagram
        .split(|b| *b == 0)
        .find_map(|field| field.strip_prefix(b"SUBSYSTEM="))
        .and_then(|value| std::str::from_utf8(value).ok())
}

impl Watcher {
    pub fn new(wanted: &[Watch]) -> Self {
        let mut folders: Vec<PathBuf> = Vec::new();
        let mut subsystems: Vec<&'static str> = Vec::new();
        let mut network = false;
        for w in wanted {
            match w {
                Watch::Folder(path) if !folders.contains(path) => folders.push(path.clone()),
                Watch::Uevent(name) if !subsystems.contains(name) => subsystems.push(name),
                Watch::Network => network = true,
                _ => {}
            }
        }
        let inotify = if folders.is_empty() {
            None
        } else {
            // SAFETY: plain syscall; the result is checked.
            owned(unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) })
        };
        let uevent = if subsystems.is_empty() {
            None
        } else {
            nirux_ipc::uevent::UeventSocket::open(&subsystems).map(OwnedFd::from)
        };
        let route = if network {
            netlink(
                libc::NETLINK_ROUTE,
                (libc::RTMGRP_LINK
                    | libc::RTMGRP_IPV4_IFADDR
                    | libc::RTMGRP_IPV6_IFADDR
                    | libc::RTMGRP_IPV4_ROUTE
                    | libc::RTMGRP_IPV6_ROUTE) as u32,
            )
        } else {
            None
        };
        let watcher = Self {
            inotify,
            folders,
            uevent,
            subsystems,
            route,
        };
        watcher.watch_folders();
        watcher
    }

    pub fn coverage(&self) -> Coverage {
        Coverage {
            folders: self.inotify.is_some(),
            uevents: self.uevent.is_some(),
            network: self.route.is_some(),
        }
    }

    /// Add (again) a watch on each folder or its nearest existing parent.
    /// A watch that exists already is kept (same descriptor).
    fn watch_folders(&self) {
        let Some(fd) = &self.inotify else { return };
        for folder in &self.folders {
            let Some(existing) = folder.ancestors().find(|p| p.is_dir()) else {
                continue;
            };
            let Ok(path) = std::ffi::CString::new(existing.as_os_str().as_encoded_bytes()) else {
                continue;
            };
            let mask = libc::IN_CLOSE_WRITE
                | libc::IN_MOVED_TO
                | libc::IN_MOVED_FROM
                | libc::IN_CREATE
                | libc::IN_DELETE
                | libc::IN_ATTRIB;
            // SAFETY: a valid descriptor and a NUL-terminated path.
            unsafe { libc::inotify_add_watch(fd.as_raw_fd(), path.as_ptr(), mask) };
        }
    }

    /// The descriptors to poll for readability.
    pub fn fds(&self) -> [RawFd; 3] {
        let raw = |fd: &Option<OwnedFd>| fd.as_ref().map_or(-1, |fd| fd.as_raw_fd());
        [raw(&self.inotify), raw(&self.uevent), raw(&self.route)]
    }

    /// After poll: read what arrived on the readable descriptors (in the
    /// order of [`Watcher::fds`]). True when something a module watches
    /// changed.
    pub fn changed(&mut self, readable: [bool; 3]) -> bool {
        let mut changed = false;
        if let (true, Some(fd)) = (readable[0], &self.inotify) {
            drain(fd.as_raw_fd(), |_| changed = true);
            // A folder that appeared gets its own watch now.
            self.watch_folders();
        }
        if let (true, Some(fd)) = (readable[1], &self.uevent) {
            let subsystems = &self.subsystems;
            drain(fd.as_raw_fd(), |datagram| {
                let datagram = nirux_ipc::uevent::properties(datagram);
                if uevent_subsystem(datagram).is_some_and(|s| subsystems.contains(&s)) {
                    changed = true;
                }
            });
        }
        if let (true, Some(fd)) = (readable[2], &self.route) {
            drain(fd.as_raw_fd(), |_| changed = true);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uevent_subsystem_is_read_from_the_datagram() {
        let d = b"change@/devices/LNXSYSTM:00/ACPI0003:00/power_supply/AC\0ACTION=change\0SUBSYSTEM=power_supply\0POWER_SUPPLY_ONLINE=1\0";
        assert_eq!(uevent_subsystem(d), Some("power_supply"));
        assert_eq!(uevent_subsystem(b"add@/x\0ACTION=add\0"), None);
    }

    #[test]
    fn a_file_written_in_a_watched_folder_wakes() {
        let dir = std::env::temp_dir().join(format!("nirubar-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // The folder does not exist yet: its parent is watched until it does.
        let target = dir.join("state");
        std::fs::create_dir_all(&dir).unwrap();
        let mut w = Watcher::new(&[Watch::Folder(target.clone())]);
        assert!(w.coverage().folders);
        let poll = |w: &mut Watcher| {
            let fd = w.fds()[0];
            let mut p = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            unsafe { libc::poll(&mut p, 1, 1000) };
            w.changed([p.revents != 0, false, false])
        };
        std::fs::create_dir_all(&target).unwrap();
        assert!(poll(&mut w), "creating the folder wakes");
        std::fs::write(target.join("file"), "x").unwrap();
        assert!(poll(&mut w), "a file in the new folder wakes");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
