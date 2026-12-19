use super::*;
use core::mem::offset_of;
use std::ffi::CString;

#[test]
fn addrinfo_struct_field_offsets_match_darwin_and_linux() {
    assert_eq!(offset_of!(DarwinAddrInfo, ai_canonname), 0x18);
    assert_eq!(offset_of!(DarwinAddrInfo, ai_addr), 0x20);
    assert_eq!(offset_of!(DarwinAddrInfo, ai_next), 0x28);
    assert_eq!(offset_of!(LinuxAddrInfo, ai_addr), 0x18);
    assert_eq!(offset_of!(LinuxAddrInfo, ai_canonname), 0x20);
    assert_eq!(offset_of!(LinuxAddrInfo, ai_next), 0x28);
}

#[test]
fn getaddrinfo_returns_darwin_layout_and_sockaddr() {
    let host = CString::new("127.0.0.1").unwrap();
    let hints = DarwinAddrInfo {
        ai_flags: 0x0004, // AI_NUMERICHOST
        ai_family: DARWIN_AF_INET,
        ai_socktype: 1,
        ai_protocol: 0,
        ai_addrlen: 0,
        ai_canonname: core::ptr::null_mut(),
        ai_addr: core::ptr::null_mut(),
        ai_next: core::ptr::null_mut(),
    };
    let mut res: *mut DarwinAddrInfo = core::ptr::null_mut();
    let rc = darwin_getaddrinfo(
        host.as_ptr(),
        core::ptr::null(),
        &raw const hints,
        &raw mut res,
    );
    assert_eq!(rc, 0);
    assert!(!res.is_null());

    let node = unsafe { &*res };
    // Verify ai_addr is at +0x20 and points to a valid Darwin sockaddr_in
    let ai_addr_at_20 = unsafe { *((res as *const u8).add(0x20) as *const *const u8) };
    assert_eq!(ai_addr_at_20, node.ai_addr);
    assert!(!node.ai_addr.is_null());
    assert_eq!(node.ai_addrlen, 16);
    let sa = unsafe { core::slice::from_raw_parts(node.ai_addr, 16) };
    assert_eq!(sa[0], 16); // sin_len
    assert_eq!(sa[1], DARWIN_AF_INET as u8); // sin_family
    assert_eq!(&sa[4..8], &[127, 0, 0, 1]);

    darwin_freeaddrinfo(res);
}

#[test]
fn sockaddr_roundtrip_inet_and_inet6() {
    // AF_INET6: Darwin 30 <-> Linux 10
    let mut darwin_v6 = [0u8; 28];
    darwin_v6[0] = 28;
    darwin_v6[1] = DARWIN_AF_INET6 as u8;
    darwin_v6[2] = 0x26; // port high byte
    darwin_v6[3] = 0xb6; // port low byte
    darwin_v6[23] = 1; // ::1

    let mut linux_buf = [0u8; 128];
    let llen = darwin_sockaddr_to_linux(darwin_v6.as_ptr(), 28, &mut linux_buf);
    assert_eq!(llen, 28);
    assert_eq!(u16::from_ne_bytes([linux_buf[0], linux_buf[1]]) as c_int, LINUX_AF_INET6);
    assert_eq!(linux_buf[2], 0x26);
    assert_eq!(linux_buf[3], 0xb6);
    assert_eq!(linux_buf[23], 1);

    let mut back = [0u8; 28];
    let out_len = linux_sockaddr_to_darwin(linux_buf.as_ptr(), 28, back.as_mut_ptr(), 28);
    assert_eq!(out_len, 28);
    assert_eq!(back, darwin_v6);

    // AF_INET roundtrip
    let mut darwin_v4 = [0u8; 16];
    darwin_v4[0] = 16;
    darwin_v4[1] = DARWIN_AF_INET as u8;
    darwin_v4[4..8].copy_from_slice(&[192, 168, 10, 240]);
    let llen4 = darwin_sockaddr_to_linux(darwin_v4.as_ptr(), 16, &mut linux_buf);
    assert_eq!(llen4, 16);
    assert_eq!(u16::from_ne_bytes([linux_buf[0], linux_buf[1]]) as c_int, LINUX_AF_INET);
    let mut back4 = [0u8; 16];
    let out4 = linux_sockaddr_to_darwin(linux_buf.as_ptr(), 16, back4.as_mut_ptr(), 16);
    assert_eq!(out4, 16);
    assert_eq!(back4, darwin_v4);
}

