use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use darwin_abi::errno::{
    DARWIN_EAGAIN, DARWIN_EBADF, DARWIN_EFAULT, DARWIN_EINVAL, DARWIN_ENOTCONN, DARWIN_ENOTSOCK,
    DARWIN_EPIPE, DARWIN_ESPIPE,
};
use darwin_dyld::SymbolResolver;
use darwin_libs::LibSystemResolver;
use darwin_libs::kqueue::{
    EV_ADD, EV_ENABLE, EVFILT_USER, NOTE_TRIGGER, darwin_kevent, darwin_kqueue,
};
use darwin_libs::mdns::resolve_local_hostname;
use darwin_libs::net::{
    DarwinAddrInfo, DarwinHostent, DarwinPollFd, darwin_freeaddrinfo, darwin_msg_flags_to_linux,
};

const DARWIN_AF_UNSPEC: c_int = 0;
const DARWIN_AF_INET: c_int = 2;
const DARWIN_AF_INET6: c_int = 30;

const DARWIN_AI_PASSIVE: c_int = 0x0001;
const DARWIN_AI_CANONNAME: c_int = 0x0002;
const DARWIN_AI_NUMERICHOST: c_int = 0x0004;
const DARWIN_AI_V4MAPPED: c_int = 0x0800;
const DARWIN_AI_NUMERICSERV: c_int = 0x1000;

const DARWIN_NI_NUMERICHOST: c_int = 0x02;
const DARWIN_NI_NUMERICSERV: c_int = 0x08;

const DARWIN_MSG_PEEK: c_int = 0x0002;
const DARWIN_MSG_DONTWAIT: c_int = 0x0080;
const DARWIN_MSG_NOSIGNAL: c_int = 0x80000;

const DARWIN_POLLIN: i16 = 0x0001;
const DARWIN_POLLOUT: i16 = 0x0004;
const DARWIN_POLLNVAL: i16 = 0x0020;
const DARWIN_POLLWRBAND: i16 = 0x0100;

