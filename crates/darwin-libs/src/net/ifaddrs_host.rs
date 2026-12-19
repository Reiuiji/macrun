use super::*;

pub(super) enum IfAddrOwnedBlock {
    Node(*mut DarwinIfAddrs),
    Bytes(*mut [u8]),
    SockaddrDl(*mut DarwinSockaddrDl),
}

pub(super) struct OwnedIfAddrsList(Vec<IfAddrOwnedBlock>);

unsafe impl Send for OwnedIfAddrsList {}

impl Drop for OwnedIfAddrsList {
    fn drop(&mut self) {
        for block in self.0.drain(..) {
            unsafe {
                match block {
                    IfAddrOwnedBlock::Node(p) => drop(Box::from_raw(p)),
                    IfAddrOwnedBlock::Bytes(p) => drop(Box::from_raw(p)),
                    IfAddrOwnedBlock::SockaddrDl(p) => drop(Box::from_raw(p)),
                }
            }
        }
    }
}

pub(super) fn ifaddrs_owned() -> &'static Mutex<HashMap<usize, OwnedIfAddrsList>> {
    pub(super) static OWNED: OnceLock<Mutex<HashMap<usize, OwnedIfAddrsList>>> = OnceLock::new();
    OWNED.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn alloc_owned_bytes(buf: Vec<u8>, blocks: &mut Vec<IfAddrOwnedBlock>) -> *mut u8 {
    let raw: *mut [u8] = Box::into_raw(buf.into_boxed_slice());
    blocks.push(IfAddrOwnedBlock::Bytes(raw));
    raw as *mut u8
}