#[test]
fn iff_flag_translation_maps_multicast_and_preserves_common_bits() {
    assert_eq!(linux_iff_to_darwin(0x1000), DARWIN_IFF_MULTICAST);
    assert_eq!(linux_iff_to_darwin(0x1000) & 0x1000, 0);
    assert_eq!(
        linux_iff_to_darwin(0x1 | 0x2 | 0x40 | 0x1000),
        DARWIN_IFF_UP | DARWIN_IFF_BROADCAST | DARWIN_IFF_RUNNING | DARWIN_IFF_MULTICAST
    );
    assert_eq!(
        linux_iff_to_darwin(0x1 | 0x8 | 0x40),
        DARWIN_IFF_UP | DARWIN_IFF_LOOPBACK | DARWIN_IFF_RUNNING
    );
}

#[test]
fn getifaddrs_returns_af_link_and_loopback_with_darwin_layout() {
    assert_eq!(core::mem::size_of::<DarwinIfAddrs>(), 56);
    assert_eq!(offset_of!(DarwinSockaddrDl, sdl_family), 1);
    assert_eq!(offset_of!(DarwinSockaddrDl, sdl_index), 2);
    assert_eq!(offset_of!(DarwinSockaddrDl, sdl_nlen), 5);
    assert_eq!(offset_of!(DarwinSockaddrDl, sdl_alen), 6);

    // Null pointer guard
    assert_eq!(darwin_getifaddrs(core::ptr::null_mut()), -1);

    // Inspect host list to know if any non-loopback UP interface carries Linux IFF_MULTICAST
    let mut host_multicast_ifaces: HashSet<String> = HashSet::new();
    let mut host_head: *mut LinuxIfAddrs = core::ptr::null_mut();
    assert_eq!(unsafe { host_getifaddrs(&raw mut host_head) }, 0);
    let mut hcur = host_head;
    while !hcur.is_null() {
        let hn = unsafe { &*hcur };
        if !hn.ifa_name.is_null()
            && (hn.ifa_flags & 0x1) != 0
            && (hn.ifa_flags & 0x8) == 0
            && (hn.ifa_flags & 0x1000) != 0
        {
            let name = unsafe { CStr::from_ptr(hn.ifa_name) }
                .to_string_lossy()
                .into_owned();
            host_multicast_ifaces.insert(name);
        }
        hcur = hn.ifa_next;
    }
    unsafe { host_freeifaddrs(host_head) };

    let mut head: *mut DarwinIfAddrs = core::ptr::null_mut();
    assert_eq!(darwin_getifaddrs(&raw mut head), 0);
    assert!(!head.is_null());

    let mut saw_af_link = false;
    let mut saw_lo_v4 = false;
    let mut cur = head;
    while !cur.is_null() {
        let n = unsafe { &*cur };
        assert!(!n.ifa_name.is_null());
        assert!(!n.ifa_addr.is_null());
        assert_eq!(n.ifa_flags & 0x1000, 0);

        let ifname_bytes = unsafe { CStr::from_ptr(n.ifa_name) }.to_bytes();
        let ifname_str = core::str::from_utf8(ifname_bytes).unwrap();
        if host_multicast_ifaces.contains(ifname_str) {
            assert_ne!(n.ifa_flags & DARWIN_IFF_MULTICAST, 0);
        }

        let sa_family = unsafe { *n.ifa_addr.add(1) };
        if sa_family == DARWIN_AF_LINK {
            saw_af_link = true;
            let sdl = unsafe { &*(n.ifa_addr as *const DarwinSockaddrDl) };
            assert_eq!(sdl.sdl_family, 18);
            assert_ne!(sdl.sdl_index, 0);
            assert!(sdl.sdl_nlen > 0);
            let nlen = sdl.sdl_nlen as usize;
            assert_eq!(&sdl.sdl_data[..nlen], &ifname_bytes[..nlen]);
            assert!(sdl.sdl_len >= 8 + sdl.sdl_nlen + sdl.sdl_alen);
        } else if sa_family == DARWIN_AF_INET as u8 {
            let sa = unsafe { core::slice::from_raw_parts(n.ifa_addr, 16) };
            assert_eq!(sa[0], 16);
            if &sa[4..8] == &[127, 0, 0, 1] {
                saw_lo_v4 = true;
                assert_ne!(n.ifa_flags & DARWIN_IFF_LOOPBACK, 0);
                assert!(!n.ifa_netmask.is_null());
                let nm = unsafe { core::slice::from_raw_parts(n.ifa_netmask, 16) };
                assert_eq!(nm[0], 16);
                assert_eq!(nm[1], DARWIN_AF_INET as u8);
                assert_eq!(&nm[4..8], &[255, 0, 0, 0]);
            }
        }
        cur = n.ifa_next;
    }

    assert!(saw_af_link);
    assert!(saw_lo_v4);

    darwin_freeifaddrs(head);
    darwin_freeifaddrs(core::ptr::null_mut());
}