unsafe extern "C" {
    fn pipe(fds: *mut c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn close(fd: c_int) -> c_int;
}

const F_GETFL: c_int = 3;
const F_SETFL: c_int = 4;
const LINUX_O_NONBLOCK: c_int = 0x800;

unsafe fn resolve_fn<T: Copy>(res: &LibSystemResolver, sym: &str) -> T {
    let addr = res
        .resolve(None, sym)
        .unwrap_or_else(|| panic!("expected symbol {sym} to resolve"));
    assert_ne!(addr, 0, "symbol {sym} resolved to 0");
    unsafe { core::mem::transmute_copy(&addr) }
}

fn set_nonblocking_fd(fd: c_int) {
    let flags = unsafe { fcntl(fd, F_GETFL) };
    assert!(flags >= 0, "fcntl(F_GETFL) failed");
    assert_eq!(
        unsafe { fcntl(fd, F_SETFL, flags | LINUX_O_NONBLOCK) },
        0,
        "fcntl(F_SETFL, O_NONBLOCK) failed"
    );
}

#[test]
fn resolved_net_and_io_symbols_use_darwin_wrappers() {
    let res = LibSystemResolver::new();
    for sym in [
        "___error",
        "_recv",
        "_send",
        "_read",
        "_write",
        "_pread",
        "_pwrite",
        "_poll",
        "_listen",
        "_shutdown",
        "_getaddrinfo",
        "_freeaddrinfo",
        "_gethostbyname",
        "_getnameinfo",
    ] {
        let addr = res
            .resolve(None, sym)
            .unwrap_or_else(|| panic!("missing symbol {sym}"));
        assert_ne!(addr, 0, "symbol {sym} resolved to null");
    }

    assert_eq!(
        res.resolve(None, "_recv").unwrap(),
        darwin_libs::net::darwin_recv as *const () as usize
    );
    assert_eq!(
        res.resolve(None, "_send").unwrap(),
        darwin_libs::net::darwin_send as *const () as usize
    );
    assert_eq!(
        res.resolve(None, "_poll").unwrap(),
        darwin_libs::net::darwin_poll as *const () as usize
    );
    assert_eq!(
        res.resolve(None, "_listen").unwrap(),
        darwin_libs::net::darwin_listen as *const () as usize
    );
    assert_eq!(
        res.resolve(None, "_shutdown").unwrap(),
        darwin_libs::net::darwin_shutdown as *const () as usize
    );
    assert_eq!(
        res.resolve(None, "_read").unwrap(),
        darwin_libs::darwin_read as *const () as usize
    );
    assert_eq!(
        res.resolve(None, "_write").unwrap(),
        darwin_libs::darwin_write as *const () as usize
    );
    assert_eq!(
        res.resolve(None, "_pread").unwrap(),
        darwin_libs::darwin_pread as *const () as usize
    );
    assert_eq!(
        res.resolve(None, "_pwrite").unwrap(),
        darwin_libs::darwin_pwrite as *const () as usize
    );
}

#[test]
fn darwin_recv_peek_and_dontwait_translate_eagain_to_35_and_flags() {
    let res = LibSystemResolver::new();
    let darwin_error: extern "C" fn() -> *mut c_int = unsafe { resolve_fn(&res, "___error") };
    let darwin_recv: extern "C" fn(c_int, *mut c_void, usize, c_int) -> isize =
        unsafe { resolve_fn(&res, "_recv") };
    let darwin_send: extern "C" fn(c_int, *const c_void, usize, c_int) -> isize =
        unsafe { resolve_fn(&res, "_send") };

    // Verify all Darwin -> Linux MSG_* flag translations.
    assert_eq!(darwin_msg_flags_to_linux(0x0001), 0x0001); // MSG_OOB
    assert_eq!(darwin_msg_flags_to_linux(0x0002), 0x0002); // MSG_PEEK
    assert_eq!(darwin_msg_flags_to_linux(0x0004), 0x0004); // MSG_DONTROUTE
    assert_eq!(darwin_msg_flags_to_linux(0x0008), 0x0080); // MSG_EOR
    assert_eq!(darwin_msg_flags_to_linux(0x0010), 0x0020); // MSG_TRUNC
    assert_eq!(darwin_msg_flags_to_linux(0x0020), 0x0008); // MSG_CTRUNC
    assert_eq!(darwin_msg_flags_to_linux(0x0040), 0x0100); // MSG_WAITALL
    assert_eq!(darwin_msg_flags_to_linux(0x0080), 0x0040); // MSG_DONTWAIT
    assert_eq!(darwin_msg_flags_to_linux(0x80000), 0x4000); // MSG_NOSIGNAL
    assert_eq!(
        darwin_msg_flags_to_linux(0x0002 | 0x0080 | 0x80000),
        0x0002 | 0x0040 | 0x4000
    );

    // 1. Non-blocking TCP loopback socket: Chromium IsConnected() pattern (`recv(fd, &c, 1, MSG_PEEK)`).
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().unwrap();
    let client = TcpStream::connect(addr).expect("connect loopback");
    let (mut server, _) = listener.accept().expect("accept loopback");
    client.set_nonblocking(true).unwrap();

    let mut byte = 0u8;
    unsafe { *darwin_error() = 0 };
    let rc = darwin_recv(
        client.as_raw_fd(),
        (&raw mut byte) as *mut c_void,
        1,
        DARWIN_MSG_PEEK,
    );
    assert_eq!(rc, -1, "empty non-blocking recv(MSG_PEEK) must return -1");
    let err = unsafe { *darwin_error() };
    assert_eq!(
        err, DARWIN_EAGAIN,
        "darwin_recv EAGAIN must be DARWIN_EAGAIN (35), not Linux 11; got {err}"
    );
    assert_ne!(err, 11);

    // 2. Blocking TCP socket with DARWIN_MSG_DONTWAIT (0x80 -> Linux 0x40) must NOT block.
    let blocking_client = TcpStream::connect(addr).expect("connect blocking loopback");
    let (blocking_server, _) = listener.accept().expect("accept blocking loopback");
    unsafe { *darwin_error() = 0 };
    let started = Instant::now();
    let rc_dw = darwin_recv(
        blocking_client.as_raw_fd(),
        (&raw mut byte) as *mut c_void,
        1,
        DARWIN_MSG_DONTWAIT,
    );
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "DARWIN_MSG_DONTWAIT blocked instead of translating to Linux MSG_DONTWAIT"
    );
    assert_eq!(rc_dw, -1);
    assert_eq!(unsafe { *darwin_error() }, DARWIN_EAGAIN);

    // 3. Send with DARWIN_MSG_DONTWAIT + DARWIN_MSG_NOSIGNAL on peer-closed socket -> EPIPE (32) without SIGPIPE.
    drop(blocking_server);
    // Write a byte first and wait briefly so peer RST/FIN propagates cleanly.
    let payload = [0x41u8; 4];
    let _ = darwin_send(
        blocking_client.as_raw_fd(),
        payload.as_ptr() as *const c_void,
        payload.len(),
        DARWIN_MSG_DONTWAIT | DARWIN_MSG_NOSIGNAL,
    );
    std::thread::sleep(Duration::from_millis(20));
    unsafe { *darwin_error() = 0 };
    let rc_epipe = darwin_send(
        blocking_client.as_raw_fd(),
        payload.as_ptr() as *const c_void,
        payload.len(),
        DARWIN_MSG_DONTWAIT | DARWIN_MSG_NOSIGNAL,
    );
    if rc_epipe < 0 {
        let send_err = unsafe { *darwin_error() };
        assert!(
            send_err == DARWIN_EPIPE || send_err == 54 /* ECONNRESET */,
            "unexpected errno after peer close: {send_err}"
        );
    }

    // 4. Send/recv data roundtrip with MSG_PEEK followed by full read.
    server.write_all(b"OK").unwrap();
    std::thread::sleep(Duration::from_millis(10));
    let mut peek_buf = [0u8; 2];
    let p_rc = darwin_recv(
        client.as_raw_fd(),
        peek_buf.as_mut_ptr() as *mut c_void,
        peek_buf.len(),
        DARWIN_MSG_PEEK,
    );
    assert!(p_rc >= 1);
    assert_eq!(peek_buf[0], b'O');
    let mut read_buf = [0u8; 2];
    let r_rc = darwin_recv(
        client.as_raw_fd(),
        read_buf.as_mut_ptr() as *mut c_void,
        read_buf.len(),
        0,
    );
    assert_eq!(r_rc, p_rc);
    assert_eq!(read_buf[0], b'O');
}