pub extern "C" fn darwin_getifaddrs(ifap: *mut *mut DarwinIfAddrs) -> c_int {
    if ifap.is_null() {
        crate::set_darwin_errno(darwin_abi::errno::DARWIN_EINVAL);
        return -1;
    }
    unsafe { *ifap = core::ptr::null_mut() };

    let mut linux_head: *mut LinuxIfAddrs = core::ptr::null_mut();
    let rc = unsafe { host_getifaddrs(&raw mut linux_head) };
    if rc != 0 {
        crate::sync_errno_from_host();
        return -1;
    }

    let mut owned_blocks: Vec<IfAddrOwnedBlock> = Vec::new();
    let mut head: *mut DarwinIfAddrs = core::ptr::null_mut();
    let mut tail_next: *mut *mut DarwinIfAddrs = &raw mut head;

    let mut cur = linux_head;
    while !cur.is_null() {
        let node = unsafe { &*cur };
        cur = node.ifa_next;

        if node.ifa_name.is_null() || node.ifa_addr.is_null() {
            continue;
        }

        let name_bytes = unsafe { CStr::from_ptr(node.ifa_name) }.to_bytes();
        let linux_sa_family = unsafe { u16::from_ne_bytes([*node.ifa_addr, *node.ifa_addr.add(1)]) };
        let darwin_flags = linux_iff_to_darwin(node.ifa_flags);

        let (d_addr, d_netmask, d_dstaddr) = match linux_sa_family {
            LINUX_AF_PACKET => {
                let sll =
                    unsafe { core::ptr::read_unaligned(node.ifa_addr as *const LinuxSockaddrLl) };
                let halen = (sll.sll_halen as usize).min(8);
                let sdl_type: u8 = match sll.sll_hatype {
                    772 => 24, // ARPHRD_LOOPBACK -> IFT_LOOP
                    1 => 6,    // ARPHRD_ETHER -> IFT_ETHER
                    _ => 1,    // IFT_OTHER
                };
                let ifindex = if sll.sll_ifindex > 0 {
                    sll.sll_ifindex as u16
                } else {
                    unsafe { host_if_nametoindex(node.ifa_name) as u16 }
                };
                let nlen = name_bytes.len().min(32);
                let alen = halen.min(46 - nlen);
                let mut sdl = DarwinSockaddrDl {
                    sdl_len: (8 + nlen + alen) as u8,
                    sdl_family: DARWIN_AF_LINK,
                    sdl_index: ifindex,
                    sdl_type,
                    sdl_nlen: nlen as u8,
                    sdl_alen: alen as u8,
                    sdl_slen: 0,
                    sdl_data: [0u8; 46],
                };
                sdl.sdl_data[..nlen].copy_from_slice(&name_bytes[..nlen]);
                sdl.sdl_data[nlen..nlen + alen].copy_from_slice(&sll.sll_addr[..alen]);

                let sdl_ptr = Box::into_raw(Box::new(sdl));
                owned_blocks.push(IfAddrOwnedBlock::SockaddrDl(sdl_ptr));
                (
                    sdl_ptr as *mut u8,
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                )
            }
            f if f == LINUX_AF_INET as u16 || f == LINUX_AF_INET6 as u16 => {
                let addr_size: usize = if f == LINUX_AF_INET as u16 { 16 } else { 28 };
                let addr_ptr = alloc_owned_bytes(vec![0u8; addr_size], &mut owned_blocks);
                linux_sockaddr_to_darwin(node.ifa_addr, addr_size as u32, addr_ptr, addr_size);

                let nm_ptr = if !node.ifa_netmask.is_null() {
                    let nm_fam = unsafe {
                        u16::from_ne_bytes([*node.ifa_netmask, *node.ifa_netmask.add(1)])
                    };
                    if nm_fam == LINUX_AF_INET as u16 || nm_fam == LINUX_AF_INET6 as u16 {
                        let nm_size: usize = if nm_fam == LINUX_AF_INET as u16 { 16 } else { 28 };
                        let buf = alloc_owned_bytes(vec![0u8; nm_size], &mut owned_blocks);
                        linux_sockaddr_to_darwin(
                            node.ifa_netmask,
                            nm_size as u32,
                            buf,
                            nm_size,
                        );
                        buf
                    } else if nm_fam == 0 {
                        // AF_UNSPEC netmask: copy raw mask bytes using parent address family.
                        if f == LINUX_AF_INET as u16 {
                            let buf = alloc_owned_bytes(vec![0u8; 16], &mut owned_blocks);
                            unsafe {
                                *buf = 16;
                                *buf.add(1) = DARWIN_AF_INET as u8;
                                core::ptr::copy_nonoverlapping(
                                    node.ifa_netmask.add(4),
                                    buf.add(4),
                                    4,
                                );
                            }
                            buf
                        } else {
                            let buf = alloc_owned_bytes(vec![0u8; 28], &mut owned_blocks);
                            unsafe {
                                *buf = 28;
                                *buf.add(1) = DARWIN_AF_INET6 as u8;
                                core::ptr::copy_nonoverlapping(
                                    node.ifa_netmask.add(8),
                                    buf.add(8),
                                    16,
                                );
                            }
                            buf
                        }
                    } else {
                        core::ptr::null_mut()
                    }
                } else {
                    core::ptr::null_mut()
                };

                let dst_ptr = if !node.ifa_ifu.is_null() {
                    let ifu_fam =
                        unsafe { u16::from_ne_bytes([*node.ifa_ifu, *node.ifa_ifu.add(1)]) };
                    if ifu_fam == LINUX_AF_INET as u16 || ifu_fam == LINUX_AF_INET6 as u16 {
                        let dst_size: usize = if ifu_fam == LINUX_AF_INET as u16 {
                            16
                        } else {
                            28
                        };
                        let buf = alloc_owned_bytes(vec![0u8; dst_size], &mut owned_blocks);
                        linux_sockaddr_to_darwin(node.ifa_ifu, dst_size as u32, buf, dst_size);
                        buf
                    } else {
                        core::ptr::null_mut()
                    }
                } else {
                    core::ptr::null_mut()
                };

                // JUCE's IPAddress::findAllAddresses unconditionally reads
                // `((sockaddr_in*)ifa->ifa_dstaddr)->sin_addr` for every AF_INET entry.
                let dst_ptr = if dst_ptr.is_null() && f == LINUX_AF_INET as u16 {
                    let buf = alloc_owned_bytes(vec![0u8; 16], &mut owned_blocks);
                    unsafe {
                        *buf = 16;
                        *buf.add(1) = DARWIN_AF_INET as u8;
                        if (node.ifa_flags & 0x8) != 0 {
                            // IFF_LOOPBACK: mirror the interface address (e.g. 127.0.0.1).
                            core::ptr::copy_nonoverlapping(addr_ptr.add(4), buf.add(4), 4);
                        } else if !nm_ptr.is_null() {
                            for i in 0..4 {
                                let ip = *addr_ptr.add(4 + i);
                                let mask = *nm_ptr.add(4 + i);
                                *buf.add(4 + i) = ip | !mask;
                            }
                        } else {
                            // INADDR_NONE fallback (explicitly checked by JUCE).
                            core::ptr::write_bytes(buf.add(4), 0xFF, 4);
                        }
                    }
                    buf
                } else {
                    dst_ptr
                };

                (addr_ptr, nm_ptr, dst_ptr)
            }
            _ => continue,
        };

        let mut name_buf = Vec::with_capacity(name_bytes.len() + 1);
        name_buf.extend_from_slice(name_bytes);
        name_buf.push(0);
        let d_name = alloc_owned_bytes(name_buf, &mut owned_blocks) as *mut c_char;

        let d_node = Box::into_raw(Box::new(DarwinIfAddrs {
            ifa_next: core::ptr::null_mut(),
            ifa_name: d_name,
            ifa_flags: darwin_flags,
            _pad0: 0,
            ifa_addr: d_addr,
            ifa_netmask: d_netmask,
            ifa_dstaddr: d_dstaddr,
            ifa_data: core::ptr::null_mut(),
        }));
        owned_blocks.push(IfAddrOwnedBlock::Node(d_node));

        unsafe {
            *tail_next = d_node;
            tail_next = &raw mut (*d_node).ifa_next;
        }
    }

    if !linux_head.is_null() {
        unsafe { host_freeifaddrs(linux_head) };
    }

    if !head.is_null() {
        ifaddrs_owned()
            .lock()
            .unwrap()
            .insert(head as usize, OwnedIfAddrsList(owned_blocks));
    }

    unsafe { *ifap = head };
    0
}

