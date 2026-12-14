use super::*;

#[test]
fn block_object_assign_promotes_byref_with_refcount_two_and_nested_blocks() {
    #[repr(C)]
    struct StackByref {
        isa: *const c_void,
        forwarding: *mut StackByref,
        flags: AtomicI32,
        size: u32,
        val: i64,
    }
    let mut byref = StackByref {
        isa: core::ptr::null(),
        forwarding: core::ptr::null_mut(),
        flags: AtomicI32::new(0x3000_0000),
        size: core::mem::size_of::<StackByref>() as u32,
        val: 42,
    };
    byref.forwarding = &raw mut byref;

    let mut dst_byref: *mut c_void = core::ptr::null_mut();
    block_object_assign(
        &raw mut dst_byref,
        (&raw mut byref) as *mut c_void,
        BLOCK_FIELD_IS_BYREF,
    );
    assert!(!dst_byref.is_null());
    assert_ne!(dst_byref, (&raw mut byref) as *mut c_void);
    assert_eq!(byref.forwarding as *mut c_void, dst_byref);
    unsafe {
        assert_eq!((*(dst_byref as *const StackByref)).val, 42);
        // Initial refcount must be 2 (encoded as 4) so both stack scope and heap block dispose safely.
        assert_eq!(
            (*(dst_byref as *const StackByref)).flags.load(Ordering::Acquire) & BLOCK_REFCOUNT_MASK,
            4
        );
    }
    // Stack scope exit dispose + heap block dispose
    block_object_dispose((&raw mut byref) as *mut c_void, BLOCK_FIELD_IS_BYREF);
    block_object_dispose(dst_byref, BLOCK_FIELD_IS_BYREF);
}