#[test]
fn darwin_read_write_pread_pwrite_translate_eagain_espipe_ebadf_and_kqueue_works() {
    let res = LibSystemResolver::new();
    let darwin_error: extern "C" fn() -> *mut c_int = unsafe { resolve_fn(&res, "___error") };
    let darwin_read: extern "C" fn(c_int, *mut c_void, usize) -> isize =
        unsafe { resolve_fn(&res, "_read") };
    let darwin_write: extern "C" fn(c_int, *const c_void, usize) -> isize =
        unsafe { resolve_fn(&res, "_write") };
    let darwin_pread: extern "C" fn(c_int, *mut c_void, usize, i64) -> isize =
        unsafe { resolve_fn(&res, "_pread") };
    let darwin_pwrite: extern "C" fn(c_int, *const c_void, usize, i64) -> isize =
        unsafe { resolve_fn(&res, "_pwrite") };

    let mut fds = [-1 as c_int; 2];
    assert_eq!(unsafe { pipe(fds.as_mut_ptr()) }, 0);
    let rd = fds[0];
    let wr = fds[1];
    set_nonblocking_fd(rd);
    set_nonblocking_fd(wr);

    // Non-blocking read on empty pipe -> -1 + DARWIN_EAGAIN (35).
    let mut buf = [0u8; 16];
    unsafe { *darwin_error() = 0 };
    assert_eq!(darwin_read(rd, buf.as_mut_ptr() as *mut c_void, buf.len()), -1);
    assert_eq!(unsafe { *darwin_error() }, DARWIN_EAGAIN);

    // Non-blocking write until pipe fills -> -1 + DARWIN_EAGAIN (35).
    let chunk = [0x5Au8; 4096];
    let mut hit_eagain = false;
    for _ in 0..256 {
        unsafe { *darwin_error() = 0 };
        let wrc = darwin_write(wr, chunk.as_ptr() as *const c_void, chunk.len());
        if wrc < 0 {
            assert_eq!(unsafe { *darwin_error() }, DARWIN_EAGAIN);
            hit_eagain = true;
            break;
        }
    }
    assert!(hit_eagain, "expected non-blocking pipe write to hit EAGAIN");

    // pread / pwrite on pipe -> ESPIPE (29); on invalid fd -> EBADF (9).
    unsafe { *darwin_error() = 0 };
    assert_eq!(darwin_pread(rd, buf.as_mut_ptr() as *mut c_void, 4, 0), -1);
    assert_eq!(unsafe { *darwin_error() }, DARWIN_ESPIPE);

    unsafe { *darwin_error() = 0 };
    assert_eq!(darwin_pwrite(wr, chunk.as_ptr() as *const c_void, 4, 0), -1);
    assert_eq!(unsafe { *darwin_error() }, DARWIN_ESPIPE);

    unsafe { *darwin_error() = 0 };
    assert_eq!(darwin_pread(-1, buf.as_mut_ptr() as *mut c_void, 4, 0), -1);
    assert_eq!(unsafe { *darwin_error() }, DARWIN_EBADF);

    unsafe { *darwin_error() = 0 };
    assert_eq!(darwin_pwrite(-1, chunk.as_ptr() as *const c_void, 4, 0), -1);
    assert_eq!(unsafe { *darwin_error() }, DARWIN_EBADF);

    unsafe {
        close(rd);
        close(wr);
    }

    // Verify kqueue.rs still operates cleanly alongside darwin_read/darwin_write.
    let kq = darwin_kqueue();
    assert!(kq >= 0, "darwin_kqueue failed");
    let register = [darwin_libs::kqueue::DarwinKevent {
        ident: 0x101,
        filter: EVFILT_USER,
        flags: EV_ADD | EV_ENABLE,
        fflags: NOTE_TRIGGER,
        data: 0,
        udata: 0x4242,
    }];
    let mut out = [darwin_libs::kqueue::DarwinKevent::default(); 2];
    let n = darwin_kevent(kq, register.as_ptr(), 1, out.as_mut_ptr(), 2, core::ptr::null());
    assert_eq!(n, 1, "kqueue EVFILT_USER trigger failed");
    assert_eq!(out[0].ident, 0x101);
    assert_eq!(out[0].udata, 0x4242);
    unsafe { close(kq) };
}

