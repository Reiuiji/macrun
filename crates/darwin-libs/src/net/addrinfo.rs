use super::*;

pub(super) fn build_mdns_addrinfo_list(
    node_str: &str,
    ai_flags: c_int,
    req_socktype: c_int,
    req_protocol: c_int,
    port: u16,
    v4s: &[[u8; 4]],
    v6s: &[[u8; 16]],
    res: *mut *mut DarwinAddrInfo,
) -> c_int {
    let mut sock_protos: [(c_int, c_int); 2] = [(0, 0); 2];
    let sp_count = if req_socktype == 0 {
        if req_protocol == DARWIN_IPPROTO_TCP {
            sock_protos[0] = (1, DARWIN_IPPROTO_TCP);
            1
        } else if req_protocol == 17 {
            sock_protos[0] = (2, 17);
            1
        } else if req_protocol == 0 {
            sock_protos[0] = (1, DARWIN_IPPROTO_TCP);
            sock_protos[1] = (2, 17);
            2
        } else {
            sock_protos[0] = (1, req_protocol);
            1
        }
    } else {
        let proto = if req_protocol != 0 {
            req_protocol
        } else if req_socktype == 1 {
            DARWIN_IPPROTO_TCP
        } else if req_socktype == 2 {
            17
        } else {
            0
        };
        sock_protos[0] = (req_socktype, proto);
        1
    };

    let canon_name = if (ai_flags & DARWIN_AI_CANONNAME) != 0 {
        Some(node_str.trim().trim_end_matches('.').to_ascii_lowercase())
    } else {
        None
    };

    let mut head: *mut DarwinAddrInfo = core::ptr::null_mut();
    let mut tail_next: *mut *mut DarwinAddrInfo = &raw mut head;
    let port_be = port.to_be_bytes();

    let alloc_node = |family: c_int,
                      addrlen: u32,
                      socktype: c_int,
                      protocol: c_int,
                      write_sa: &dyn Fn(*mut u8),
                      canon: Option<&str>,
                      head_ptr: *mut DarwinAddrInfo|
     -> Result<*mut DarwinAddrInfo, c_int> {
        let d_node =
            unsafe { calloc(1, core::mem::size_of::<DarwinAddrInfo>()) } as *mut DarwinAddrInfo;
        if d_node.is_null() {
            darwin_freeaddrinfo(head_ptr);
            return Err(LINUX_EAI_MEMORY);
        }
        let d_addr = unsafe { calloc(1, addrlen as usize) } as *mut u8;
        if d_addr.is_null() {
            unsafe {
                free(d_node as *mut c_void);
                darwin_freeaddrinfo(head_ptr);
            }
            return Err(LINUX_EAI_MEMORY);
        }
        write_sa(d_addr);
        let d_canon = if let Some(cn) = canon {
            let b = cn.as_bytes();
            let buf = unsafe { calloc(1, b.len() + 1) } as *mut c_char;
            if buf.is_null() {
                unsafe {
                    free(d_addr as *mut c_void);
                    free(d_node as *mut c_void);
                    darwin_freeaddrinfo(head_ptr);
                }
                return Err(LINUX_EAI_MEMORY);
            }
            unsafe {
                core::ptr::copy_nonoverlapping(b.as_ptr(), buf as *mut u8, b.len());
            }
            buf
        } else {
            core::ptr::null_mut()
        };
        unsafe {
            (*d_node).ai_flags = ai_flags;
            (*d_node).ai_family = family;
            (*d_node).ai_socktype = socktype;
            (*d_node).ai_protocol = protocol;
            (*d_node).ai_addrlen = addrlen;
            (*d_node).ai_canonname = d_canon;
            (*d_node).ai_addr = d_addr;
            (*d_node).ai_next = core::ptr::null_mut();
        }
        Ok(d_node)
    };

    for &ip4 in v4s {
        for &(socktype, protocol) in &sock_protos[..sp_count] {
            let canon = if head.is_null() {
                canon_name.as_deref()
            } else {
                None
            };
            let d_node = match alloc_node(
                DARWIN_AF_INET,
                16,
                socktype,
                protocol,
                &|sa: *mut u8| unsafe {
                    *sa = 16;
                    *sa.add(1) = DARWIN_AF_INET as u8;
                    *sa.add(2) = port_be[0];
                    *sa.add(3) = port_be[1];
                    core::ptr::copy_nonoverlapping(ip4.as_ptr(), sa.add(4), 4);
                },
                canon,
                head,
            ) {
                Ok(n) => n,
                Err(e) => return e,
            };
            unsafe {
                *tail_next = d_node;
                tail_next = &raw mut (*d_node).ai_next;
            }
        }
    }

    for &ip6 in v6s {
        for &(socktype, protocol) in &sock_protos[..sp_count] {
            let canon = if head.is_null() {
                canon_name.as_deref()
            } else {
                None
            };
            let d_node = match alloc_node(
                DARWIN_AF_INET6,
                28,
                socktype,
                protocol,
                &|sa: *mut u8| unsafe {
                    *sa = 28;
                    *sa.add(1) = DARWIN_AF_INET6 as u8;
                    *sa.add(2) = port_be[0];
                    *sa.add(3) = port_be[1];
                    core::ptr::copy_nonoverlapping(ip6.as_ptr(), sa.add(8), 16);
                },
                canon,
                head,
            ) {
                Ok(n) => n,
                Err(e) => return e,
            };
            unsafe {
                *tail_next = d_node;
                tail_next = &raw mut (*d_node).ai_next;
            }
        }
    }

    unsafe { *res = head };
    0
}