#[test]
fn if_name_index_inet_addr_and_gethostbyname_work() {
    assert_eq!(darwin_if_nametoindex(core::ptr::null()), 0);
    assert!(darwin_if_indextoname(1, core::ptr::null_mut()).is_null());

    let lo_idx = darwin_if_nametoindex(c"lo".as_ptr());
    assert_ne!(lo_idx, 0);
    assert_eq!(darwin_if_nametoindex(c"lo0".as_ptr()), lo_idx);
    let mut name_buf = [0 as c_char; 64];
    let out_ptr = darwin_if_indextoname(lo_idx, name_buf.as_mut_ptr());
    assert_eq!(out_ptr, name_buf.as_mut_ptr());
    assert_eq!(unsafe { CStr::from_ptr(out_ptr) }.to_bytes(), b"lo");

    assert_eq!(darwin_inet_addr(core::ptr::null()), u32::MAX);
    assert_eq!(
        darwin_inet_addr(c"127.0.0.1".as_ptr()),
        0x7f00_0001u32.to_be()
    );

    assert!(darwin_gethostbyname(core::ptr::null()).is_null());
    let he = darwin_gethostbyname(c"127.0.0.1".as_ptr());
    assert!(!he.is_null());
    unsafe {
        assert_eq!((*he).h_addrtype, DARWIN_AF_INET);
        assert_eq!((*he).h_length, 4);
        assert!(!(*he).h_name.is_null());
        assert!(!(*he).h_aliases.is_null());
        assert!(!(*he).h_addr_list.is_null());
        let first_addr = *(*he).h_addr_list;
        assert!(!first_addr.is_null());
        assert_eq!(
            core::slice::from_raw_parts(first_addr as *const u8, 4),
            &[127, 0, 0, 1]
        );
    }
}

