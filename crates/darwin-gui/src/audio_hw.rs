//! AudioToolbox, AudioUnit, ForceFeedback, IOBluetooth, and CoreMIDI integer-property shims.

use std::collections::HashMap;
use std::ffi::{c_int, c_void};

const PARAM_ERR: i32 = -50;
const INVALID_COMPONENT_ID: i32 = -3000;
const K_AUDIO_UNIT_ERR_INVALID_PROPERTY: i32 = -10879;
const K_MIDI_UNKNOWN_PROPERTY: i32 = -10835;
const FFERR_UNSUPPORTED: i32 = 0x8000_4005_u32 as i32;

#[inline]
fn write_out<T>(ptr: *mut T, val: T) {
    if !ptr.is_null() {
        unsafe { *ptr = val };
    }
}

// ============================================================================
// AudioToolbox
// ============================================================================

struct AudioConverterState {
    src: AuStreamBasicDesc,
    dst: AuStreamBasicDesc,
}

static AUDIO_CONVERTERS: std::sync::LazyLock<std::sync::Mutex<HashMap<usize, AudioConverterState>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

pub extern "C" fn audio_converter_new(
    in_src: *const c_void,
    in_dst: *const c_void,
    out_converter: *mut *mut c_void,
) -> i32 {
    if in_src.is_null() || in_dst.is_null() || out_converter.is_null() {
        write_out(out_converter, core::ptr::null_mut());
        return PARAM_ERR;
    }
    let src = unsafe { *(in_src as *const AuStreamBasicDesc) };
    let dst = unsafe { *(in_dst as *const AuStreamBasicDesc) };
    let handle = Box::into_raw(Box::new(0x4143_4E56u64)) as *mut c_void;
    AUDIO_CONVERTERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(handle as usize, AudioConverterState { src, dst });
    write_out(out_converter, handle);
    0
}