pub extern "C" fn darwin_freeifaddrs(ifa: *mut DarwinIfAddrs) {
    if ifa.is_null() {
        return;
    }
    let removed = ifaddrs_owned().lock().unwrap().remove(&(ifa as usize));
    drop(removed);
}

pub extern "C" fn darwin_if_nametoindex(ifname: *const c_char) -> u32 {
    if ifname.is_null() {
        crate::set_darwin_errno(darwin_abi::errno::DARWIN_EINVAL);
        return 0;
    }
    let mut idx = unsafe { host_if_nametoindex(ifname) };
    if idx == 0 && unsafe { CStr::from_ptr(ifname) }.to_bytes() == b"lo0" {
        idx = unsafe { host_if_nametoindex(c"lo".as_ptr()) };
    }
    if idx == 0 {
        crate::sync_errno_from_host();
    }
    idx
}

pub extern "C" fn darwin_if_indextoname(ifindex: u32, ifname: *mut c_char) -> *mut c_char {
    if ifname.is_null() {
        crate::set_darwin_errno(darwin_abi::errno::DARWIN_EINVAL);
        return core::ptr::null_mut();
    }
    let res = unsafe { host_if_indextoname(ifindex, ifname) };
    if res.is_null() {
        crate::sync_errno_from_host();
    }
    res
}

pub extern "C" fn darwin_inet_addr(cp: *const c_char) -> u32 {
    if cp.is_null() {
        return u32::MAX;
    }
    unsafe { host_inet_addr(cp) }
}

pub extern "C" fn darwin_inet_ntoa(in_addr: u32) -> *mut c_char {
    use std::cell::RefCell;
    thread_local! {
        static BUF: RefCell<[u8; 32]> = const { RefCell::new([0u8; 32]) };
    }
    let [a, b, c, d] = in_addr.to_ne_bytes();
    let s = format!("{a}.{b}.{c}.{d}\0");
    BUF.with(|cell| {
        let mut arr = cell.borrow_mut();
        let bytes = s.as_bytes();
        let len = bytes.len().min(arr.len());
        arr[..len].copy_from_slice(&bytes[..len]);
        arr.as_mut_ptr() as *mut c_char
    })
}

pub(super) struct ThreadLocalHostent {
    pub(super) hostent: *mut DarwinHostent,
    pub(super) bytes: Vec<*mut [u8]>,
    pub(super) ptr_arrays: Vec<*mut [*mut c_char]>,
}