#[test]
fn gethostbyname_is_thread_safe_and_tls_isolated() {
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
    let mut handles = Vec::new();

    for tid in 0..8u8 {
        let b = barrier.clone();
        handles.push(std::thread::spawn(move || {
            let last_octet = tid + 1;
            let ip_str = format!("127.0.0.{last_octet}");
            let c_ip = CString::new(ip_str.as_str()).unwrap();
            let expected_addr = [127u8, 0, 0, last_octet];

            let first_he = darwin_gethostbyname(c_ip.as_ptr());
            assert!(!first_he.is_null());

            // Wait until all threads have populated their TLS hostent, then verify no cross-thread clobbering.
            b.wait();
            unsafe {
                assert_eq!(
                    CStr::from_ptr((*first_he).h_name).to_bytes(),
                    ip_str.as_bytes()
                );
                let addr_ptr = *(*first_he).h_addr_list;
                assert!(!addr_ptr.is_null());
                assert_eq!(
                    core::slice::from_raw_parts(addr_ptr as *const u8, 4),
                    &expected_addr
                );
            }

            for _ in 0..200 {
                let he = darwin_gethostbyname(c_ip.as_ptr());
                assert!(!he.is_null());
                unsafe {
                    assert_eq!((*he).h_addrtype, DARWIN_AF_INET);
                    assert_eq!((*he).h_length, 4);
                    assert!(!(*he).h_name.is_null());
                    assert_eq!(
                        CStr::from_ptr((*he).h_name).to_bytes(),
                        ip_str.as_bytes()
                    );
                    assert!(!(*he).h_addr_list.is_null());
                    let addr_ptr = *(*he).h_addr_list;
                    assert!(!addr_ptr.is_null());
                    assert_eq!(
                        core::slice::from_raw_parts(addr_ptr as *const u8, 4),
                        &expected_addr
                    );
                }
            }
        }));
    }

    for h in handles {
        h.join().unwrap();
    }
}