pub extern "C" fn audio_converter_convert_buffer(
    converter: *mut c_void,
    in_input_data_size: u32,
    in_input_data: *const c_void,
    io_output_data_size: *mut u32,
    out_output_data: *mut c_void,
) -> i32 {
    if converter.is_null()
        || in_input_data.is_null()
        || io_output_data_size.is_null()
        || out_output_data.is_null()
    {
        return PARAM_ERR;
    }
    let g = AUDIO_CONVERTERS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = g.get(&(converter as usize)) else {
        return PARAM_ERR;
    };
    let max_out = unsafe { *io_output_data_size } as usize;
    let src_is_float = (st.src.format_flags & 1) != 0;
    let dst_is_float = (st.dst.format_flags & 1) != 0;

    if !src_is_float && st.src.bits_per_channel == 16 && dst_is_float && st.dst.bits_per_channel == 32 {
        let count = (in_input_data_size as usize / 2).min(max_out / 4);
        let inp = unsafe { core::slice::from_raw_parts(in_input_data as *const i16, count) };
        let out = unsafe { core::slice::from_raw_parts_mut(out_output_data as *mut f32, count) };
        for i in 0..count {
            out[i] = (inp[i] as f32) / 32768.0;
        }
        unsafe { *io_output_data_size = (count * 4) as u32 };
        return 0;
    }
    if src_is_float && st.src.bits_per_channel == 32 && !dst_is_float && st.dst.bits_per_channel == 16 {
        let count = (in_input_data_size as usize / 4).min(max_out / 2);
        let inp = unsafe { core::slice::from_raw_parts(in_input_data as *const f32, count) };
        let out = unsafe { core::slice::from_raw_parts_mut(out_output_data as *mut i16, count) };
        for i in 0..count {
            out[i] = (inp[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
        }
        unsafe { *io_output_data_size = (count * 2) as u32 };
        return 0;
    }
    let copy_len = (in_input_data_size as usize).min(max_out);
    unsafe {
        core::ptr::copy_nonoverlapping(in_input_data as *const u8, out_output_data as *mut u8, copy_len);
        *io_output_data_size = copy_len as u32;
    }
    0
}

pub extern "C" fn audio_converter_dispose(converter: *mut c_void) -> i32 {
    if !converter.is_null() {
        AUDIO_CONVERTERS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&(converter as usize));
    }
    0
}

pub extern "C" fn audio_converter_reset(_converter: *mut c_void) -> i32 {
    0
}

pub extern "C" fn audio_converter_fill_complex_buffer(
    _converter: *mut c_void,
    _proc: *const c_void,
    _user_data: *mut c_void,
    _io_packet_size: *mut u32,
    _out_data: *mut c_void,
    _out_pkt_desc: *mut c_void,
) -> i32 {
    PARAM_ERR
}

pub extern "C" fn audio_converter_get_property(
    _converter: *mut c_void,
    _prop_id: u32,
    _io_size: *mut u32,
    _out_data: *mut c_void,
) -> i32 {
    PARAM_ERR
}

pub extern "C" fn audio_converter_get_property_info(
    _converter: *mut c_void,
    _prop_id: u32,
    out_size: *mut u32,
    out_writable: *mut u8,
) -> i32 {
    write_out(out_size, 0);
    write_out(out_writable, 0);
    PARAM_ERR
}

pub extern "C" fn audio_converter_set_property(
    _converter: *mut c_void,
    _prop_id: u32,
    _size: u32,
    _data: *const c_void,
) -> i32 {
    PARAM_ERR
}

pub extern "C" fn audio_format_get_property_info(
    _prop_id: u32,
    _spec_size: u32,
    _spec: *const c_void,
    out_property_data_size: *mut u32,
) -> i32 {
    write_out(out_property_data_size, 0);
    PARAM_ERR
}

pub extern "C" fn audio_format_get_property(
    _prop_id: u32,
    _spec_size: u32,
    _spec: *const c_void,
    _io_size: *mut u32,
    _out_data: *mut c_void,
) -> i32 {
    PARAM_ERR
}

pub extern "C" fn audio_queue_new_input(
    _fmt: *const c_void,
    _cb: *const c_void,
    _user_data: *mut c_void,
    _run_loop: *mut c_void,
    _run_loop_mode: *const c_void,
    _flags: u32,
    out_aq: *mut *mut c_void,
) -> i32 {
    write_out(out_aq, core::ptr::null_mut());
    PARAM_ERR
}

pub extern "C" fn audio_queue_dispose(_aq: *mut c_void, _immediate: u8) -> i32 {
    0
}

pub extern "C" fn audio_queue_allocate_buffer(
    _aq: *mut c_void,
    _byte_size: u32,
    out_buffer: *mut *mut c_void,
) -> i32 {
    write_out(out_buffer, core::ptr::null_mut());
    PARAM_ERR
}

pub extern "C" fn audio_queue_enqueue_buffer(
    _aq: *mut c_void,
    _buffer: *mut c_void,
    _num_pkts: u32,
    _pkt_descs: *const c_void,
) -> i32 {
    PARAM_ERR
}

pub extern "C" fn audio_queue_start(_aq: *mut c_void, _start_time: *const c_void) -> i32 {
    PARAM_ERR
}

pub extern "C" fn audio_queue_stop(_aq: *mut c_void, _immediate: u8) -> i32 {
    0
}

// ============================================================================
// AudioUnit (Real-Time PipeWire/ALSA PCM Pull-Callback Engine)
// ============================================================================

const K_AUDIO_UNIT_PROP_STREAM_FORMAT: u32 = 8;
const K_AUDIO_UNIT_PROP_SET_RENDER_CALLBACK: u32 = 23;
const K_AUDIO_UNIT_COMP_DEFAULT_OUTPUT: usize = 0x4155_434F_0001;

#[repr(C)]
#[derive(Clone, Copy)]
struct AuStreamBasicDesc {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

impl Default for AuStreamBasicDesc {
    fn default() -> Self {
        Self {
            sample_rate: 48000.0,
            format_id: u32::from_be_bytes(*b"lpcm"),
            format_flags: (1 << 0) | (1 << 3), // float32 packed interleaved
            bytes_per_packet: 8,
            frames_per_packet: 1,
            bytes_per_frame: 8,
            channels_per_frame: 2,
            bits_per_channel: 32,
            reserved: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AuRenderCallbackStruct {
    input_proc: usize,
    ref_con: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AuTimeStamp {
    sample_time: f64,
    host_time: u64,
    rate_scalar: f64,
    word_clock_time: u64,
    smpte: [u8; 24],
    flags: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AuBuffer {
    number_channels: u32,
    data_byte_size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct AuBufferList2 {
    number_buffers: u32,
    buffers: [AuBuffer; 2],
}

#[derive(Clone)]
struct AudioUnitState {
    asbd: AuStreamBasicDesc,
    render_proc: usize,
    render_ref_con: usize,
    running: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

static AUDIO_UNITS: std::sync::LazyLock<std::sync::Mutex<HashMap<usize, AudioUnitState>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));
static NEXT_AUDIO_UNIT_ID: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0x4155_4E49_0001);

fn spawn_au_pcm_sink(sample_rate: u32, channels: u32) -> Option<std::process::Child> {
    if cfg!(test) || std::env::var_os("MACRUN_NO_AUDIO_SINK").is_some() {
        return None;
    }
    use std::process::{Command, Stdio};
    let sr = sample_rate.to_string();
    let ch = channels.to_string();
    Command::new("pw-cat")
        .args(["--playback", "--raw", "--format", "f32", "--rate", &sr, "--channels", &ch, "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
        .or_else(|| {
            Command::new("paplay")
                .args([
                    "--raw",
                    "--format=float32le",
                    &format!("--rate={sr}"),
                    &format!("--channels={ch}"),
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok()
        })
        .or_else(|| {
            Command::new("aplay")
                .args(["-t", "raw", "-f", "FLOAT_LE", "-r", &sr, "-c", &ch, "-q", "-"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok()
        })
}

pub extern "C" fn audio_component_find_next(
    comp: *mut c_void,
    desc: *const c_void,
) -> *mut c_void {
    if comp.is_null() && !desc.is_null() {
        K_AUDIO_UNIT_COMP_DEFAULT_OUTPUT as *mut c_void
    } else {
        core::ptr::null_mut()
    }
}

pub extern "C" fn audio_component_instance_new(
    comp: *mut c_void,
    out_instance: *mut *mut c_void,
) -> i32 {
    if comp.is_null() {
        write_out(out_instance, core::ptr::null_mut());
        return INVALID_COMPONENT_ID;
    }
    let id = NEXT_AUDIO_UNIT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    AUDIO_UNITS.lock().unwrap_or_else(|e| e.into_inner()).insert(
        id,
        AudioUnitState {
            asbd: AuStreamBasicDesc::default(),
            render_proc: 0,
            render_ref_con: 0,
            running: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        },
    );
    write_out(out_instance, id as *mut c_void);
    0
}

pub extern "C" fn audio_component_instance_dispose(instance: *mut c_void) -> i32 {
    if let Some(st) = AUDIO_UNITS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&(instance as usize))
    {
        st.running.store(false, std::sync::atomic::Ordering::Release);
    }
    0
}

pub extern "C" fn audio_unit_initialize(_unit: *mut c_void) -> i32 {
    0
}

pub extern "C" fn audio_unit_uninitialize(unit: *mut c_void) -> i32 {
    let _ = audio_output_unit_stop(unit);
    0
}

pub extern "C" fn audio_unit_reset(_unit: *mut c_void, _scope: u32, _element: u32) -> i32 {
    0
}

pub extern "C" fn audio_output_unit_start(unit: *mut c_void) -> i32 {
    let st_opt = AUDIO_UNITS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(unit as usize))
        .cloned();
    let Some(st) = st_opt else {
        return 0;
    };
    if st.render_proc == 0 || st.running.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return 0;
    }
    let _ = std::thread::Builder::new()
        .name("audiounit-pcm".into())
        .spawn(move || {
            use std::io::Write;
            use std::sync::atomic::Ordering;
            crate::iokit::run_guest_thread_init_hook();
            const FRAMES: usize = 512;
            let sr = (st.asbd.sample_rate.round() as u32).clamp(8000, 192000);
            let ch = st.asbd.channels_per_frame.clamp(1, 2) as usize;
            let non_interleaved = (st.asbd.format_flags & (1 << 5)) != 0;
            let mut sink = spawn_au_pcm_sink(sr, ch as u32);
            let mut interleaved = vec![0.0_f32; FRAMES * ch];
            let mut ch0 = vec![0.0_f32; FRAMES];
            let mut ch1 = vec![0.0_f32; FRAMES];
            let mut sample_pos: f64 = 0.0;
            let period = std::time::Duration::from_nanos((FRAMES as u64 * 1_000_000_000) / (sr as u64));
            let mut next_tick = std::time::Instant::now();
            let render_fn: extern "C" fn(
                *mut c_void,
                *mut u32,
                *const AuTimeStamp,
                u32,
                u32,
                *mut AuBufferList2,
            ) -> i32 = unsafe { core::mem::transmute(st.render_proc) };

            while st.running.load(Ordering::Acquire) {
                let mut flags: u32 = 0;
                let ts = AuTimeStamp {
                    sample_time: sample_pos,
                    host_time: 0,
                    rate_scalar: 1.0,
                    word_clock_time: 0,
                    smpte: [0u8; 24],
                    flags: 1, // kAudioTimeStampSampleTimeValid
                    reserved: 0,
                };
                if non_interleaved && ch == 2 {
                    ch0.fill(0.0);
                    ch1.fill(0.0);
                    let mut abl = AuBufferList2 {
                        number_buffers: 2,
                        buffers: [
                            AuBuffer {
                                number_channels: 1,
                                data_byte_size: (FRAMES * 4) as u32,
                                data: ch0.as_mut_ptr() as *mut c_void,
                            },
                            AuBuffer {
                                number_channels: 1,
                                data_byte_size: (FRAMES * 4) as u32,
                                data: ch1.as_mut_ptr() as *mut c_void,
                            },
                        ],
                    };
                    let _ = render_fn(
                        st.render_ref_con as *mut c_void,
                        &raw mut flags,
                        &raw const ts,
                        0,
                        FRAMES as u32,
                        &raw mut abl,
                    );
                    for i in 0..FRAMES {
                        interleaved[i * 2] = ch0[i];
                        interleaved[i * 2 + 1] = ch1[i];
                    }
                } else {
                    interleaved.fill(0.0);
                    let mut abl = AuBufferList2 {
                        number_buffers: 1,
                        buffers: [
                            AuBuffer {
                                number_channels: ch as u32,
                                data_byte_size: (FRAMES * ch * 4) as u32,
                                data: interleaved.as_mut_ptr() as *mut c_void,
                            },
                            AuBuffer {
                                number_channels: 0,
                                data_byte_size: 0,
                                data: core::ptr::null_mut(),
                            },
                        ],
                    };
                    let _ = render_fn(
                        st.render_ref_con as *mut c_void,
                        &raw mut flags,
                        &raw const ts,
                        0,
                        FRAMES as u32,
                        &raw mut abl,
                    );
                }
                if let Some(ref mut child) = sink {
                    if let Some(ref mut stdin) = child.stdin {
                        let bytes = unsafe {
                            core::slice::from_raw_parts(
                                interleaved.as_ptr() as *const u8,
                                interleaved.len() * 4,
                            )
                        };
                        if stdin.write_all(bytes).is_err() {
                            sink = None;
                        }
                    }
                }
                sample_pos += FRAMES as f64;
                next_tick += period;
                let now = std::time::Instant::now();
                if next_tick > now {
                    std::thread::sleep(next_tick - now);
                } else {
                    next_tick = now;
                }
            }
            if let Some(mut child) = sink {
                drop(child.stdin.take());
                let _ = child.kill();
                let _ = child.wait();
            }
        });
    0
}

pub extern "C" fn audio_output_unit_stop(unit: *mut c_void) -> i32 {
    if let Some(st) = AUDIO_UNITS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(unit as usize))
    {
        st.running.store(false, std::sync::atomic::Ordering::Release);
    }
    0
}

pub extern "C" fn audio_unit_get_property(
    unit: *mut c_void,
    id: u32,
    _scope: u32,
    _element: u32,
    out_data: *mut c_void,
    io_data_size: *mut u32,
) -> i32 {
    if unit.is_null() || out_data.is_null() || io_data_size.is_null() {
        return K_AUDIO_UNIT_ERR_INVALID_PROPERTY;
    }
    let g = AUDIO_UNITS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = g.get(&(unit as usize)) else {
        return K_AUDIO_UNIT_ERR_INVALID_PROPERTY;
    };
    if id == K_AUDIO_UNIT_PROP_STREAM_FORMAT {
        let need = core::mem::size_of::<AuStreamBasicDesc>() as u32;
        if unsafe { *io_data_size } >= need {
            unsafe {
                *(out_data as *mut AuStreamBasicDesc) = st.asbd;
                *io_data_size = need;
            }
            return 0;
        }
    }
    K_AUDIO_UNIT_ERR_INVALID_PROPERTY
}

pub extern "C" fn audio_unit_get_property_info(
    unit: *mut c_void,
    id: u32,
    _scope: u32,
    _element: u32,
    out_data_size: *mut u32,
    out_writable: *mut u8,
) -> i32 {
    if !unit.is_null()
        && AUDIO_UNITS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&(unit as usize))
        && id == K_AUDIO_UNIT_PROP_STREAM_FORMAT
    {
        write_out(out_data_size, core::mem::size_of::<AuStreamBasicDesc>() as u32);
        write_out(out_writable, 1);
        return 0;
    }
    write_out(out_data_size, 0);
    write_out(out_writable, 0);
    K_AUDIO_UNIT_ERR_INVALID_PROPERTY
}

pub extern "C" fn audio_unit_set_property(
    unit: *mut c_void,
    id: u32,
    _scope: u32,
    _element: u32,
    in_data: *const c_void,
    in_data_size: u32,
) -> i32 {
    if unit.is_null() || in_data.is_null() {
        return K_AUDIO_UNIT_ERR_INVALID_PROPERTY;
    }
    let mut g = AUDIO_UNITS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = g.get_mut(&(unit as usize)) else {
        return K_AUDIO_UNIT_ERR_INVALID_PROPERTY;
    };
    if id == K_AUDIO_UNIT_PROP_SET_RENDER_CALLBACK
        && (in_data_size as usize) >= core::mem::size_of::<AuRenderCallbackStruct>()
    {
        let cb = unsafe { *(in_data as *const AuRenderCallbackStruct) };
        st.render_proc = cb.input_proc;
        st.render_ref_con = cb.ref_con;
        return 0;
    }
    if id == K_AUDIO_UNIT_PROP_STREAM_FORMAT
        && (in_data_size as usize) >= core::mem::size_of::<AuStreamBasicDesc>()
    {
        st.asbd = unsafe { *(in_data as *const AuStreamBasicDesc) };
        return 0;
    }
    K_AUDIO_UNIT_ERR_INVALID_PROPERTY
}

pub extern "C" fn audio_unit_render(
    unit: *mut c_void,
    io_action_flags: *mut u32,
    in_time_stamp: *const c_void,
    in_output_bus: u32,
    in_num_frames: u32,
    io_data: *mut c_void,
) -> i32 {
    if unit.is_null() || io_data.is_null() {
        return K_AUDIO_UNIT_ERR_INVALID_PROPERTY;
    }
    let (render_proc, render_ref_con) = {
        let g = AUDIO_UNITS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(st) = g.get(&(unit as usize)) else {
            return K_AUDIO_UNIT_ERR_INVALID_PROPERTY;
        };
        (st.render_proc, st.render_ref_con)
    };
    if render_proc == 0 {
        return 0;
    }
    let mut local_flags: u32 = 0;
    let flags_ptr = if io_action_flags.is_null() {
        &raw mut local_flags
    } else {
        io_action_flags
    };
    let render_fn: extern "C" fn(
        *mut c_void,
        *mut u32,
        *const c_void,
        u32,
        u32,
        *mut c_void,
    ) -> i32 = unsafe { core::mem::transmute(render_proc) };
    render_fn(
        render_ref_con as *mut c_void,
        flags_ptr,
        in_time_stamp,
        in_output_bus,
        in_num_frames,
        io_data,
    )
}

// ============================================================================
// ForceFeedback
// ============================================================================

pub extern "C" fn ff_is_force_feedback(_hid_device: u32) -> i32 {
    FFERR_UNSUPPORTED
}

pub extern "C" fn ff_create_device(_hid_device: u32, p_device_ref: *mut *mut c_void) -> i32 {
    write_out(p_device_ref, core::ptr::null_mut());
    FFERR_UNSUPPORTED
}

pub extern "C" fn ff_release_device(_device_ref: *mut c_void) -> i32 {
    0
}

pub extern "C" fn ff_device_get_force_feedback_capabilities(
    _device_ref: *mut c_void,
    _p_caps: *mut c_void,
) -> i32 {
    FFERR_UNSUPPORTED
}

pub extern "C" fn ff_device_create_effect(
    _device_ref: *mut c_void,
    _uuid_ref: *const c_void,
    _p_effect_def: *mut c_void,
    p_effect_ref: *mut *mut c_void,
) -> i32 {
    write_out(p_effect_ref, core::ptr::null_mut());
    FFERR_UNSUPPORTED
}

pub extern "C" fn ff_device_release_effect(
    _device_ref: *mut c_void,
    _effect_ref: *mut c_void,
) -> i32 {
    0
}

pub extern "C" fn ff_effect_set_parameters(
    _effect_ref: *mut c_void,
    _p_effect: *mut c_void,
    _flags: u32,
) -> i32 {
    FFERR_UNSUPPORTED
}

pub extern "C" fn ff_effect_start(
    _effect_ref: *mut c_void,
    _iterations: u32,
    _flags: u32,
) -> i32 {
    FFERR_UNSUPPORTED
}

pub extern "C" fn ff_effect_stop(_effect_ref: *mut c_void) -> i32 {
    0
}

// ============================================================================
// IOBluetooth & CoreMIDI
// ============================================================================

pub extern "C" fn io_bluetooth_preference_set_controller_power_state(_state: c_int) {}

pub extern "C" fn midi_object_get_integer_property(
    obj: u32,
    prop: *const c_void,
    out_val: *mut i32,
) -> i32 {
    if obj == 0 {
        write_out(out_val, 0);
        return K_MIDI_UNKNOWN_PROPERTY;
    }
    if !prop.is_null() {
        if let Some(val) = crate::coremidi::lookup_midi_int_property(obj, prop) {
            write_out(out_val, val);
            return 0;
        }
        write_out(out_val, 0);
        return K_MIDI_UNKNOWN_PROPERTY;
    }
    write_out(out_val, 0);
    K_MIDI_UNKNOWN_PROPERTY
}

// ============================================================================
// Symbol Registration
// ============================================================================

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $func:expr) => {
            s.insert($name, $func as *const () as usize);
        };
    }

    // AudioToolbox (15)
    reg!("_AudioConverterNew", audio_converter_new);
    reg!("_AudioConverterConvertBuffer", audio_converter_convert_buffer);
    reg!("_AudioConverterDispose", audio_converter_dispose);
    reg!("_AudioConverterReset", audio_converter_reset);
    reg!("_AudioConverterFillComplexBuffer", audio_converter_fill_complex_buffer);
    reg!("_AudioConverterGetProperty", audio_converter_get_property);
    reg!("_AudioConverterGetPropertyInfo", audio_converter_get_property_info);
    reg!("_AudioConverterSetProperty", audio_converter_set_property);
    reg!("_AudioFormatGetPropertyInfo", audio_format_get_property_info);
    reg!("_AudioFormatGetProperty", audio_format_get_property);
    reg!("_AudioQueueNewInput", audio_queue_new_input);
    reg!("_AudioQueueDispose", audio_queue_dispose);
    reg!("_AudioQueueAllocateBuffer", audio_queue_allocate_buffer);
    reg!("_AudioQueueEnqueueBuffer", audio_queue_enqueue_buffer);
    reg!("_AudioQueueStart", audio_queue_start);
    reg!("_AudioQueueStop", audio_queue_stop);

    // AudioUnit (12)
    reg!("_AudioComponentFindNext", audio_component_find_next);
    reg!("_AudioComponentInstanceNew", audio_component_instance_new);
    reg!("_AudioComponentInstanceDispose", audio_component_instance_dispose);
    reg!("_AudioUnitInitialize", audio_unit_initialize);
    reg!("_AudioUnitUninitialize", audio_unit_uninitialize);
    reg!("_AudioUnitReset", audio_unit_reset);
    reg!("_AudioOutputUnitStart", audio_output_unit_start);
    reg!("_AudioOutputUnitStop", audio_output_unit_stop);
    reg!("_AudioUnitGetProperty", audio_unit_get_property);
    reg!("_AudioUnitGetPropertyInfo", audio_unit_get_property_info);
    reg!("_AudioUnitSetProperty", audio_unit_set_property);
    reg!("_AudioUnitRender", audio_unit_render);

    // ForceFeedback (9)
    reg!("_FFIsForceFeedback", ff_is_force_feedback);
    reg!("_FFCreateDevice", ff_create_device);
    reg!("_FFReleaseDevice", ff_release_device);
    reg!("_FFDeviceGetForceFeedbackCapabilities", ff_device_get_force_feedback_capabilities);
    reg!("_FFDeviceCreateEffect", ff_device_create_effect);
    reg!("_FFDeviceReleaseEffect", ff_device_release_effect);
    reg!("_FFEffectSetParameters", ff_effect_set_parameters);
    reg!("_FFEffectStart", ff_effect_start);
    reg!("_FFEffectStop", ff_effect_stop);

    // IOBluetooth (1)
    reg!(
        "_IOBluetoothPreferenceSetControllerPowerState",
        io_bluetooth_preference_set_controller_power_state
    );

    // CoreMIDI (1)
    reg!("_MIDIObjectGetIntegerProperty", midi_object_get_integer_property);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_all_38_audio_hw_symbols_and_zeroes_out_params() {
        let mut syms = HashMap::new();
        register_symbols(&mut syms);

        let expected = [
            "_AudioConverterNew",
            "_AudioConverterConvertBuffer",
            "_AudioConverterDispose",
            "_AudioConverterReset",
            "_AudioConverterFillComplexBuffer",
            "_AudioConverterGetProperty",
            "_AudioConverterGetPropertyInfo",
            "_AudioConverterSetProperty",
            "_AudioFormatGetPropertyInfo",
            "_AudioFormatGetProperty",
            "_AudioQueueNewInput",
            "_AudioQueueDispose",
            "_AudioQueueAllocateBuffer",
            "_AudioQueueEnqueueBuffer",
            "_AudioQueueStart",
            "_AudioQueueStop",
            "_AudioComponentFindNext",
            "_AudioComponentInstanceNew",
            "_AudioComponentInstanceDispose",
            "_AudioUnitInitialize",
            "_AudioUnitUninitialize",
            "_AudioUnitReset",
            "_AudioOutputUnitStart",
            "_AudioOutputUnitStop",
            "_AudioUnitGetProperty",
            "_AudioUnitGetPropertyInfo",
            "_AudioUnitSetProperty",
            "_AudioUnitRender",
            "_FFIsForceFeedback",
            "_FFCreateDevice",
            "_FFReleaseDevice",
            "_FFDeviceGetForceFeedbackCapabilities",
            "_FFDeviceCreateEffect",
            "_FFDeviceReleaseEffect",
            "_FFEffectSetParameters",
            "_FFEffectStart",
            "_FFEffectStop",
            "_IOBluetoothPreferenceSetControllerPowerState",
            "_MIDIObjectGetIntegerProperty",
        ];

        assert_eq!(expected.len(), 39);
        assert_eq!(syms.len(), 39);
        for name in expected {
            let addr = syms.get(name).copied().unwrap_or(0);
            assert_ne!(addr, 0, "missing or null symbol: {name}");
        }

        // Verify out-pointers and out-sizes are safely zeroed/nulled on error returns
        let sentinel = 0xDEAD_BEEF_usize as *mut c_void;

        let mut out_conv = sentinel;
        assert_eq!(
            audio_converter_new(core::ptr::null(), core::ptr::null(), &raw mut out_conv),
            -50
        );
        assert!(out_conv.is_null());

        let mut conv_size = 99u32;
        let mut conv_writable = 1u8;
        assert_eq!(
            audio_converter_get_property_info(
                core::ptr::null_mut(),
                0,
                &raw mut conv_size,
                &raw mut conv_writable
            ),
            -50
        );
        assert_eq!(conv_size, 0);
        assert_eq!(conv_writable, 0);

        let mut fmt_size = 77u32;
        assert_eq!(
            audio_format_get_property_info(0, 0, core::ptr::null(), &raw mut fmt_size),
            -50
        );
        assert_eq!(fmt_size, 0);

        let mut out_aq = sentinel;
        assert_eq!(
            audio_queue_new_input(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                core::ptr::null(),
                0,
                &raw mut out_aq
            ),
            -50
        );
        assert!(out_aq.is_null());

        let mut out_buf = sentinel;
        assert_eq!(
            audio_queue_allocate_buffer(core::ptr::null_mut(), 1024, &raw mut out_buf),
            -50
        );
        assert!(out_buf.is_null());

        assert!(audio_component_find_next(core::ptr::null_mut(), core::ptr::null()).is_null());

        let mut out_inst = sentinel;
        assert_eq!(
            audio_component_instance_new(core::ptr::null_mut(), &raw mut out_inst),
            -3000
        );
        assert!(out_inst.is_null());

        let mut unit_size = 42u32;
        let mut unit_writable = 1u8;
        assert_eq!(
            audio_unit_get_property_info(
                core::ptr::null_mut(),
                0,
                0,
                0,
                &raw mut unit_size,
                &raw mut unit_writable
            ),
            -10879
        );
        assert_eq!(unit_size, 0);
        assert_eq!(unit_writable, 0);

        let mut ff_dev = sentinel;
        assert_eq!(ff_create_device(0, &raw mut ff_dev), FFERR_UNSUPPORTED);
        assert!(ff_dev.is_null());

        let mut ff_eff = sentinel;
        assert_eq!(
            ff_device_create_effect(
                core::ptr::null_mut(),
                core::ptr::null(),
                core::ptr::null_mut(),
                &raw mut ff_eff
            ),
            FFERR_UNSUPPORTED
        );
        assert!(ff_eff.is_null());

        io_bluetooth_preference_set_controller_power_state(1);

        let mut midi_val = 123i32;
        assert_eq!(
            midi_object_get_integer_property(0, core::ptr::null(), &raw mut midi_val),
            -10835
        );
        assert_eq!(midi_val, 0);

        // Also ensure null out-pointers do not panic or crash
        assert_eq!(
            audio_converter_new(core::ptr::null(), core::ptr::null(), core::ptr::null_mut()),
            -50
        );
        assert_eq!(
            audio_converter_get_property_info(
                core::ptr::null_mut(),
                0,
                core::ptr::null_mut(),
                core::ptr::null_mut()
            ),
            -50
        );
        assert_eq!(
            audio_format_get_property_info(0, 0, core::ptr::null(), core::ptr::null_mut()),
            -50
        );
        assert_eq!(
            audio_queue_new_input(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                core::ptr::null(),
                0,
                core::ptr::null_mut()
            ),
            -50
        );
        assert_eq!(
            audio_queue_allocate_buffer(core::ptr::null_mut(), 0, core::ptr::null_mut()),
            -50
        );
        assert_eq!(
            audio_component_instance_new(core::ptr::null_mut(), core::ptr::null_mut()),
            -3000
        );
        assert_eq!(
            audio_unit_get_property_info(
                core::ptr::null_mut(),
                0,
                0,
                0,
                core::ptr::null_mut(),
                core::ptr::null_mut()
            ),
            -10879
        );
        assert_eq!(ff_create_device(0, core::ptr::null_mut()), FFERR_UNSUPPORTED);
        assert_eq!(
            ff_device_create_effect(
                core::ptr::null_mut(),
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut()
            ),
            FFERR_UNSUPPORTED
        );
        assert_eq!(
            midi_object_get_integer_property(0, core::ptr::null(), core::ptr::null_mut()),
            -10835
        );
    }
}