impl Drop for ThreadLocalHostent {
    fn drop(&mut self) {
        unsafe {
            if !self.hostent.is_null() {
                drop(Box::from_raw(self.hostent));
            }
            for p in self.ptr_arrays.drain(..) {
                drop(Box::from_raw(p));
            }
            for b in self.bytes.drain(..) {
                drop(Box::from_raw(b));
            }
        }
    }
}

thread_local! {
    pub(super) static HOSTENT_TLS: RefCell<Option<ThreadLocalHostent>> = const { RefCell::new(None) };
}

pub(super) fn copy_cstr_owned(src: *const c_char, bytes_out: &mut Vec<*mut [u8]>) -> *mut c_char {
    if src.is_null() {
        return core::ptr::null_mut();
    }
    let slice = unsafe { CStr::from_ptr(src) }.to_bytes_with_nul();
    let raw: *mut [u8] = Box::into_raw(slice.to_vec().into_boxed_slice());
    bytes_out.push(raw);
    raw as *mut c_char
}

pub(super) fn store_tls_hostent(
    name_bytes: &[u8],
    aliases: &[&[u8]],
    darwin_addrtype: c_int,
    addr_len: c_int,
    addrs: &[&[u8]],
) -> *mut DarwinHostent {
    let mut bytes_owned: Vec<*mut [u8]> = Vec::new();
    let mut ptr_arrays_owned: Vec<*mut [*mut c_char]> = Vec::new();

    let alloc_cbytes = |src: &[u8], owned: &mut Vec<*mut [u8]>| -> *mut c_char {
        let mut v = Vec::with_capacity(src.len() + 1);
        v.extend_from_slice(src);
        if !src.ends_with(&[0]) {
            v.push(0);
        }
        let raw: *mut [u8] = Box::into_raw(v.into_boxed_slice());
        owned.push(raw);
        raw as *mut c_char
    };

    let h_name = alloc_cbytes(name_bytes, &mut bytes_owned);

    let mut aliases_vec: Vec<*mut c_char> = Vec::with_capacity(aliases.len() + 1);
    for a in aliases {
        aliases_vec.push(alloc_cbytes(a, &mut bytes_owned));
    }
    aliases_vec.push(core::ptr::null_mut());
    let aliases_raw: *mut [*mut c_char] = Box::into_raw(aliases_vec.into_boxed_slice());
    ptr_arrays_owned.push(aliases_raw);
    let h_aliases = aliases_raw as *mut *mut c_char;

    let mut addrs_vec: Vec<*mut c_char> = Vec::with_capacity(addrs.len() + 1);
    for addr in addrs {
        let raw: *mut [u8] = Box::into_raw(addr.to_vec().into_boxed_slice());
        bytes_owned.push(raw);
        addrs_vec.push(raw as *mut c_char);
    }
    addrs_vec.push(core::ptr::null_mut());
    let addrs_raw: *mut [*mut c_char] = Box::into_raw(addrs_vec.into_boxed_slice());
    ptr_arrays_owned.push(addrs_raw);
    let h_addr_list = addrs_raw as *mut *mut c_char;

    let hostent_ptr = Box::into_raw(Box::new(DarwinHostent {
        h_name,
        h_aliases,
        h_addrtype: darwin_addrtype,
        h_length: addr_len,
        h_addr_list,
    }));

    HOSTENT_TLS.with(|cell| {
        *cell.borrow_mut() = Some(ThreadLocalHostent {
            hostent: hostent_ptr,
            bytes: bytes_owned,
            ptr_arrays: ptr_arrays_owned,
        });
    });

    hostent_ptr
}