#[test]
fn gss_oid_set_and_tcp_keepalive_sockopt_work() {
    let mut syms = HashMap::new();
    register_symbols(&mut syms);
    for sym in [
        "_gss_create_empty_oid_set",
        "_gss_add_oid_set_member",
        "_gss_release_oid_set",
        "_gss_inquire_cred",
        "_gss_display_name",
    ] {
        assert_ne!(syms.get(sym).copied().unwrap_or(0), 0, "missing {sym}");
    }

    let mut minor = 99u32;
    let mut set: *mut c_void = core::ptr::null_mut();
    assert_eq!(
        darwin_gss_create_empty_oid_set(&raw mut minor, &raw mut set),
        GSS_S_COMPLETE
    );
    assert_eq!(minor, 0);
    assert!(!set.is_null());

    assert_eq!(
        darwin_gss_add_oid_set_member(
            &raw mut minor,
            &raw const GSS_C_NT_HOSTBASED_SERVICE_OID_DESC,
            &raw mut set,
        ),
        GSS_S_COMPLETE
    );
    unsafe {
        let desc = &*(set as *const GssOidSetDesc);
        assert_eq!(desc.count, 1);
        assert!(!desc.elements.is_null());
        assert_eq!((*desc.elements).length, 10);
    }
    assert_eq!(
        darwin_gss_release_oid_set(&raw mut minor, &raw mut set),
        GSS_S_COMPLETE
    );
    assert!(set.is_null());

    assert_eq!(
        darwin_gss_inquire_cred(
            &raw mut minor,
            core::ptr::null(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        ),
        GSS_S_FAILURE
    );
    assert_eq!(
        darwin_gss_display_name(
            &raw mut minor,
            core::ptr::null(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        ),
        GSS_S_FAILURE
    );

    assert_eq!(translate_sockopt(DARWIN_IPPROTO_TCP, 0x10), (6, 4));
}

#[test]
fn inet_ntoa_formats_ipv4_network_order() {
    let addr_loopback = u32::from_ne_bytes([127, 0, 0, 1]);
    let s1 = unsafe { CStr::from_ptr(darwin_inet_ntoa(addr_loopback)) }
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(s1, "127.0.0.1");

    let addr_lan = u32::from_ne_bytes([10, 165, 13, 117]);
    let s2 = unsafe { CStr::from_ptr(darwin_inet_ntoa(addr_lan)) }
        .to_str()
        .unwrap()
        .to_string();
    assert_eq!(s2, "10.165.13.117");
}

#[test]
fn getifaddrs_ipv4_entries_always_have_non_null_dstaddr() {
    let mut head: *mut DarwinIfAddrs = core::ptr::null_mut();
    assert_eq!(darwin_getifaddrs(&raw mut head), 0);
    assert!(!head.is_null());

    let mut saw_loopback = false;
    let mut cur = head;
    while !cur.is_null() {
        let n = unsafe { &*cur };
        if !n.ifa_addr.is_null() && unsafe { *n.ifa_addr.add(1) } == DARWIN_AF_INET as u8 {
            assert!(
                !n.ifa_dstaddr.is_null(),
                "AF_INET entry must have non-null ifa_dstaddr"
            );
            let dst = unsafe { core::slice::from_raw_parts(n.ifa_dstaddr, 16) };
            assert_eq!(dst[0], 16);
            assert_eq!(dst[1], DARWIN_AF_INET as u8);
            let ip = unsafe { core::slice::from_raw_parts(n.ifa_addr.add(4), 4) };
            if ip == [127, 0, 0, 1] {
                saw_loopback = true;
                assert_eq!(&dst[4..8], &[127, 0, 0, 1]);
            }
        }
        cur = n.ifa_next;
    }
    darwin_freeifaddrs(head);
    assert!(saw_loopback, "expected 127.0.0.1 loopback entry");
}

#[test]
fn sendmsg_and_recvmsg_roundtrip_udp_loopback() {
    assert_eq!(core::mem::size_of::<DarwinMsghdr>(), 48);
    assert_eq!(core::mem::size_of::<LinuxMsghdr>(), 56);

    #[repr(C)]
    struct IoVec {
        iov_base: *mut c_void,
        iov_len: usize,
    }

    let rx = darwin_socket(DARWIN_AF_INET, 2 /* SOCK_DGRAM */, 0);
    let tx = darwin_socket(DARWIN_AF_INET, 2 /* SOCK_DGRAM */, 0);
    assert!(rx >= 0 && tx >= 0);

    let mut bind_addr = [0u8; 16];
    bind_addr[0] = 16;
    bind_addr[1] = DARWIN_AF_INET as u8;
    bind_addr[4..8].copy_from_slice(&[127, 0, 0, 1]);
    assert_eq!(darwin_bind(rx, bind_addr.as_ptr(), 16), 0);

    let mut dest_addr = [0u8; 16];
    let mut dlen: u32 = 16;
    assert_eq!(darwin_getsockname(rx, dest_addr.as_mut_ptr(), &raw mut dlen), 0);

    let payload = b"artnet-test";
    let mut tx_iov = IoVec {
        iov_base: payload.as_ptr() as *mut c_void,
        iov_len: payload.len(),
    };
    let smsg = DarwinMsghdr {
        msg_name: dest_addr.as_mut_ptr() as *mut c_void,
        msg_namelen: 16,
        _pad0: 0,
        msg_iov: (&raw mut tx_iov) as *mut c_void,
        msg_iovlen: 1,
        _pad1: 0,
        msg_control: core::ptr::null_mut(),
        msg_controllen: 0,
        msg_flags: 0,
    };
    assert_eq!(darwin_sendmsg(tx, &raw const smsg, 0), payload.len() as isize);

    let mut rx_buf = [0u8; 32];
    let mut rx_iov = IoVec {
        iov_base: rx_buf.as_mut_ptr() as *mut c_void,
        iov_len: rx_buf.len(),
    };
    let mut src_addr = [0u8; 16];
    let mut rmsg = DarwinMsghdr {
        msg_name: src_addr.as_mut_ptr() as *mut c_void,
        msg_namelen: 16,
        _pad0: 0,
        msg_iov: (&raw mut rx_iov) as *mut c_void,
        msg_iovlen: 1,
        _pad1: 0,
        msg_control: core::ptr::null_mut(),
        msg_controllen: 0,
        msg_flags: 0,
    };
    let got = darwin_recvmsg(rx, &raw mut rmsg, 0);
    assert_eq!(got, payload.len() as isize);
    assert_eq!(&rx_buf[..payload.len()], payload);
    assert_eq!(src_addr[0], 16);
    assert_eq!(src_addr[1], DARWIN_AF_INET as u8);
    assert_eq!(&src_addr[4..8], &[127, 0, 0, 1]);

    unsafe extern "C" {
        fn close(fd: c_int) -> c_int;
    }
    unsafe {
        close(rx);
        close(tx);
    }
}

#[test]
fn unix_socket_translates_vfs_and_exceeds_sun_path_limit() {
    let base = std::env::temp_dir().join(format!(
        "macrun_uds_long_prefix_path_exceeding_108_byte_sun_path_limit_{}",
        std::process::id()
    ));
    let app_sup = base.join("Users/user/Library/Application Support/Resolume Arena");
    std::fs::create_dir_all(&app_sup).unwrap();

    let prev_root = darwin_sys::vfs::get_prefix_macos_root();
    darwin_sys::vfs::set_prefix_macos_root(Some(base.to_str().unwrap()));

    let virt_sock = "/Users/user/Library/Application Support/Resolume Arena/rest-api.sock";
    let expected_host = app_sup.join("rest-api.sock");
    assert!(
        expected_host.to_string_lossy().len() > 115,
        "expected translated path > 115 bytes, got {}: {}",
        expected_host.to_string_lossy().len(),
        expected_host.display()
    );
    let _ = std::fs::remove_file(&expected_host);

    let mut addr = [0u8; 106];
    let vb = virt_sock.as_bytes();
    assert!(vb.len() < 104);
    addr[0] = (2 + vb.len() + 1) as u8;
    addr[1] = DARWIN_AF_UNIX as u8;
    addr[2..2 + vb.len()].copy_from_slice(vb);
    let addrlen = (2 + vb.len() + 1) as u32;

    let srv = darwin_socket(DARWIN_AF_UNIX, 1 /* SOCK_STREAM */, 0);
    let cli = darwin_socket(DARWIN_AF_UNIX, 1 /* SOCK_STREAM */, 0);
    assert!(srv >= 0 && cli >= 0);

    let brc = darwin_bind(srv, addr.as_ptr(), addrlen);
    assert_eq!(brc, 0, "darwin_bind failed for long VFS AF_UNIX path");
    assert!(expected_host.exists(), "socket inode must exist at translated path");

    unsafe extern "C" {
        fn listen(fd: c_int, backlog: c_int) -> c_int;
        fn close(fd: c_int) -> c_int;
    }
    assert_eq!(unsafe { listen(srv, 1) }, 0);
    let crc = darwin_connect(cli, addr.as_ptr(), addrlen);
    assert_eq!(crc, 0, "darwin_connect failed for long VFS AF_UNIX path");

    unsafe {
        close(cli);
        close(srv);
    }
    darwin_sys::vfs::set_prefix_macos_root(prev_root.as_deref());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn socketpair_creates_pollable_unix_pair() {
    let mut fds = [-1i32; 2];
    assert_eq!(darwin_socketpair(DARWIN_AF_UNIX, 1, 0, fds.as_mut_ptr()), 0);
    assert!(fds[0] >= 0 && fds[1] >= 0 && fds[0] != fds[1]);

    let mut pfd = DarwinPollFd {
        fd: fds[1],
        events: 0x0001, // POLLIN
        revents: 0,
    };
    assert_eq!(darwin_poll(&raw mut pfd, 1, 0), 0);
    assert_eq!(pfd.revents & 0x0020, 0, "socketpair fd must not return POLLNVAL");

    let byte: u8 = 0x42;
    assert_eq!(
        darwin_send(fds[0], (&raw const byte) as *const c_void, 1, 0),
        1
    );
    pfd.revents = 0;
    assert_eq!(darwin_poll(&raw mut pfd, 1, 100), 1);
    assert_ne!(pfd.revents & 0x0001, 0, "expected POLLIN after write");

    unsafe extern "C" {
        fn close(fd: c_int) -> c_int;
    }
    unsafe {
        close(fds[0]);
        close(fds[1]);
    }
}