pub extern "C" fn darwin_getaddrinfo(
    node: *const c_char,
    service: *const c_char,
    hints: *const DarwinAddrInfo,
    res: *mut *mut DarwinAddrInfo,
) -> c_int {
    if res.is_null() {
        return -1;
    }
    unsafe { *res = core::ptr::null_mut() };

    let (ai_flags, req_family, req_socktype, req_protocol) = if !hints.is_null() {
        let h = unsafe { &*hints };
        (h.ai_flags, h.ai_family, h.ai_socktype, h.ai_protocol)
    } else {
        (0, DARWIN_AF_UNSPEC, 0, 0)
    };

    if !node.is_null() && (ai_flags & DARWIN_AI_NUMERICHOST) == 0 {
        if let Ok(node_str) = unsafe { CStr::from_ptr(node) }.to_str() {
            if is_mdns_local_host(node_str) {
                let port = match parse_service_port(service, ai_flags, req_socktype, req_protocol) {
                    Ok(p) => p,
                    Err(eai_err) => return eai_err,
                };
                if req_family != DARWIN_AF_UNSPEC
                    && req_family != DARWIN_AF_INET
                    && req_family != DARWIN_AF_INET6
                {
                    return LINUX_EAI_FAMILY;
                }
                let (v4s, v6s) = crate::mdns::resolve_local_hostname(node_str, 300);
                let matched_v4: &[[u8; 4]] =
                    if req_family == DARWIN_AF_UNSPEC || req_family == DARWIN_AF_INET {
                        &v4s
                    } else {
                        &[]
                    };
                let mut synthesized_v6: Vec<[u8; 16]> = Vec::new();
                let matched_v6: &[[u8; 16]] = if req_family == DARWIN_AF_UNSPEC {
                    &v6s
                } else if req_family == DARWIN_AF_INET6 {
                    let include_v4_mapped = (ai_flags & DARWIN_AI_V4MAPPED) != 0
                        && !v4s.is_empty()
                        && (v6s.is_empty() || (ai_flags & DARWIN_AI_ALL) != 0);
                    if include_v4_mapped {
                        synthesized_v6.extend_from_slice(&v6s);
                        for &[a, b, c, d] in &v4s {
                            synthesized_v6
                                .push([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, a, b, c, d]);
                        }
                        &synthesized_v6
                    } else {
                        &v6s
                    }
                } else {
                    &[]
                };
                if !matched_v4.is_empty() || !matched_v6.is_empty() {
                    return build_mdns_addrinfo_list(
                        node_str,
                        ai_flags,
                        req_socktype,
                        req_protocol,
                        port,
                        matched_v4,
                        matched_v6,
                        res,
                    );
                }
            }
        }
    }

    let linux_hints_val;
    let linux_hints_ptr = if !hints.is_null() {
        let h = unsafe { &*hints };
        linux_hints_val = LinuxAddrInfo {
            ai_flags: darwin_ai_flags_to_linux(h.ai_flags),
            ai_family: darwin_af_to_linux(h.ai_family),
            ai_socktype: h.ai_socktype,
            ai_protocol: h.ai_protocol,
            ai_addrlen: 0,
            ai_addr: core::ptr::null_mut(),
            ai_canonname: core::ptr::null_mut(),
            ai_next: core::ptr::null_mut(),
        };
        (&raw const linux_hints_val)
    } else {
        core::ptr::null()
    };

    let mut host_res: *mut LinuxAddrInfo = core::ptr::null_mut();
    let rc = unsafe { host_getaddrinfo(node, service, linux_hints_ptr, &raw mut host_res) };
    if rc != 0 {
        return rc;
    }

    let mut head: *mut DarwinAddrInfo = core::ptr::null_mut();
    let mut tail_next: *mut *mut DarwinAddrInfo = &raw mut head;

    let mut cur = host_res;
    while !cur.is_null() {
        let l = unsafe { &*cur };
        let d_node = unsafe { calloc(1, core::mem::size_of::<DarwinAddrInfo>()) } as *mut DarwinAddrInfo;
        if d_node.is_null() {
            unsafe {
                host_freeaddrinfo(host_res);
                darwin_freeaddrinfo(head);
            }
            return -10; // EAI_MEMORY
        }

        let d_addr = if !l.ai_addr.is_null() && l.ai_addrlen > 0 {
            let cap = (l.ai_addrlen as usize).max(2);
            let buf = unsafe { calloc(1, cap) } as *mut u8;
            if !buf.is_null() {
                linux_sockaddr_to_darwin(l.ai_addr, l.ai_addrlen, buf, cap);
            }
            buf
        } else {
            core::ptr::null_mut()
        };

        let d_canon = if !l.ai_canonname.is_null() {
            let slen = unsafe { strlen(l.ai_canonname) };
            let buf = unsafe { calloc(1, slen + 1) } as *mut c_char;
            if !buf.is_null() {
                unsafe {
                    core::ptr::copy_nonoverlapping(l.ai_canonname as *const u8, buf as *mut u8, slen + 1);
                }
            }
            buf
        } else {
            core::ptr::null_mut()
        };

        unsafe {
            (*d_node).ai_flags = l.ai_flags;
            (*d_node).ai_family = linux_af_to_darwin(l.ai_family);
            (*d_node).ai_socktype = l.ai_socktype;
            (*d_node).ai_protocol = l.ai_protocol;
            (*d_node).ai_addrlen = l.ai_addrlen;
            (*d_node).ai_canonname = d_canon;
            (*d_node).ai_addr = d_addr;
            (*d_node).ai_next = core::ptr::null_mut();
            *tail_next = d_node;
            tail_next = &raw mut (*d_node).ai_next;
        }
        cur = l.ai_next;
    }

    if !host_res.is_null() {
        unsafe { host_freeaddrinfo(host_res) };
    }
    unsafe { *res = head };
    0
}