#[test]
fn darwin_poll_handles_nfds_u32_null_guards_asymmetric_bitmasks_and_pollnval() {
    let res = LibSystemResolver::new();
    let darwin_error: extern "C" fn() -> *mut c_int = unsafe { resolve_fn(&res, "___error") };
    let darwin_poll: extern "C" fn(*mut DarwinPollFd, u32, c_int) -> c_int =
        unsafe { resolve_fn(&res, "_poll") };

    // (NULL, 0, 1) -> valid short sleep returning 0.
    assert_eq!(darwin_poll(core::ptr::null_mut(), 0, 1), 0);

    // (NULL, 1, 0) -> -1 + DARWIN_EFAULT (14).
    unsafe { *darwin_error() = 0 };
    assert_eq!(darwin_poll(core::ptr::null_mut(), 1, 0), -1);
    assert_eq!(unsafe { *darwin_error() }, DARWIN_EFAULT);

    // Huge nfds above RLIMIT_NOFILE -> -1 + DARWIN_EINVAL (22) without allocating or crashing.
    let mut dummy_pfd = DarwinPollFd {
        fd: -1,
        events: DARWIN_POLLIN,
        revents: 0,
    };
    for huge_nfds in [0x1000_0000u32, u32::MAX] {
        unsafe { *darwin_error() = 0 };
        assert_eq!(darwin_poll(core::ptr::null_mut(), huge_nfds, 0), -1);
        assert_eq!(unsafe { *darwin_error() }, DARWIN_EINVAL);

        unsafe { *darwin_error() = 0 };
        assert_eq!(darwin_poll(&raw mut dummy_pfd, huge_nfds, 0), -1);
        assert_eq!(unsafe { *darwin_error() }, DARWIN_EINVAL);
    }

    let mut fds = [-1 as c_int; 2];
    assert_eq!(unsafe { pipe(fds.as_mut_ptr()) }, 0);
    let rd = fds[0];
    let wr = fds[1];

    // Write end is writable; pass POLLOUT (0x0004) | POLLWRBAND (0x0100) and verify:
    // - caller's `events` field is NOT mutated
    // - `revents` has Darwin POLLOUT (0x0004), not Linux POLLWRNORM (0x0100) leaked as POLLWRBAND
    let orig_events = DARWIN_POLLOUT | DARWIN_POLLWRBAND;
    let mut pfd = [
        DarwinPollFd {
            fd: wr,
            events: orig_events,
            revents: 0x7fff,
        },
        DarwinPollFd {
            fd: 99_999,
            events: DARWIN_POLLIN,
            revents: 0,
        },
    ];
    let rc = darwin_poll(pfd.as_mut_ptr(), 2, 10);
    assert_eq!(rc, 2, "expected both writable fd and invalid fd in poll count");
    assert_eq!(
        pfd[0].events, orig_events,
        "darwin_poll must not mutate caller events"
    );
    assert_ne!(pfd[0].revents & DARWIN_POLLOUT, 0);
    assert_eq!(
        pfd[0].revents & DARWIN_POLLWRBAND,
        0,
        "Linux POLLWRNORM (0x0100) must map to Darwin POLLOUT (0x0004), not POLLWRBAND (0x0100)"
    );
    assert_ne!(pfd[1].revents & DARWIN_POLLNVAL, 0);

    unsafe {
        close(rd);
        close(wr);
    }
}

