//! Metal -> Vulkan / `IOSurface` drawable execution pipeline (`CAMetalLayer`,
//! `CAMetalDrawable`, `MTLCommandQueue`, `MTLCommandBuffer`, `MTLRenderCommandEncoder`,
//! `MTLBlitCommandEncoder`).

use super::*;

#[derive(Clone)]
pub(in crate::objc) struct MetalLayerState {
    pub(in crate::objc) device: usize,
    pub(in crate::objc) pixel_format: usize,
    pub(in crate::objc) drawable_size: darwin_gui::coregraphics::CGSize,
}

impl Default for MetalLayerState {
    fn default() -> Self {
        Self {
            device: 0,
            pixel_format: 80, // MTLPixelFormatBGRA8Unorm
            drawable_size: darwin_gui::coregraphics::CGSize {
                width: 640.0,
                height: 480.0,
            },
        }
    }
}

#[derive(Clone)]
pub(in crate::objc) struct MetalDrawableState {
    pub(in crate::objc) layer: usize,
    pub(in crate::objc) texture: usize,
    pub(in crate::objc) width: usize,
    pub(in crate::objc) height: usize,
    pub(in crate::objc) pixels_bgra: Vec<u8>,
}

#[derive(Clone, Default)]
pub(in crate::objc) struct MetalCommandBufferState {
    pub(in crate::objc) _queue: usize,
    pub(in crate::objc) status: usize, // 0=NotEnqueued, 2=Committed, 4=Completed
    pub(in crate::objc) drawables: Vec<usize>,
    pub(in crate::objc) completed_handlers: Vec<usize>,
}

pub(in crate::objc) static METAL_LAYERS: crate::StateMap<usize, MetalLayerState> =
    crate::StateMap::new();
pub(in crate::objc) static METAL_DRAWABLES: crate::StateMap<usize, MetalDrawableState> =
    crate::StateMap::new();
pub(in crate::objc) static METAL_CMD_BUFFERS: crate::StateMap<usize, MetalCommandBufferState> =
    crate::StateMap::new();
pub(in crate::objc) static METAL_TEXTURE_TO_DRAWABLE: crate::StateMap<usize, usize> =
    crate::StateMap::new();

pub(in crate::objc) fn cleanup_metal_state(ptr: usize) {
    METAL_LAYERS.lock().remove(&ptr);
    if let Some(d) = METAL_DRAWABLES.lock().remove(&ptr) {
        METAL_TEXTURE_TO_DRAWABLE.lock().remove(&d.texture);
    }
    METAL_TEXTURE_TO_DRAWABLE.lock().remove(&ptr);
    METAL_CMD_BUFFERS.lock().remove(&ptr);
}

pub(in crate::objc) fn metal_layer_next_drawable(layer_obj: *mut c_void) -> *mut c_void {
    if layer_obj.is_null() {
        return core::ptr::null_mut();
    }
    let layer = layer_obj as usize;
    let sz = METAL_LAYERS
        .lock()
        .get(&layer)
        .map(|s| s.drawable_size)
        .or_else(|| WINDOW_FRAMES.lock().get(&layer).map(|r| r.size))
        .unwrap_or(darwin_gui::coregraphics::CGSize {
            width: 640.0,
            height: 480.0,
        });
    let w = (sz.width.round() as usize).clamp(1, 4096);
    let h = (sz.height.round() as usize).clamp(1, 4096);
    let drawable = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let texture = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    if drawable.is_null() || texture.is_null() {
        return core::ptr::null_mut();
    }
    METAL_DRAWABLES.lock().insert(
        drawable as usize,
        MetalDrawableState {
            layer,
            texture: texture as usize,
            width: w,
            height: h,
            pixels_bgra: vec![0u8; w * h * 4],
        },
    );
    METAL_TEXTURE_TO_DRAWABLE
        .lock()
        .insert(texture as usize, drawable as usize);
    drawable
}

/// Present a `CAMetalDrawable` by uploading its BGRA backing store into its owning `CALayer`
/// (`contents_cgimage`) and marking the layer and owning window dirty for Wayland/X11 presentation.
pub(in crate::objc) fn metal_present_drawable(drawable_ptr: usize) {
    let Some(st) = METAL_DRAWABLES.lock().get(&drawable_ptr).cloned() else {
        return;
    };
    let mut bgra = st.pixels_bgra;
    let ctx = darwin_gui::coregraphics::cg_bitmap_context_create(
        bgra.as_mut_ptr() as *mut c_void,
        st.width,
        st.height,
        8,
        st.width * 4,
        core::ptr::null(),
        0x2006,
    );
    if !ctx.is_null() {
        let cg_img = darwin_gui::coregraphics::cg_bitmap_context_create_image(ctx);
        if !cg_img.is_null() {
            CA_LAYERS
                .lock()
                .entry(st.layer)
                .or_default()
                .contents_cgimage = cg_img as usize;
        }
        darwin_gui::coregraphics::cg_context_release(ctx);
    }
    mark_layer_dirty(st.layer);
    if let Some(view) = LAYER_TO_VIEW.lock().get(&st.layer).copied() {
        if let Some(win) = VIEW_TO_WINDOW.lock().get(&view).copied() {
            mark_window_dirty(win);
        }
    }
}

pub(in crate::objc) fn metal_command_buffer_commit(cmd_buf_obj: *mut c_void) {
    if cmd_buf_obj.is_null() {
        return;
    }
    let ptr = cmd_buf_obj as usize;
    let (drawables, handlers) = {
        let mut g = METAL_CMD_BUFFERS.lock();
        let st = g.entry(ptr).or_default();
        st.status = 4; // MTLCommandBufferStatusCompleted
        (
            core::mem::take(&mut st.drawables),
            core::mem::take(&mut st.completed_handlers),
        )
    };
    for d in drawables {
        metal_present_drawable(d);
    }
    for blk in handlers {
        if blk != 0 && is_valid_ptr(blk) {
            let inv = unsafe { *((blk + 16) as *const usize) };
            if inv != 0 {
                let f: extern "C" fn(*mut c_void, *mut c_void) =
                    unsafe { core::mem::transmute(inv) };
                f(blk as *mut c_void, cmd_buf_obj);
            }
        }
    }
}

pub(in crate::objc) extern "C" fn objc_metal_drawable_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGSize {
    METAL_LAYERS
        .lock()
        .get(&(self_obj as usize))
        .map(|s| s.drawable_size)
        .unwrap_or(darwin_gui::coregraphics::CGSize {
            width: 640.0,
            height: 480.0,
        })
}

pub(in crate::objc) extern "C" fn objc_metal_set_drawable_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
    sz: darwin_gui::coregraphics::CGSize,
) {
    if !self_obj.is_null() {
        METAL_LAYERS
            .lock()
            .entry(self_obj as usize)
            .or_default()
            .drawable_size = sz;
    }
}