pub extern "C" fn darwin_freeaddrinfo(res: *mut DarwinAddrInfo) {
    let mut cur = res;
    while !cur.is_null() {
        unsafe {
            let next = (*cur).ai_next;
            if !(*cur).ai_addr.is_null() {
                free((*cur).ai_addr as *mut c_void);
            }
            if !(*cur).ai_canonname.is_null() {
                free((*cur).ai_canonname as *mut c_void);
            }
            free(cur as *mut c_void);
            cur = next;
        }
    }
}

pub(super) fn darwin_ni_flags_to_linux(flags: c_int) -> c_int {
    let mut out = 0;
    if (flags & DARWIN_NI_NOFQDN) != 0 {
        out |= 0x04; // Linux NI_NOFQDN
    }
    if (flags & DARWIN_NI_NUMERICHOST) != 0 {
        out |= 0x01; // Linux NI_NUMERICHOST
    }
    if (flags & DARWIN_NI_NAMEREQD) != 0 {
        out |= 0x08; // Linux NI_NAMEREQD
    }
    if (flags & DARWIN_NI_NUMERICSERV) != 0 {
        out |= 0x02; // Linux NI_NUMERICSERV
    }
    if (flags & DARWIN_NI_DGRAM) != 0 {
        out |= 0x10; // Linux NI_DGRAM
    }
    out
}