#[test]
fn darwin_listen_and_shutdown_translate_errno() {
    let res = LibSystemResolver::new();
    let darwin_error: extern "C" fn() -> *mut c_int = unsafe { resolve_fn(&res, "___error") };
    let darwin_listen: extern "C" fn(c_int, c_int) -> c_int =
        unsafe { resolve_fn(&res, "_listen") };
    let darwin_shutdown: extern "C" fn(c_int, c_int) -> c_int =
        unsafe { resolve_fn(&res, "_shutdown") };
    let darwin_socket: extern "C" fn(c_int, c_int, c_int) -> c_int =
        unsafe { resolve_fn(&res, "_socket") };

    let mut fds = [-1 as c_int; 2];
    assert_eq!(unsafe { pipe(fds.as_mut_ptr()) }, 0);

    unsafe { *darwin_error() = 0 };
    assert_eq!(darwin_listen(fds[0], 4), -1);
    assert_eq!(unsafe { *darwin_error() }, DARWIN_ENOTSOCK);

    unsafe { *darwin_error() = 0 };
    assert_eq!(darwin_shutdown(fds[0], 2), -1);
    assert_eq!(unsafe { *darwin_error() }, DARWIN_ENOTSOCK);

    unsafe {
        close(fds[0]);
        close(fds[1]);
    }

    let sock = darwin_socket(DARWIN_AF_INET, 1, 0);
    assert!(sock >= 0);
    unsafe { *darwin_error() = 0 };
    assert_eq!(darwin_shutdown(sock, 2), -1);
    assert_eq!(unsafe { *darwin_error() }, DARWIN_ENOTCONN);
    unsafe { close(sock) };
}

fn build_mdns_a_response_packet(hostname_no_dot: &str, ipv4: [u8; 4]) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(64);
    // Header: response flags=0x8400, qd=0, an=1, ns=0, ar=0
    pkt.extend_from_slice(&[0x00, 0x00, 0x84, 0x00, 0, 0, 0, 1, 0, 0, 0, 0]);
    for label in hostname_no_dot.split('.').filter(|l| !l.is_empty()) {
        let b = label.as_bytes();
        pkt.push(b.len() as u8);
        pkt.extend_from_slice(b);
    }
    pkt.push(0);
    pkt.extend_from_slice(&1u16.to_be_bytes()); // RR_TYPE_A
    pkt.extend_from_slice(&0x8001u16.to_be_bytes()); // class IN + cache flush
    pkt.extend_from_slice(&120u32.to_be_bytes()); // TTL
    pkt.extend_from_slice(&4u16.to_be_bytes()); // rdlen
    pkt.extend_from_slice(&ipv4);
    pkt
}

