use std::io;

#[cfg(unix)]
pub type SocketHandle = std::os::unix::io::RawFd;

#[cfg(windows)]
pub type SocketHandle = std::os::windows::io::RawSocket;

/// Polling interest for a socket
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interest {
    Read,
    Write,
    Both,
}

/// Ready event returned by Poller
#[derive(Debug, Clone, Copy)]
pub struct Event {
    pub socket: SocketHandle,
    pub readable: bool,
    pub writable: bool,
    pub error: bool,
}

impl Event {
    pub fn new(socket: SocketHandle, readable: bool, writable: bool, error: bool) -> Self {
        Self {
            socket,
            readable,
            writable,
            error,
        }
    }
}

#[cfg(unix)]
pub struct Poller {
    epoll_fd: i32,
}

#[cfg(unix)]
impl Poller {
    pub fn new() -> io::Result<Self> {
        let epoll_fd = unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) };
        if epoll_fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { epoll_fd })
    }

    fn to_epoll_events(interest: Interest) -> u32 {
        let base = (libc::EPOLLRDHUP | libc::EPOLLERR | libc::EPOLLHUP) as u32;
        match interest {
            Interest::Read => (libc::EPOLLIN as u32) | base,
            Interest::Write => (libc::EPOLLOUT as u32) | base,
            Interest::Both => (libc::EPOLLIN as u32) | (libc::EPOLLOUT as u32) | base,
        }
    }

    pub fn register(&mut self, fd: SocketHandle, interest: Interest) -> io::Result<()> {
        let mut event = libc::epoll_event {
            events: Self::to_epoll_events(interest),
            u64: fd as u64,
        };
        let res = unsafe { libc::epoll_ctl(self.epoll_fd, libc::EPOLL_CTL_ADD, fd, &mut event) };
        if res < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub fn modify(&mut self, fd: SocketHandle, interest: Interest) -> io::Result<()> {
        let mut event = libc::epoll_event {
            events: Self::to_epoll_events(interest),
            u64: fd as u64,
        };
        let res = unsafe { libc::epoll_ctl(self.epoll_fd, libc::EPOLL_CTL_MOD, fd, &mut event) };
        if res < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub fn deregister(&mut self, fd: SocketHandle) -> io::Result<()> {
        let res = unsafe { libc::epoll_ctl(self.epoll_fd, libc::EPOLL_CTL_DEL, fd, std::ptr::null_mut()) };
        if res < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub fn poll(&mut self, timeout_ms: i32) -> io::Result<Vec<Event>> {
        const MAX_EVENTS: usize = 128;
        let mut raw_events: [libc::epoll_event; MAX_EVENTS] = unsafe { std::mem::zeroed() };
        let nfds = unsafe {
            libc::epoll_wait(
                self.epoll_fd,
                raw_events.as_mut_ptr(),
                MAX_EVENTS as i32,
                timeout_ms,
            )
        };

        if nfds < 0 {
            let err = io::Error::last_os_error();
            // If EINTR (signal interrupt), return empty events rather than fatal error
            if err.raw_os_error() == Some(libc::EINTR) {
                return Ok(Vec::new());
            }
            return Err(err);
        }

        let mut events = Vec::with_capacity(nfds as usize);
        for i in 0..nfds as usize {
            let rev = raw_events[i];
            let socket = rev.u64 as SocketHandle;
            let ev = rev.events;
            let readable = (ev & (libc::EPOLLIN as u32 | libc::EPOLLRDHUP as u32)) != 0;
            let writable = (ev & (libc::EPOLLOUT as u32)) != 0;
            let error = (ev & (libc::EPOLLERR as u32)) != 0
                || ((ev & (libc::EPOLLHUP as u32)) != 0 && !readable);
            events.push(Event::new(socket, readable, writable, error));
        }

        Ok(events)
    }
}

#[cfg(unix)]
impl Drop for Poller {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.epoll_fd);
        }
    }
}

#[cfg(windows)]
use std::collections::HashMap;

#[cfg(windows)]
const POLLRDNORM: i16 = 0x0100;
#[cfg(windows)]
const POLLWRNORM: i16 = 0x0010;
#[cfg(windows)]
const POLLERR: i16 = 0x0001;
#[cfg(windows)]
const POLLHUP: i16 = 0x0002;

#[cfg(windows)]
#[repr(C)]
struct WSAPOLLFD {
    fd: SocketHandle,
    events: i16,
    revents: i16,
}

#[cfg(windows)]
#[link(name = "ws2_32")]
extern "system" {
    fn WSAPoll(fdArray: *mut WSAPOLLFD, fdCount: u32, timeout: i32) -> i32;
}

#[cfg(windows)]
pub struct Poller {
    tracked: HashMap<SocketHandle, Interest>,
}

#[cfg(windows)]
impl Poller {
    pub fn new() -> io::Result<Self> {
        Ok(Self {
            tracked: HashMap::new(),
        })
    }

    pub fn register(&mut self, socket: SocketHandle, interest: Interest) -> io::Result<()> {
        self.tracked.insert(socket, interest);
        Ok(())
    }

    pub fn modify(&mut self, socket: SocketHandle, interest: Interest) -> io::Result<()> {
        self.tracked.insert(socket, interest);
        Ok(())
    }

    pub fn deregister(&mut self, socket: SocketHandle) -> io::Result<()> {
        self.tracked.remove(&socket);
        Ok(())
    }

    pub fn poll(&mut self, timeout_ms: i32) -> io::Result<Vec<Event>> {
        if self.tracked.is_empty() {
            // Nothing to poll, sleep briefly to prevent 100% CPU usage
            if timeout_ms > 0 {
                std::thread::sleep(std::time::Duration::from_millis(timeout_ms as u64));
            }
            return Ok(Vec::new());
        }

        let mut poll_fds: Vec<WSAPOLLFD> = self
            .tracked
            .iter()
            .map(|(&fd, &interest)| {
                let events = match interest {
                    Interest::Read => POLLRDNORM,
                    Interest::Write => POLLWRNORM,
                    Interest::Both => POLLRDNORM | POLLWRNORM,
                };
                WSAPOLLFD {
                    fd,
                    events,
                    revents: 0,
                }
            })
            .collect();

        let ret = unsafe {
            WSAPoll(
                poll_fds.as_mut_ptr(),
                poll_fds.len() as u32,
                timeout_ms,
            )
        };

        if ret < 0 {
            return Err(io::Error::last_os_error());
        }

        let mut ready = Vec::new();
        for pfd in poll_fds {
            if pfd.revents != 0 {
                let readable = (pfd.revents & POLLRDNORM) != 0;
                let writable = (pfd.revents & POLLWRNORM) != 0;
                let error = (pfd.revents & (POLLERR | POLLHUP)) != 0;
                ready.push(Event::new(pfd.fd, readable, writable, error));
            }
        }

        Ok(ready)
    }
}