pub extern "C" fn darwin_gethostbyname(name: *const c_char) -> *mut DarwinHostent {
    if name.is_null() {
        return core::ptr::null_mut();
    }

    if let Ok(name_str) = unsafe { CStr::from_ptr(name) }.to_str() {
        if is_mdns_local_host(name_str) {
            let (v4s, _v6s) = crate::mdns::resolve_local_hostname(name_str, 300);
            if !v4s.is_empty() {
                let canon = name_str.trim().trim_end_matches('.').to_ascii_lowercase();
                let addr_slices: Vec<&[u8]> = v4s.iter().map(|a| a.as_slice()).collect();
                return store_tls_hostent(canon.as_bytes(), &[], DARWIN_AF_INET, 4, &addr_slices);
            }
        }
    }

    const LINUX_ERANGE: c_int = 34;
    const MAX_HOSTENT_BUF: usize = 1024 * 1024;

    let mut ret = LinuxHostent {
        h_name: core::ptr::null_mut(),
        h_aliases: core::ptr::null_mut(),
        h_addrtype: 0,
        h_length: 0,
        h_addr_list: core::ptr::null_mut(),
    };
    let mut scratch = vec![0u8; 1024];
    let mut result: *mut LinuxHostent = core::ptr::null_mut();
    let mut h_err: c_int = 0;

    loop {
        let rc = unsafe {
            host_gethostbyname_r(
                name,
                &raw mut ret,
                scratch.as_mut_ptr() as *mut c_char,
                scratch.len(),
                &raw mut result,
                &raw mut h_err,
            )
        };
        if rc == LINUX_ERANGE {
            let next_len = scratch.len().saturating_mul(2);
            if next_len > MAX_HOSTENT_BUF {
                return core::ptr::null_mut();
            }
            scratch.resize(next_len, 0);
            result = core::ptr::null_mut();
            continue;
        }
        if rc != 0 || result.is_null() {
            return core::ptr::null_mut();
        }
        break;
    }

    let src = unsafe { &*result };
    let mut bytes_owned: Vec<*mut [u8]> = Vec::new();
    let mut ptr_arrays_owned: Vec<*mut [*mut c_char]> = Vec::new();

    let h_name = copy_cstr_owned(src.h_name, &mut bytes_owned);

    let mut aliases_vec: Vec<*mut c_char> = Vec::new();
    if !src.h_aliases.is_null() {
        let mut i = 0usize;
        loop {
            let p = unsafe { *src.h_aliases.add(i) };
            if p.is_null() {
                break;
            }
            aliases_vec.push(copy_cstr_owned(p, &mut bytes_owned));
            i += 1;
        }
    }
    aliases_vec.push(core::ptr::null_mut());
    let aliases_raw: *mut [*mut c_char] = Box::into_raw(aliases_vec.into_boxed_slice());
    ptr_arrays_owned.push(aliases_raw);
    let h_aliases = aliases_raw as *mut *mut c_char;

    let mut addrs_vec: Vec<*mut c_char> = Vec::new();
    if !src.h_addr_list.is_null() && src.h_length > 0 {
        let addr_len = src.h_length as usize;
        let mut i = 0usize;
        loop {
            let p = unsafe { *src.h_addr_list.add(i) };
            if p.is_null() {
                break;
            }
            let addr_slice = unsafe { core::slice::from_raw_parts(p as *const u8, addr_len) };
            let raw: *mut [u8] = Box::into_raw(addr_slice.to_vec().into_boxed_slice());
            bytes_owned.push(raw);
            addrs_vec.push(raw as *mut c_char);
            i += 1;
        }
    }
    addrs_vec.push(core::ptr::null_mut());
    let addrs_raw: *mut [*mut c_char] = Box::into_raw(addrs_vec.into_boxed_slice());
    ptr_arrays_owned.push(addrs_raw);
    let h_addr_list = addrs_raw as *mut *mut c_char;

    let hostent_ptr = Box::into_raw(Box::new(DarwinHostent {
        h_name,
        h_aliases,
        h_addrtype: linux_af_to_darwin(src.h_addrtype),
        h_length: src.h_length,
        h_addr_list,
    }));

    HOSTENT_TLS.with(|cell| {
        *cell.borrow_mut() = Some(ThreadLocalHostent {
            hostent: hostent_ptr,
            bytes: bytes_owned,
            ptr_arrays: ptr_arrays_owned,
        });
    });

    hostent_ptr
}

pub extern "C" fn darwin_res_9_ninit(_statp: *mut c_void) -> c_int {
    -1
}

pub extern "C" fn darwin_res_9_noop(_statp: *mut c_void) {}

pub extern "C" fn darwin_res_9_getservers(
    _statp: *mut c_void,
    _set: *mut c_void,
    _cnt: c_int,
) -> c_int {
    0
}

pub extern "C" fn darwin_res_9_setservers(
    _statp: *mut c_void,
    _set: *const c_void,
    _cnt: c_int,
) {
}

pub extern "C" fn darwin_res_9_fail() -> c_int {
    -1
}

pub(super) static mut DARWIN_RES_STATE: [u8; 1024] = [0u8; 1024];