#[test]
fn mdns_local_getaddrinfo_gethostbyname_getnameinfo_flags_and_cache() {
    let res = LibSystemResolver::new();
    let getaddrinfo: extern "C" fn(
        *const c_char,
        *const c_char,
        *const DarwinAddrInfo,
        *mut *mut DarwinAddrInfo,
    ) -> c_int = unsafe { resolve_fn(&res, "_getaddrinfo") };
    let freeaddrinfo: extern "C" fn(*mut DarwinAddrInfo) =
        unsafe { resolve_fn(&res, "_freeaddrinfo") };
    let gethostbyname: extern "C" fn(*const c_char) -> *mut DarwinHostent =
        unsafe { resolve_fn(&res, "_gethostbyname") };
    let getnameinfo: extern "C" fn(
        *const u8,
        u32,
        *mut c_char,
        u32,
        *mut c_char,
        u32,
        c_int,
    ) -> c_int = unsafe { resolve_fn(&res, "_getnameinfo") };

    // 1. node == NULL skips mDNS and returns passive loopback/wildcard address.
    let passive_hints = DarwinAddrInfo {
        ai_flags: DARWIN_AI_PASSIVE,
        ai_family: DARWIN_AF_INET,
        ai_socktype: 1,
        ai_protocol: 0,
        ai_addrlen: 0,
        ai_canonname: core::ptr::null_mut(),
        ai_addr: core::ptr::null_mut(),
        ai_next: core::ptr::null_mut(),
    };
    let mut ai_res: *mut DarwinAddrInfo = core::ptr::null_mut();
    assert_eq!(
        getaddrinfo(
            core::ptr::null(),
            c"8080".as_ptr(),
            &raw const passive_hints,
            &raw mut ai_res,
        ),
        0
    );
    assert!(!ai_res.is_null());
    unsafe {
        assert_eq!((*ai_res).ai_family, DARWIN_AF_INET);
        let sa = core::slice::from_raw_parts((*ai_res).ai_addr, 16);
        assert_eq!(sa[1], DARWIN_AF_INET as u8);
        assert_eq!(u16::from_be_bytes([sa[2], sa[3]]), 8080);
    }
    freeaddrinfo(ai_res);

    // 2. AI_NUMERICHOST skips mDNS cleanly (both numeric IPv4 and rejecting ".local" name).
    let num_hints = DarwinAddrInfo {
        ai_flags: DARWIN_AI_NUMERICHOST,
        ai_family: DARWIN_AF_INET,
        ai_socktype: 1,
        ai_protocol: 0,
        ai_addrlen: 0,
        ai_canonname: core::ptr::null_mut(),
        ai_addr: core::ptr::null_mut(),
        ai_next: core::ptr::null_mut(),
    };
    ai_res = core::ptr::null_mut();
    assert_ne!(
        getaddrinfo(
            c"probe-skip.local".as_ptr(),
            c"80".as_ptr(),
            &raw const num_hints,
            &raw mut ai_res,
        ),
        0
    );
    assert!(ai_res.is_null());

    // 3. AI_NUMERICSERV rejects non-numeric service name on ".local" immediately.
    let numserv_hints = DarwinAddrInfo {
        ai_flags: DARWIN_AI_NUMERICSERV,
        ai_family: DARWIN_AF_UNSPEC,
        ai_socktype: 1,
        ai_protocol: 0,
        ai_addrlen: 0,
        ai_canonname: core::ptr::null_mut(),
        ai_addr: core::ptr::null_mut(),
        ai_next: core::ptr::null_mut(),
    };
    ai_res = core::ptr::null_mut();
    let t0 = Instant::now();
    let rc_numserv = getaddrinfo(
        c"followup3-unresolvable.local".as_ptr(),
        c"http".as_ptr(),
        &raw const numserv_hints,
        &raw mut ai_res,
    );
    assert_ne!(rc_numserv, 0);
    assert!(ai_res.is_null());
    assert!(t0.elapsed() < Duration::from_millis(150));

    // 4. Unsupported ai_family returns EAI_FAMILY immediately without querying mDNS.
    let bad_fam_hints = DarwinAddrInfo {
        ai_flags: 0,
        ai_family: 999,
        ai_socktype: 1,
        ai_protocol: 0,
        ai_addrlen: 0,
        ai_canonname: core::ptr::null_mut(),
        ai_addr: core::ptr::null_mut(),
        ai_next: core::ptr::null_mut(),
    };
    ai_res = core::ptr::null_mut();
    assert_ne!(
        getaddrinfo(
            c"followup3-unresolvable.local".as_ptr(),
            c"80".as_ptr(),
            &raw const bad_fam_hints,
            &raw mut ai_res,
        ),
        0
    );
    assert!(ai_res.is_null());

    // 5. Non-".local" passthrough ("localhost") and uncached ".local" timeout bound.
    assert!(resolve_local_hostname("localhost", 10).0.is_empty());
    ai_res = core::ptr::null_mut();
    assert_eq!(
        getaddrinfo(
            c"localhost".as_ptr(),
            c"80".as_ptr(),
            core::ptr::null(),
            &raw mut ai_res,
        ),
        0
    );
    assert!(!ai_res.is_null());
    freeaddrinfo(ai_res);

    let miss_start = Instant::now();
    ai_res = core::ptr::null_mut();
    let miss_rc = getaddrinfo(
        c"followup3-definitely-absent-host-999.local".as_ptr(),
        c"80".as_ptr(),
        core::ptr::null(),
        &raw mut ai_res,
    );
    assert_ne!(miss_rc, 0);
    assert!(ai_res.is_null());
    assert!(miss_start.elapsed() < Duration::from_secs(2));

    // 6. darwin_getnameinfo numeric host & serv on Darwin sockaddr_in (10.165.13.157:80).
    let mut d_sa = [0u8; 16];
    d_sa[0] = 16;
    d_sa[1] = DARWIN_AF_INET as u8;
    d_sa[2..4].copy_from_slice(&80u16.to_be_bytes());
    d_sa[4..8].copy_from_slice(&[10, 165, 13, 157]);
    let mut host_buf = [0 as c_char; 128];
    let mut serv_buf = [0 as c_char; 32];
    assert_eq!(
        getnameinfo(
            d_sa.as_ptr(),
            16,
            host_buf.as_mut_ptr(),
            host_buf.len() as u32,
            serv_buf.as_mut_ptr(),
            serv_buf.len() as u32,
            DARWIN_NI_NUMERICHOST | DARWIN_NI_NUMERICSERV,
        ),
        0
    );
    assert_eq!(
        unsafe { CStr::from_ptr(host_buf.as_ptr()) }.to_str().unwrap(),
        "10.165.13.157"
    );
    assert_eq!(
        unsafe { CStr::from_ptr(serv_buf.as_ptr()) }.to_str().unwrap(),
        "80"
    );

    // 7. Multicast mDNS response packet injection -> verify cache-backed getaddrinfo,
    //    ai_family=AF_INET6 filtering, ai_socktype default, gethostbyname, and getnameinfo.
    let probe_host = format!("followup3-probe-{}.local", std::process::id());
    let probe_ip = [10u8, 254, 123, 46];
    // Ensure mDNS background engine is initialized before sending packet.
    let _ = resolve_local_hostname("init-warmup.local", 1);

    let pkt = build_mdns_a_response_packet(&probe_host, probe_ip);
    if let Ok(sender) = UdpSocket::bind("0.0.0.0:0") {
        let _ = sender.set_multicast_loop_v4(true);
        let target = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);
        let _ = sender.send_to(&pkt, target);
    }

    let (v4s, _) = resolve_local_hostname(&probe_host, 350);
    if v4s.contains(&probe_ip) {
        let c_host = CString::new(probe_host.as_str()).unwrap();

        // NULL hints (ai_socktype == 0) must still yield non-zero ai_socktype and valid sockaddr_in.
        let mut res_null_hints: *mut DarwinAddrInfo = core::ptr::null_mut();
        assert_eq!(
            getaddrinfo(
                c_host.as_ptr(),
                c"http".as_ptr(),
                core::ptr::null(),
                &raw mut res_null_hints,
            ),
            0
        );
        assert!(!res_null_hints.is_null());
        unsafe {
            assert_eq!((*res_null_hints).ai_family, DARWIN_AF_INET);
            assert_ne!(
                (*res_null_hints).ai_socktype,
                0,
                "ai_socktype must not be 0 when hints is NULL"
            );
            assert_eq!((*res_null_hints).ai_addrlen, 16);
            let sa = core::slice::from_raw_parts((*res_null_hints).ai_addr, 16);
            assert_eq!(sa[0], 16);
            assert_eq!(sa[1], DARWIN_AF_INET as u8);
            assert_eq!(u16::from_be_bytes([sa[2], sa[3]]), 80);
            assert_eq!(&sa[4..8], &probe_ip);
        }
        freeaddrinfo(res_null_hints);

        // AI_CANONNAME populates ai_canonname cleanly and frees via darwin_freeaddrinfo.
        let canon_hints = DarwinAddrInfo {
            ai_flags: DARWIN_AI_CANONNAME,
            ai_family: DARWIN_AF_INET,
            ai_socktype: 0,
            ai_protocol: 0,
            ai_addrlen: 0,
            ai_canonname: core::ptr::null_mut(),
            ai_addr: core::ptr::null_mut(),
            ai_next: core::ptr::null_mut(),
        };
        let mut res_canon: *mut DarwinAddrInfo = core::ptr::null_mut();
        assert_eq!(
            getaddrinfo(
                c_host.as_ptr(),
                c"80".as_ptr(),
                &raw const canon_hints,
                &raw mut res_canon,
            ),
            0
        );
        assert!(!res_canon.is_null());
        unsafe {
            assert!(!(*res_canon).ai_canonname.is_null());
            assert_eq!(
                CStr::from_ptr((*res_canon).ai_canonname).to_str().unwrap(),
                probe_host
            );
        }
        darwin_freeaddrinfo(res_canon);

        // ai_family = DARWIN_AF_INET6 when only IPv4 is cached must filter cleanly.
        let v6_hints = DarwinAddrInfo {
            ai_flags: 0,
            ai_family: DARWIN_AF_INET6,
            ai_socktype: 1,
            ai_protocol: 0,
            ai_addrlen: 0,
            ai_canonname: core::ptr::null_mut(),
            ai_addr: core::ptr::null_mut(),
            ai_next: core::ptr::null_mut(),
        };
        let mut res_v6: *mut DarwinAddrInfo = core::ptr::null_mut();
        assert_ne!(
            getaddrinfo(
                c_host.as_ptr(),
                c"80".as_ptr(),
                &raw const v6_hints,
                &raw mut res_v6,
            ),
            0
        );
        assert!(res_v6.is_null());

        // ai_family = DARWIN_AF_INET6 + AI_V4MAPPED when only IPv4 is cached must synthesize ::ffff:a.b.c.d.
        let v4mapped_hints = DarwinAddrInfo {
            ai_flags: DARWIN_AI_V4MAPPED,
            ai_family: DARWIN_AF_INET6,
            ai_socktype: 1,
            ai_protocol: 0,
            ai_addrlen: 0,
            ai_canonname: core::ptr::null_mut(),
            ai_addr: core::ptr::null_mut(),
            ai_next: core::ptr::null_mut(),
        };
        let mut res_v4m: *mut DarwinAddrInfo = core::ptr::null_mut();
        assert_eq!(
            getaddrinfo(
                c_host.as_ptr(),
                c"80".as_ptr(),
                &raw const v4mapped_hints,
                &raw mut res_v4m,
            ),
            0
        );
        assert!(!res_v4m.is_null());
        unsafe {
            assert_eq!((*res_v4m).ai_family, DARWIN_AF_INET6);
            assert_eq!((*res_v4m).ai_addrlen, 28);
            let sa6 = core::slice::from_raw_parts((*res_v4m).ai_addr, 28);
            assert_eq!(sa6[0], 28);
            assert_eq!(sa6[1], DARWIN_AF_INET6 as u8);
            assert_eq!(u16::from_be_bytes([sa6[2], sa6[3]]), 80);
            let expected_v4mapped = [
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, probe_ip[0], probe_ip[1], probe_ip[2],
                probe_ip[3],
            ];
            assert_eq!(&sa6[8..24], &expected_v4mapped);
        }
        darwin_freeaddrinfo(res_v4m);

        // darwin_gethostbyname resolves cached .local host in HOSTENT_TLS.
        let he = gethostbyname(c_host.as_ptr());
        assert!(!he.is_null());
        unsafe {
            assert_eq!((*he).h_addrtype, DARWIN_AF_INET);
            assert_eq!((*he).h_length, 4);
            let first = *(*he).h_addr_list;
            assert!(!first.is_null());
            assert_eq!(core::slice::from_raw_parts(first as *const u8, 4), &probe_ip);
        }

        // darwin_getnameinfo without NI_NUMERICHOST resolves reverse cached .local IP.
        let mut rev_sa = [0u8; 16];
        rev_sa[0] = 16;
        rev_sa[1] = DARWIN_AF_INET as u8;
        rev_sa[2..4].copy_from_slice(&80u16.to_be_bytes());
        rev_sa[4..8].copy_from_slice(&probe_ip);
        let mut rev_host = [0 as c_char; 128];
        let mut rev_serv = [0 as c_char; 32];
        assert_eq!(
            getnameinfo(
                rev_sa.as_ptr(),
                16,
                rev_host.as_mut_ptr(),
                rev_host.len() as u32,
                rev_serv.as_mut_ptr(),
                rev_serv.len() as u32,
                DARWIN_NI_NUMERICSERV,
            ),
            0
        );
        assert_eq!(
            unsafe { CStr::from_ptr(rev_host.as_ptr()) }.to_str().unwrap(),
            probe_host
        );
    }
}
