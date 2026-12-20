use super::*;

// ============================================================================
// Blocks runtime (`_Block_copy` / `_Block_release`)
// ============================================================================

pub(super) const BLOCK_REFCOUNT_MASK: i32 = 0xffff;
pub(super) const BLOCK_DEALLOCATING: i32 = 0x0001;
pub(super) const BLOCK_IS_NOESCAPE: i32 = 1 << 23;
pub(super) const BLOCK_NEEDS_FREE: i32 = 1 << 24;
pub(super) const BLOCK_HAS_COPY_DISPOSE: i32 = 1 << 25;
pub(super) const BLOCK_IS_GLOBAL: i32 = 1 << 28;

#[repr(C)]
pub(super) struct BlockDescriptor {
    pub(super) reserved: usize,
    pub(super) size: usize,
}

#[repr(C)]
pub(super) struct BlockLiteral {
    pub(super) isa: *const c_void,
    pub(super) flags: AtomicI32,
    pub(super) reserved: i32,
    pub(super) invoke: extern "C" fn(*mut c_void),
    pub(super) descriptor: *const BlockDescriptor,
}

pub extern "C" fn block_copy(block: *mut c_void) -> *mut c_void {
    if block.is_null() {
        return core::ptr::null_mut();
    }
    let blk = unsafe { &*(block as *const BlockLiteral) };
    let flags = blk.flags.load(Ordering::Acquire);
    if (flags & BLOCK_IS_GLOBAL) != 0
        || blk.isa == (&raw const crate::objc::NS_CONCRETE_GLOBAL_BLOCK) as *const c_void
    {
        return block;
    }
    if (flags & BLOCK_NEEDS_FREE) != 0 {
        loop {
            let cur = blk.flags.load(Ordering::Acquire);
            if (cur & BLOCK_DEALLOCATING) != 0 {
                return block;
            }
            let rc = cur & BLOCK_REFCOUNT_MASK;
            let new_rc = rc.saturating_add(2).min(BLOCK_REFCOUNT_MASK - 1);
            let next = (cur & !BLOCK_REFCOUNT_MASK) | new_rc;
            if blk
                .flags
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return block;
            }
        }
    }
    if blk.descriptor.is_null() {
        return block;
    }
    let desc = unsafe { &*blk.descriptor };
    let size = desc.size;
    if !(32..=65536).contains(&size) {
        return block;
    }
    let heap = unsafe { calloc(1, size) };
    if heap.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        core::ptr::copy_nonoverlapping(block as *const u8, heap as *mut u8, size);
        let hblk = &mut *(heap as *mut BlockLiteral);
        hblk.isa = (&raw const crate::objc::NS_CONCRETE_MALLOC_BLOCK) as *const c_void;
        let new_flags =
            (flags & !(BLOCK_IS_NOESCAPE | BLOCK_REFCOUNT_MASK)) | BLOCK_NEEDS_FREE | 2;
        hblk.flags.store(new_flags, Ordering::Release);
    }
    if (flags & BLOCK_HAS_COPY_DISPOSE) != 0 {
        let copy_helper = unsafe { *((blk.descriptor as *const usize).add(2)) };
        if copy_helper != 0 {
            let f: extern "C" fn(*mut c_void, *const c_void) =
                unsafe { core::mem::transmute(copy_helper) };
            f(heap, block);
        }
    }
    heap
}

pub extern "C" fn block_release(block: *mut c_void) {
    if block.is_null() {
        return;
    }
    let blk = unsafe { &*(block as *const BlockLiteral) };
    let mut cur = blk.flags.load(Ordering::Acquire);
    if (cur & BLOCK_IS_GLOBAL) != 0 || (cur & BLOCK_NEEDS_FREE) == 0 {
        return;
    }
    loop {
        if (cur & BLOCK_DEALLOCATING) != 0 {
            return;
        }
        let rc = cur & BLOCK_REFCOUNT_MASK;
        if rc <= 2 {
            let next = (cur & !BLOCK_REFCOUNT_MASK) | BLOCK_DEALLOCATING;
            if blk
                .flags
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                if (cur & BLOCK_HAS_COPY_DISPOSE) != 0 && !blk.descriptor.is_null() {
                    let dispose_helper = unsafe { *((blk.descriptor as *const usize).add(3)) };
                    if dispose_helper != 0 {
                        let f: extern "C" fn(*mut c_void) =
                            unsafe { core::mem::transmute(dispose_helper) };
                        f(block);
                    }
                }
                unsafe { free(block) };
                return;
            }
        } else {
            let next = (cur & !BLOCK_REFCOUNT_MASK) | (rc - 2);
            if blk
                .flags
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return;
            }
        }
        cur = blk.flags.load(Ordering::Acquire);
    }
}

pub(super) const BLOCK_FIELD_IS_OBJECT: i32 = 3;
pub(super) const BLOCK_FIELD_IS_BLOCK: i32 = 7;
pub(super) const BLOCK_FIELD_IS_BYREF: i32 = 8;
pub(super) const BLOCK_FIELD_IS_WEAK: i32 = 16;
pub(super) const BLOCK_BYREF_CALLER: i32 = 128;

#[repr(C)]
pub(super) struct BlockByref {
    pub(super) isa: *const c_void,
    pub(super) forwarding: *mut BlockByref,
    pub(super) flags: AtomicI32,
    pub(super) size: u32,
    // If BLOCK_HAS_COPY_DISPOSE (1 << 25):
    // +24: byref_keep: extern "C" fn(*mut c_void, *const c_void)
    // +32: byref_dispose: extern "C" fn(*mut c_void)
}