pub(super) fn extract_darwin_ip(sa: *const u8, salen: u32) -> Option<std::net::IpAddr> {
    if sa.is_null() || salen < 2 {
        return None;
    }
    let af = unsafe { *sa.add(1) } as c_int;
    if af == DARWIN_AF_INET && salen >= 8 {
        let octets = unsafe { [*sa.add(4), *sa.add(5), *sa.add(6), *sa.add(7)] };
        Some(std::net::IpAddr::V4(std::net::Ipv4Addr::from(octets)))
    } else if af == DARWIN_AF_INET6 && salen >= 24 {
        let mut octets = [0u8; 16];
        unsafe { core::ptr::copy_nonoverlapping(sa.add(8), octets.as_mut_ptr(), 16) };
        Some(std::net::IpAddr::V6(std::net::Ipv6Addr::from(octets)))
    } else {
        None
    }
}

pub extern "C" fn darwin_getnameinfo(
    sa: *const u8,
    salen: u32,
    host: *mut c_char,
    hostlen: u32,
    serv: *mut c_char,
    servlen: u32,
    flags: c_int,
) -> c_int {
    let mut lbuf = [0u8; 128];
    let llen = darwin_sockaddr_to_linux(sa, salen, &mut lbuf);
    let lptr = if llen > 0 { lbuf.as_ptr() } else { sa };
    let lflags = darwin_ni_flags_to_linux(flags);
    let rc = unsafe { host_getnameinfo(lptr, llen, host, hostlen, serv, servlen, lflags) };

    if !host.is_null() && hostlen > 0 && (flags & DARWIN_NI_NUMERICHOST) == 0 {
        let host_is_numeric = if rc == 0 {
            unsafe { CStr::from_ptr(host) }
                .to_str()
                .map(|s| s.parse::<std::net::IpAddr>().is_ok())
                .unwrap_or(false)
        } else {
            false
        };
        if rc != 0 || host_is_numeric {
            if let Some(ip) = extract_darwin_ip(sa, salen) {
                if let Some(mdns_host) = crate::mdns::reverse_lookup_local_ip(ip) {
                    let bytes = mdns_host.as_bytes();
                    if bytes.len() + 1 <= hostlen as usize {
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                bytes.as_ptr(),
                                host as *mut u8,
                                bytes.len(),
                            );
                            *host.add(bytes.len()) = 0;
                        }
                        if rc != 0 && !serv.is_null() && servlen > 0 {
                            let _ = unsafe {
                                host_getnameinfo(
                                    lptr,
                                    llen,
                                    core::ptr::null_mut(),
                                    0,
                                    serv,
                                    servlen,
                                    lflags,
                                )
                            };
                        }
                        return 0;
                    }
                }
            }
        }
    }

    rc
}