pub extern "C" fn block_object_assign(
    dst_addr: *mut *mut c_void,
    object: *mut c_void,
    flags: c_int,
) {
    if dst_addr.is_null() {
        return;
    }
    let kind = flags & !(BLOCK_BYREF_CALLER | BLOCK_FIELD_IS_WEAK);
    if (flags & BLOCK_BYREF_CALLER) != 0 {
        return;
    }
    if object.is_null() {
        unsafe { *dst_addr = core::ptr::null_mut() };
        return;
    }
    if (flags & BLOCK_FIELD_IS_WEAK) != 0 {
        unsafe { *dst_addr = object };
        return;
    }
    match kind {
        BLOCK_FIELD_IS_OBJECT => {
            let retained = crate::objc::objc_retain(object);
            unsafe { *dst_addr = retained };
        }
        BLOCK_FIELD_IS_BLOCK => {
            let copied = block_copy(object);
            unsafe { *dst_addr = copied };
        }
        BLOCK_FIELD_IS_BYREF => unsafe {
            let byref = object as *mut BlockByref;
            let src = (*byref).forwarding;
            let src_ref = if src.is_null() { byref } else { src };
            let bflags = (*src_ref).flags.load(Ordering::Acquire);
            if (bflags & BLOCK_NEEDS_FREE) != 0 {
                loop {
                    let cur = (*src_ref).flags.load(Ordering::Acquire);
                    if (cur & BLOCK_DEALLOCATING) != 0 {
                        break;
                    }
                    let rc = cur & BLOCK_REFCOUNT_MASK;
                    let new_rc = rc.saturating_add(2).min(BLOCK_REFCOUNT_MASK - 1);
                    let next = (cur & !BLOCK_REFCOUNT_MASK) | new_rc;
                    if (*src_ref)
                        .flags
                        .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                    {
                        break;
                    }
                }
                *dst_addr = src_ref as *mut c_void;
                return;
            }
            let size = (*src_ref).size as usize;
            if !(24..=65536).contains(&size) {
                *dst_addr = src_ref as *mut c_void;
                return;
            }
            let heap = calloc(1, size) as *mut BlockByref;
            if heap.is_null() {
                *dst_addr = core::ptr::null_mut();
                return;
            }
            core::ptr::copy_nonoverlapping(src_ref as *const u8, heap as *mut u8, size);
            (*heap).forwarding = heap;
            (*src_ref).forwarding = heap;
            // Start with refcount = 2 (encoded as 4): one ref for the original stack scope's
            // compiler-emitted `_Block_object_dispose` and one ref for this copied block.
            let new_flags = (bflags & !BLOCK_REFCOUNT_MASK) | BLOCK_NEEDS_FREE | 4;
            (*heap).flags.store(new_flags, Ordering::Release);
            if (bflags & BLOCK_HAS_COPY_DISPOSE) != 0 && size >= 40 {
                let keep = *((src_ref as *const usize).add(3));
                if keep != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_void) = core::mem::transmute(keep);
                    f(heap as *mut c_void, src_ref as *const c_void);
                }
            }
            *dst_addr = heap as *mut c_void;
        },
        _ => unsafe {
            *dst_addr = object;
        },
    }
}

pub extern "C" fn block_object_dispose(object: *mut c_void, flags: c_int) {
    if object.is_null() || (flags & BLOCK_BYREF_CALLER) != 0 || (flags & BLOCK_FIELD_IS_WEAK) != 0 {
        return;
    }
    let kind = flags & !(BLOCK_BYREF_CALLER | BLOCK_FIELD_IS_WEAK);
    match kind {
        BLOCK_FIELD_IS_OBJECT => {
            crate::objc::objc_release(object);
        }
        BLOCK_FIELD_IS_BLOCK => {
            block_release(object);
        }
        BLOCK_FIELD_IS_BYREF => unsafe {
            let byref = object as *mut BlockByref;
            let src = (*byref).forwarding;
            let src_ref = if src.is_null() { byref } else { src };
            let mut cur = (*src_ref).flags.load(Ordering::Acquire);
            if (cur & BLOCK_NEEDS_FREE) == 0 {
                return;
            }
            loop {
                if (cur & BLOCK_DEALLOCATING) != 0 {
                    return;
                }
                let rc = cur & BLOCK_REFCOUNT_MASK;
                if rc <= 2 {
                    let next = (cur & !BLOCK_REFCOUNT_MASK) | BLOCK_DEALLOCATING;
                    if (*src_ref)
                        .flags
                        .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                    {
                        let size = (*src_ref).size as usize;
                        if (cur & BLOCK_HAS_COPY_DISPOSE) != 0 && size >= 40 {
                            let disp = *((src_ref as *const usize).add(4));
                            if disp != 0 {
                                let f: extern "C" fn(*mut c_void) = core::mem::transmute(disp);
                                f(src_ref as *mut c_void);
                            }
                        }
                        free(src_ref as *mut c_void);
                        return;
                    }
                } else {
                    let next = (cur & !BLOCK_REFCOUNT_MASK) | (rc - 2);
                    if (*src_ref)
                        .flags
                        .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                    {
                        return;
                    }
                }
                cur = (*src_ref).flags.load(Ordering::Acquire);
            }
        },
        _ => {}
    }
}
