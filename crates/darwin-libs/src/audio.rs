//! CoreAudio Clock (`CAClock*`) and AudioToolbox native ABI thunks.
//!
//! Provides a real monotonic-time-backed `CAClockRef` implementation supporting:
//! - lifecycle (`CAClockNew`, `CAClockDispose`)
//! - transport (`CAClockStart`, `CAClockStop`, `CAClockArm`, `CAClockDisarm`)
//! - play rate & tempo (`CAClockSetPlayRate`, `CAClockGetPlayRate`, `CAClockGetCurrentTempo`, `CAClockSetCurrentTempo`)
//! - time queries & conversion (`CAClockGetCurrentTime`, `CAClockSetCurrentTime`, `CAClockGetStartTime`, `CAClockTranslateTime`)
//! - SMPTE & bar/beat helpers (`CAClockSecondsToSMPTETime`, `CAClockSMPTETimeToSeconds`, `CAClockBeatsToBarBeatTime`, `CAClockBarBeatTimeToBeats`)
//! - properties (`CAClockGetPropertyInfo`, `CAClockGetProperty`, `CAClockSetProperty`)
//! - listener callbacks (`CAClockAddListener`, `CAClockRemoveListener`)

use std::collections::HashMap;
use std::ffi::c_void;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

// ============================================================================
// Constants & C ABI types (`<AudioToolbox/CoreAudioClock.h>`)
// ============================================================================

const NO_ERR: i32 = 0;
const PARAM_ERR: i32 = -50;
const K_CACLOCK_ERROR_UNKNOWN_PROPERTY: i32 = -66816;
const K_CACLOCK_ERROR_INVALID_PROPERTY_SIZE: i32 = -66815;
const K_CACLOCK_ERROR_INVALID_TIME_FORMAT: i32 = -66814;

const K_CACLOCK_TIME_FORMAT_HOST_TIME: u32 = u32::from_be_bytes(*b"host");
const K_CACLOCK_TIME_FORMAT_SAMPLES: u32 = u32::from_be_bytes(*b"smpl");
const K_CACLOCK_TIME_FORMAT_BEATS: u32 = u32::from_be_bytes(*b"beat");
const K_CACLOCK_TIME_FORMAT_SECONDS: u32 = u32::from_be_bytes(*b"secs");
const K_CACLOCK_TIME_FORMAT_SMPTE_SECONDS: u32 = u32::from_be_bytes(*b"smps");
const K_CACLOCK_TIME_FORMAT_SMPTE_TIME: u32 = u32::from_be_bytes(*b"smpt");

const K_CACLOCK_MESSAGE_START_TIME_SET: u32 = u32::from_be_bytes(*b"stim");
const K_CACLOCK_MESSAGE_STARTED: u32 = u32::from_be_bytes(*b"strt");
const K_CACLOCK_MESSAGE_STOPPED: u32 = u32::from_be_bytes(*b"stop");
const K_CACLOCK_MESSAGE_ARMED: u32 = u32::from_be_bytes(*b"armd");
const K_CACLOCK_MESSAGE_DISARMED: u32 = u32::from_be_bytes(*b"darm");
const K_CACLOCK_MESSAGE_PROPERTY_CHANGED: u32 = u32::from_be_bytes(*b"pchg");

const K_CACLOCK_PROP_INTERNAL_TIMEBASE: u32 = u32::from_be_bytes(*b"intb");
const K_CACLOCK_PROP_TIMEBASE_SOURCE: u32 = u32::from_be_bytes(*b"itbs");
const K_CACLOCK_PROP_SYNC_MODE: u32 = u32::from_be_bytes(*b"synm");
const K_CACLOCK_PROP_SYNC_SOURCE: u32 = u32::from_be_bytes(*b"syns");
const K_CACLOCK_PROP_SMPTE_FORMAT: u32 = u32::from_be_bytes(*b"smpf");
const K_CACLOCK_PROP_SMPTE_OFFSET: u32 = u32::from_be_bytes(*b"smpo");
const K_CACLOCK_PROP_MTC_FREEWHEEL_TIME: u32 = u32::from_be_bytes(*b"mtfw");
const K_CACLOCK_PROP_SEND_MIDI_SPP: u32 = u32::from_be_bytes(*b"mspp");

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SMPTETime {
    pub m_subframes: i16,
    pub m_subframe_divisor: i16,
    pub m_counter: u32,
    pub m_type: u32,
    pub m_flags: u32,
    pub m_hours: i16,
    pub m_minutes: i16,
    pub m_seconds: i16,
    pub m_frames: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union CAClockTimeUnion {
    pub host_time: u64,
    pub samples: f64,
    pub beats: f64,
    pub seconds: f64,
    pub smpte: SMPTETime,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CAClockTime {
    pub format: u32,
    pub reserved: u32,
    pub time: CAClockTimeUnion,
}

impl Default for CAClockTime {
    fn default() -> Self {
        Self {
            format: K_CACLOCK_TIME_FORMAT_SECONDS,
            reserved: 0,
            time: CAClockTimeUnion { seconds: 0.0 },
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CABarBeatTime {
    pub bar: i32,
    pub beat: u16,
    pub subbeat: u16,
    pub subbeat_divisor: u16,
    pub reserved: u16,
}

type CAClockListenerProc = extern "C" fn(*mut c_void, u32, *const c_void);

#[derive(Clone, Copy, PartialEq, Eq)]
struct ClockListener {
    proc: usize,
    user_data: usize,
}

struct CAClockState {
    running: bool,
    armed: bool,
    play_rate: f64,
    tempo_bpm: f64,
    sample_rate: f64,
    smpte_fps: f64,
    /// Anchor time in seconds at `anchor_host_ns`.
    anchor_seconds: f64,
    /// Host time (nanoseconds since process epoch) when `anchor_seconds` was captured.
    anchor_host_ns: u64,
    /// Start time in seconds (for `CAClockGetStartTime`).
    start_seconds: f64,
    properties: HashMap<u32, Vec<u8>>,
    listeners: Vec<ClockListener>,
}

struct CAClockObj {
    state: Mutex<CAClockState>,
}

fn process_epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

fn current_host_time_ns() -> u64 {
    process_epoch().elapsed().as_nanos() as u64
}

impl CAClockState {
    fn new() -> Self {
        let mut properties = HashMap::new();
        // Default internal timebase = host time ('host')
        properties.insert(
            K_CACLOCK_PROP_INTERNAL_TIMEBASE,
            K_CACLOCK_TIME_FORMAT_HOST_TIME.to_ne_bytes().to_vec(),
        );
        // Default sync mode = internal ('intr')
        properties.insert(
            K_CACLOCK_PROP_SYNC_MODE,
            u32::from_be_bytes(*b"intr").to_ne_bytes().to_vec(),
        );
        // Default SMPTE format = 30fps (kSMPTETimeType30 = 3)
        properties.insert(K_CACLOCK_PROP_SMPTE_FORMAT, 3u32.to_ne_bytes().to_vec());
        // Default SMPTE offset = 0.0 seconds
        properties.insert(K_CACLOCK_PROP_SMPTE_OFFSET, 0.0f64.to_ne_bytes().to_vec());
        // Default MTC freewheel time = 1.0 seconds
        properties.insert(K_CACLOCK_PROP_MTC_FREEWHEEL_TIME, 1.0f64.to_ne_bytes().to_vec());
        // Default SendMIDISPP = 0 (false)
        properties.insert(K_CACLOCK_PROP_SEND_MIDI_SPP, 0u32.to_ne_bytes().to_vec());

        Self {
            running: false,
            armed: false,
            play_rate: 1.0,
            tempo_bpm: 120.0,
            sample_rate: 48_000.0,
            smpte_fps: 30.0,
            anchor_seconds: 0.0,
            anchor_host_ns: current_host_time_ns(),
            start_seconds: 0.0,
            properties,
            listeners: Vec::new(),
        }
    }

    fn current_seconds(&self, now_ns: u64) -> f64 {
        if !self.running {
            return self.anchor_seconds;
        }
        let dt = now_ns.saturating_sub(self.anchor_host_ns) as f64 / 1_000_000_000.0;
        self.anchor_seconds + dt * self.play_rate
    }

    fn seconds_to_clock_time(&self, secs: f64, now_ns: u64, fmt: u32) -> Result<CAClockTime, i32> {
        let mut out = CAClockTime {
            format: fmt,
            reserved: 0,
            time: CAClockTimeUnion { seconds: 0.0 },
        };
        match fmt {
            K_CACLOCK_TIME_FORMAT_SECONDS | K_CACLOCK_TIME_FORMAT_SMPTE_SECONDS => {
                out.time = CAClockTimeUnion { seconds: secs };
            }
            K_CACLOCK_TIME_FORMAT_BEATS => {
                out.time = CAClockTimeUnion {
                    beats: secs * (self.tempo_bpm / 60.0),
                };
            }
            K_CACLOCK_TIME_FORMAT_SAMPLES => {
                out.time = CAClockTimeUnion {
                    samples: secs * self.sample_rate,
                };
            }
            K_CACLOCK_TIME_FORMAT_HOST_TIME => {
                let delta_secs = if self.play_rate.abs() > 1e-9 {
                    (secs - self.anchor_seconds) / self.play_rate
                } else {
                    0.0
                };
                let target_ns = if self.running {
                    (self.anchor_host_ns as f64 + delta_secs * 1_000_000_000.0).max(0.0) as u64
                } else {
                    now_ns
                };
                out.time = CAClockTimeUnion {
                    host_time: target_ns,
                };
            }
            K_CACLOCK_TIME_FORMAT_SMPTE_TIME => {
                out.time = CAClockTimeUnion {
                    smpte: seconds_to_smpte(secs, self.smpte_fps, 80),
                };
            }
            _ => return Err(K_CACLOCK_ERROR_INVALID_TIME_FORMAT),
        }
        Ok(out)
    }

    fn clock_time_to_seconds(&self, t: &CAClockTime) -> Result<f64, i32> {
        unsafe {
            match t.format {
                K_CACLOCK_TIME_FORMAT_SECONDS | K_CACLOCK_TIME_FORMAT_SMPTE_SECONDS => {
                    Ok(t.time.seconds)
                }
                K_CACLOCK_TIME_FORMAT_BEATS => {
                    let bpm = if self.tempo_bpm > 0.0 { self.tempo_bpm } else { 120.0 };
                    Ok(t.time.beats * 60.0 / bpm)
                }
                K_CACLOCK_TIME_FORMAT_SAMPLES => {
                    let sr = if self.sample_rate > 0.0 {
                        self.sample_rate
                    } else {
                        48_000.0
                    };
                    Ok(t.time.samples / sr)
                }
                K_CACLOCK_TIME_FORMAT_HOST_TIME => {
                    let dt = (t.time.host_time as f64 - self.anchor_host_ns as f64)
                        / 1_000_000_000.0;
                    Ok(self.anchor_seconds + dt * self.play_rate)
                }
                K_CACLOCK_TIME_FORMAT_SMPTE_TIME => {
                    Ok(smpte_to_seconds(&t.time.smpte, self.smpte_fps))
                }
                _ => Err(K_CACLOCK_ERROR_INVALID_TIME_FORMAT),
            }
        }
    }
}

fn seconds_to_smpte(secs: f64, fps: f64, subframe_divisor: u16) -> SMPTETime {
    let fps = if fps > 0.0 { fps } else { 30.0 };
    let clamped = secs.max(0.0);
    let total_secs = clamped.floor() as u64;
    let frac = clamped - total_secs as f64;
    let hours = (total_secs / 3600) as i16;
    let minutes = ((total_secs % 3600) / 60) as i16;
    let seconds = (total_secs % 60) as i16;
    let exact_frames = frac * fps;
    let frames = exact_frames.floor() as i16;
    let subframes = ((exact_frames - frames as f64) * subframe_divisor as f64).floor() as i16;
    SMPTETime {
        m_subframes: subframes,
        m_subframe_divisor: subframe_divisor as i16,
        m_counter: (clamped * fps).floor() as u32,
        m_type: 3, // kSMPTETimeType30
        m_flags: 1, // kSMPTETimeValid
        m_hours: hours,
        m_minutes: minutes,
        m_seconds: seconds,
        m_frames: frames,
    }
}

fn smpte_to_seconds(smpte: &SMPTETime, fps: f64) -> f64 {
    let fps = if fps > 0.0 { fps } else { 30.0 };
    let div = if smpte.m_subframe_divisor > 0 {
        smpte.m_subframe_divisor as f64
    } else {
        80.0
    };
    (smpte.m_hours as f64) * 3600.0
        + (smpte.m_minutes as f64) * 60.0
        + (smpte.m_seconds as f64)
        + (smpte.m_frames as f64 + smpte.m_subframes as f64 / div) / fps
}

fn notify_listeners(listeners: &[ClockListener], msg: u32, param: *const c_void) {
    for l in listeners {
        if l.proc != 0 {
            let f: CAClockListenerProc = unsafe { core::mem::transmute(l.proc) };
            f(l.user_data as *mut c_void, msg, param);
        }
    }
}

// ============================================================================
// Exported `CAClock*` C ABI thunks
// ============================================================================

pub extern "C" fn ca_clock_new(_reserved_flags: u32, out_clock: *mut *mut c_void) -> i32 {
    if out_clock.is_null() {
        return PARAM_ERR;
    }
    let obj = Box::new(CAClockObj {
        state: Mutex::new(CAClockState::new()),
    });
    unsafe {
        *out_clock = Box::into_raw(obj) as *mut c_void;
    }
    NO_ERR
}

pub extern "C" fn ca_clock_dispose(clock: *mut c_void) -> i32 {
    if clock.is_null() {
        return PARAM_ERR;
    }
    unsafe {
        drop(Box::from_raw(clock as *mut CAClockObj));
    }
    NO_ERR
}

pub extern "C" fn ca_clock_get_property_info(
    clock: *mut c_void,
    prop_id: u32,
    out_size: *mut u32,
    out_writable: *mut u8,
) -> i32 {
    if clock.is_null() {
        return PARAM_ERR;
    }
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let st = obj.state.lock().unwrap();
    let size = if let Some(val) = st.properties.get(&prop_id) {
        val.len() as u32
    } else {
        match prop_id {
            K_CACLOCK_PROP_INTERNAL_TIMEBASE
            | K_CACLOCK_PROP_SYNC_MODE
            | K_CACLOCK_PROP_SMPTE_FORMAT
            | K_CACLOCK_PROP_SEND_MIDI_SPP => 4,
            K_CACLOCK_PROP_TIMEBASE_SOURCE
            | K_CACLOCK_PROP_SYNC_SOURCE
            | K_CACLOCK_PROP_SMPTE_OFFSET
            | K_CACLOCK_PROP_MTC_FREEWHEEL_TIME => 8,
            _ => return K_CACLOCK_ERROR_UNKNOWN_PROPERTY,
        }
    };
    if !out_size.is_null() {
        unsafe { *out_size = size };
    }
    if !out_writable.is_null() {
        unsafe { *out_writable = 1 };
    }
    NO_ERR
}

pub extern "C" fn ca_clock_get_property(
    clock: *mut c_void,
    prop_id: u32,
    io_data_size: *mut u32,
    out_data: *mut c_void,
) -> i32 {
    if clock.is_null() || io_data_size.is_null() || out_data.is_null() {
        return PARAM_ERR;
    }
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let st = obj.state.lock().unwrap();
    let Some(val) = st.properties.get(&prop_id) else {
        return K_CACLOCK_ERROR_UNKNOWN_PROPERTY;
    };
    let cap = unsafe { *io_data_size } as usize;
    if cap < val.len() {
        return K_CACLOCK_ERROR_INVALID_PROPERTY_SIZE;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(val.as_ptr(), out_data as *mut u8, val.len());
        *io_data_size = val.len() as u32;
    }
    NO_ERR
}

pub extern "C" fn ca_clock_set_property(
    clock: *mut c_void,
    prop_id: u32,
    data_size: u32,
    in_data: *const c_void,
) -> i32 {
    if clock.is_null() || (data_size > 0 && in_data.is_null()) {
        return PARAM_ERR;
    }
    let bytes = if data_size > 0 {
        unsafe { core::slice::from_raw_parts(in_data as *const u8, data_size as usize) }.to_vec()
    } else {
        Vec::new()
    };
    let listeners = {
        let obj = unsafe { &*(clock as *const CAClockObj) };
        let mut st = obj.state.lock().unwrap();
        if prop_id == K_CACLOCK_PROP_SMPTE_FORMAT && bytes.len() >= 4 {
            let smpte_type = u32::from_ne_bytes(bytes[..4].try_into().unwrap());
            st.smpte_fps = match smpte_type {
                0 => 24.0,
                1 => 25.0,
                2 | 5 => 29.97,
                3 => 30.0,
                4 => 29.97,
                6 => 60.0,
                7 => 59.94,
                8 => 60.0,
                9 => 59.94,
                10 => 23.976,
                _ => 30.0,
            };
        }
        st.properties.insert(prop_id, bytes);
        st.listeners.clone()
    };
    notify_listeners(
        &listeners,
        K_CACLOCK_MESSAGE_PROPERTY_CHANGED,
        (&raw const prop_id) as *const c_void,
    );
    NO_ERR
}

pub extern "C" fn ca_clock_add_listener(
    clock: *mut c_void,
    listener_proc: *const c_void,
    user_data: *mut c_void,
) -> i32 {
    if clock.is_null() || listener_proc.is_null() {
        return PARAM_ERR;
    }
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let mut st = obj.state.lock().unwrap();
    let entry = ClockListener {
        proc: listener_proc as usize,
        user_data: user_data as usize,
    };
    if !st.listeners.contains(&entry) {
        st.listeners.push(entry);
    }
    NO_ERR
}

pub extern "C" fn ca_clock_remove_listener(
    clock: *mut c_void,
    listener_proc: *const c_void,
    user_data: *mut c_void,
) -> i32 {
    if clock.is_null() {
        return PARAM_ERR;
    }
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let mut st = obj.state.lock().unwrap();
    st.listeners
        .retain(|l| !(l.proc == listener_proc as usize && l.user_data == user_data as usize));
    NO_ERR
}

pub extern "C" fn ca_clock_set_current_time(
    clock: *mut c_void,
    in_time: *const CAClockTime,
) -> i32 {
    if clock.is_null() || in_time.is_null() {
        return PARAM_ERR;
    }
    let t = unsafe { *in_time };
    let listeners = {
        let obj = unsafe { &*(clock as *const CAClockObj) };
        let mut st = obj.state.lock().unwrap();
        let secs = match st.clock_time_to_seconds(&t) {
            Ok(s) => s,
            Err(e) => return e,
        };
        st.anchor_seconds = secs;
        st.anchor_host_ns = current_host_time_ns();
        st.start_seconds = secs;
        st.listeners.clone()
    };
    notify_listeners(
        &listeners,
        K_CACLOCK_MESSAGE_START_TIME_SET,
        (&raw const t) as *const c_void,
    );
    NO_ERR
}

pub extern "C" fn ca_clock_get_current_time(
    clock: *mut c_void,
    time_format: u32,
    out_time: *mut CAClockTime,
) -> i32 {
    if clock.is_null() || out_time.is_null() {
        return PARAM_ERR;
    }
    let now = current_host_time_ns();
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let st = obj.state.lock().unwrap();
    let secs = st.current_seconds(now);
    match st.seconds_to_clock_time(secs, now, time_format) {
        Ok(ct) => {
            unsafe { *out_time = ct };
            NO_ERR
        }
        Err(e) => e,
    }
}

pub extern "C" fn ca_clock_get_start_time(
    clock: *mut c_void,
    time_format: u32,
    out_time: *mut CAClockTime,
) -> i32 {
    if clock.is_null() || out_time.is_null() {
        return PARAM_ERR;
    }
    let now = current_host_time_ns();
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let st = obj.state.lock().unwrap();
    match st.seconds_to_clock_time(st.start_seconds, now, time_format) {
        Ok(ct) => {
            unsafe { *out_time = ct };
            NO_ERR
        }
        Err(e) => e,
    }
}

pub extern "C" fn ca_clock_translate_time(
    clock: *mut c_void,
    in_time: *const CAClockTime,
    output_format: u32,
    out_time: *mut CAClockTime,
) -> i32 {
    if clock.is_null() || in_time.is_null() || out_time.is_null() {
        return PARAM_ERR;
    }
    let t = unsafe { *in_time };
    let now = current_host_time_ns();
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let st = obj.state.lock().unwrap();
    let secs = match st.clock_time_to_seconds(&t) {
        Ok(s) => s,
        Err(e) => return e,
    };
    match st.seconds_to_clock_time(secs, now, output_format) {
        Ok(ct) => {
            unsafe { *out_time = ct };
            NO_ERR
        }
        Err(e) => e,
    }
}

pub extern "C" fn ca_clock_start(clock: *mut c_void) -> i32 {
    if clock.is_null() {
        return PARAM_ERR;
    }
    let now = current_host_time_ns();
    let listeners = {
        let obj = unsafe { &*(clock as *const CAClockObj) };
        let mut st = obj.state.lock().unwrap();
        if !st.running {
            st.anchor_host_ns = now;
            st.running = true;
        }
        st.listeners.clone()
    };
    notify_listeners(
        &listeners,
        K_CACLOCK_MESSAGE_STARTED,
        (&raw const now) as *const c_void,
    );
    NO_ERR
}

pub extern "C" fn ca_clock_stop(clock: *mut c_void) -> i32 {
    if clock.is_null() {
        return PARAM_ERR;
    }
    let now = current_host_time_ns();
    let listeners = {
        let obj = unsafe { &*(clock as *const CAClockObj) };
        let mut st = obj.state.lock().unwrap();
        if st.running {
            st.anchor_seconds = st.current_seconds(now);
            st.anchor_host_ns = now;
            st.running = false;
        }
        st.listeners.clone()
    };
    notify_listeners(
        &listeners,
        K_CACLOCK_MESSAGE_STOPPED,
        (&raw const now) as *const c_void,
    );
    NO_ERR
}

pub extern "C" fn ca_clock_arm(clock: *mut c_void) -> i32 {
    if clock.is_null() {
        return PARAM_ERR;
    }
    let listeners = {
        let obj = unsafe { &*(clock as *const CAClockObj) };
        let mut st = obj.state.lock().unwrap();
        st.armed = true;
        st.listeners.clone()
    };
    notify_listeners(&listeners, K_CACLOCK_MESSAGE_ARMED, core::ptr::null());
    NO_ERR
}

pub extern "C" fn ca_clock_disarm(clock: *mut c_void) -> i32 {
    if clock.is_null() {
        return PARAM_ERR;
    }
    let listeners = {
        let obj = unsafe { &*(clock as *const CAClockObj) };
        let mut st = obj.state.lock().unwrap();
        st.armed = false;
        st.listeners.clone()
    };
    notify_listeners(&listeners, K_CACLOCK_MESSAGE_DISARMED, core::ptr::null());
    NO_ERR
}

pub extern "C" fn ca_clock_set_play_rate(clock: *mut c_void, play_rate: f64) -> i32 {
    if clock.is_null() {
        return PARAM_ERR;
    }
    let now = current_host_time_ns();
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let mut st = obj.state.lock().unwrap();
    if st.running {
        st.anchor_seconds = st.current_seconds(now);
        st.anchor_host_ns = now;
    }
    st.play_rate = play_rate;
    NO_ERR
}

pub extern "C" fn ca_clock_get_play_rate(clock: *mut c_void, out_play_rate: *mut f64) -> i32 {
    if clock.is_null() || out_play_rate.is_null() {
        return PARAM_ERR;
    }
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let st = obj.state.lock().unwrap();
    unsafe { *out_play_rate = st.play_rate };
    NO_ERR
}

pub extern "C" fn ca_clock_get_current_tempo(
    clock: *mut c_void,
    out_tempo: *mut f64,
    out_timestamp: *mut CAClockTime,
) -> i32 {
    if clock.is_null() || out_tempo.is_null() {
        return PARAM_ERR;
    }
    let now = current_host_time_ns();
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let st = obj.state.lock().unwrap();
    unsafe { *out_tempo = st.tempo_bpm };
    if !out_timestamp.is_null() {
        let secs = st.current_seconds(now);
        if let Ok(ct) = st.seconds_to_clock_time(secs, now, K_CACLOCK_TIME_FORMAT_BEATS) {
            unsafe { *out_timestamp = ct };
        }
    }
    NO_ERR
}

pub extern "C" fn ca_clock_set_current_tempo(
    clock: *mut c_void,
    tempo: f64,
    _timestamp: *const CAClockTime,
) -> i32 {
    if clock.is_null() || tempo <= 0.0 {
        return PARAM_ERR;
    }
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let mut st = obj.state.lock().unwrap();
    st.tempo_bpm = tempo;
    NO_ERR
}

pub extern "C" fn ca_clock_seconds_to_smpte_time(
    clock: *mut c_void,
    in_seconds: f64,
    in_subframe_divisor: u16,
    out_smpte: *mut SMPTETime,
) -> i32 {
    if clock.is_null() || out_smpte.is_null() {
        return PARAM_ERR;
    }
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let st = obj.state.lock().unwrap();
    let div = if in_subframe_divisor == 0 { 80 } else { in_subframe_divisor };
    unsafe { *out_smpte = seconds_to_smpte(in_seconds, st.smpte_fps, div) };
    NO_ERR
}

pub extern "C" fn ca_clock_smpte_time_to_seconds(
    clock: *mut c_void,
    in_smpte: *const SMPTETime,
    out_seconds: *mut f64,
) -> i32 {
    if clock.is_null() || in_smpte.is_null() || out_seconds.is_null() {
        return PARAM_ERR;
    }
    let obj = unsafe { &*(clock as *const CAClockObj) };
    let st = obj.state.lock().unwrap();
    unsafe { *out_seconds = smpte_to_seconds(&*in_smpte, st.smpte_fps) };
    NO_ERR
}

pub extern "C" fn ca_clock_beats_to_bar_beat_time(
    clock: *mut c_void,
    in_beats: f64,
    in_subbeat_divisor: u16,
    out_bar_beat: *mut CABarBeatTime,
) -> i32 {
    if clock.is_null() || out_bar_beat.is_null() {
        return PARAM_ERR;
    }
    let div = if in_subbeat_divisor == 0 { 480 } else { in_subbeat_divisor };
    let b = in_beats.max(0.0);
    let whole_beats = b.floor() as i32;
    let bar = whole_beats / 4 + 1;
    let beat = (whole_beats % 4) as u16 + 1;
    let subbeat = ((b - whole_beats as f64) * div as f64).floor() as u16;
    unsafe {
        *out_bar_beat = CABarBeatTime {
            bar,
            beat,
            subbeat,
            subbeat_divisor: div,
            reserved: 0,
        };
    }
    NO_ERR
}

pub extern "C" fn ca_clock_bar_beat_time_to_beats(
    clock: *mut c_void,
    in_bar_beat: *const CABarBeatTime,
    out_beats: *mut f64,
) -> i32 {
    if clock.is_null() || in_bar_beat.is_null() || out_beats.is_null() {
        return PARAM_ERR;
    }
    let bb = unsafe { *in_bar_beat };
    let div = if bb.subbeat_divisor == 0 {
        480.0
    } else {
        bb.subbeat_divisor as f64
    };
    let bars = (bb.bar - 1).max(0) as f64;
    let beats = (bb.beat.saturating_sub(1)) as f64;
    unsafe {
        *out_beats = bars * 4.0 + beats + (bb.subbeat as f64 / div);
    }
    NO_ERR
}

// ============================================================================
// AudioToolbox (AUListener, AudioFile, MusicSequence/Player/Track/Iterator),
// AudioUnit & CoreAudio Device IO shims
// ============================================================================

pub extern "C" fn audio_return_ok() -> i32 {
    NO_ERR
}

pub extern "C" fn audio_return_param_err() -> i32 {
    PARAM_ERR
}

pub extern "C" fn au_create_out_ptr_arg3(
    _a0: *const c_void,
    _a1: *const c_void,
    _a2: *const c_void,
    out_ptr: *mut *mut c_void,
) -> i32 {
    if !out_ptr.is_null() {
        unsafe { *out_ptr = Box::into_raw(Box::new(0u64)) as *mut c_void };
    }
    NO_ERR
}

pub extern "C" fn au_listener_create(
    _proc: *const c_void,
    _user: *mut c_void,
    _run_loop: *const c_void,
    _run_loop_mode: *const c_void,
    _notif_interval: f32,
    out_listener: *mut *mut c_void,
) -> i32 {
    if !out_listener.is_null() {
        unsafe { *out_listener = Box::into_raw(Box::new(0u64)) as *mut c_void };
    }
    NO_ERR
}

pub extern "C" fn au_event_listener_create(
    _proc: *const c_void,
    _user: *mut c_void,
    _run_loop: *const c_void,
    _run_loop_mode: *const c_void,
    _notif_interval: f32,
    _granularity: f32,
    out_listener: *mut *mut c_void,
) -> i32 {
    if !out_listener.is_null() {
        unsafe { *out_listener = Box::into_raw(Box::new(0u64)) as *mut c_void };
    }
    NO_ERR
}

pub extern "C" fn au_dispose_box(ptr: *mut c_void) -> i32 {
    if !ptr.is_null() {
        unsafe { drop(Box::from_raw(ptr as *mut u64)) };
    }
    NO_ERR
}

pub extern "C" fn music_new_handle(out_handle: *mut *mut c_void) -> i32 {
    if out_handle.is_null() {
        return PARAM_ERR;
    }
    unsafe { *out_handle = Box::into_raw(Box::new(0u64)) as *mut c_void };
    NO_ERR
}

pub extern "C" fn music_new_event_iterator(
    _track: *const c_void,
    out_iter: *mut *mut c_void,
) -> i32 {
    music_new_handle(out_iter)
}

pub extern "C" fn music_event_iterator_has_next(
    _iter: *const c_void,
    out_has_next: *mut u8,
) -> i32 {
    if !out_has_next.is_null() {
        unsafe { *out_has_next = 0 };
    }
    NO_ERR
}

pub extern "C" fn music_event_iterator_get_info(
    _iter: *const c_void,
    out_time: *mut f64,
    out_type: *mut u32,
    out_data: *mut *const c_void,
    out_size: *mut u32,
) -> i32 {
    if !out_time.is_null() { unsafe { *out_time = 0.0 }; }
    if !out_type.is_null() { unsafe { *out_type = 0 }; }
    if !out_data.is_null() { unsafe { *out_data = core::ptr::null() }; }
    if !out_size.is_null() { unsafe { *out_size = 0 }; }
    -10857 // kAudioToolboxErr_EndOfTrack
}

pub extern "C" fn music_player_get_f64(_player: *const c_void, out_val: *mut f64) -> i32 {
    if !out_val.is_null() {
        unsafe { *out_val = 0.0 };
    }
    NO_ERR
}

pub extern "C" fn music_player_get_play_rate(_player: *const c_void, out_rate: *mut f64) -> i32 {
    if !out_rate.is_null() {
        unsafe { *out_rate = 1.0 };
    }
    NO_ERR
}

pub extern "C" fn music_player_get_host_time_for_beats(
    _player: *const c_void,
    beats: f64,
    out_host_time: *mut u64,
) -> i32 {
    if !out_host_time.is_null() {
        unsafe { *out_host_time = (beats.max(0.0) * 0.5 * 1_000_000_000.0) as u64 };
    }
    NO_ERR
}

pub extern "C" fn music_player_get_beats_for_host_time(
    _player: *const c_void,
    host_time: u64,
    out_beats: *mut f64,
) -> i32 {
    if !out_beats.is_null() {
        unsafe { *out_beats = (host_time as f64) / 500_000_000.0 };
    }
    NO_ERR
}

pub extern "C" fn music_seq_get_seconds_for_beats(
    _seq: *const c_void,
    beats: f64,
    out_secs: *mut f64,
) -> i32 {
    if !out_secs.is_null() {
        unsafe { *out_secs = beats * 0.5 };
    }
    NO_ERR
}

pub extern "C" fn music_seq_get_beats_for_seconds(
    _seq: *const c_void,
    secs: f64,
    out_beats: *mut f64,
) -> i32 {
    if !out_beats.is_null() {
        unsafe { *out_beats = secs * 2.0 };
    }
    NO_ERR
}

pub extern "C" fn music_seq_beats_to_bar_beat(
    _seq: *const c_void,
    beats: f64,
    subbeat_div: u32,
    out_bb: *mut CABarBeatTime,
) -> i32 {
    if !out_bb.is_null() {
        let div = subbeat_div.max(1) as f64;
        let total = beats.max(0.0);
        let bar = (total / 4.0).floor() as i32 + 1;
        let rem = total - ((bar - 1) as f64 * 4.0);
        let beat = rem.floor() as u16 + 1;
        let sub = ((rem - rem.floor()) * div).floor() as u16;
        unsafe {
            *out_bb = CABarBeatTime {
                bar,
                beat,
                subbeat: sub,
                subbeat_divisor: subbeat_div as u16,
                reserved: 0,
            };
        }
    }
    NO_ERR
}

pub extern "C" fn music_seq_bar_beat_to_beats(
    _seq: *const c_void,
    in_bb: *const CABarBeatTime,
    out_beats: *mut f64,
) -> i32 {
    if !out_beats.is_null() {
        let b = if in_bb.is_null() {
            0.0
        } else {
            let bb = unsafe { &*in_bb };
            let div = (bb.subbeat_divisor.max(1)) as f64;
            ((bb.bar.saturating_sub(1)) as f64) * 4.0
                + (bb.beat.saturating_sub(1) as f64)
                + (bb.subbeat as f64) / div
        };
        unsafe { *out_beats = b };
    }
    NO_ERR
}

pub extern "C" fn music_seq_get_track_count(_seq: *const c_void, out_count: *mut u32) -> i32 {
    if !out_count.is_null() {
        unsafe { *out_count = 0 };
    }
    NO_ERR
}

pub extern "C" fn music_seq_get_ind_track(
    _seq: *const c_void,
    _idx: u32,
    out_track: *mut *mut c_void,
) -> i32 {
    if !out_track.is_null() {
        unsafe { *out_track = core::ptr::null_mut() };
    }
    -10859 // kAudioToolboxErr_TrackIndexError
}

pub extern "C" fn music_seq_get_tempo_track(
    _seq: *const c_void,
    out_track: *mut *mut c_void,
) -> i32 {
    music_new_handle(out_track)
}

pub extern "C" fn music_seq_get_track_index(
    _seq: *const c_void,
    _track: *const c_void,
    out_idx: *mut u32,
) -> i32 {
    if !out_idx.is_null() {
        unsafe { *out_idx = 0 };
    }
    NO_ERR
}

pub extern "C" fn music_seq_file_create_data(
    _seq: *const c_void,
    _file_type: u32,
    _flags: u32,
    _res: i16,
    out_data: *mut *mut c_void,
) -> i32 {
    if !out_data.is_null() {
        unsafe { *out_data = crate::cf::cf_data_create(core::ptr::null(), core::ptr::null(), 0) };
    }
    NO_ERR
}

pub extern "C" fn music_track_get_property(
    _track: *const c_void,
    _prop_id: u32,
    out_data: *mut c_void,
    io_len: *mut u32,
) -> i32 {
    if !out_data.is_null() && !io_len.is_null() {
        let n = unsafe { *io_len } as usize;
        unsafe { core::ptr::write_bytes(out_data as *mut u8, 0, n.min(4096)) };
    }
    NO_ERR
}

pub extern "C" fn music_track_get_sequence(
    _track: *const c_void,
    out_seq: *mut *mut c_void,
) -> i32 {
    if !out_seq.is_null() {
        unsafe { *out_seq = core::ptr::null_mut() };
    }
    NO_ERR
}

#[derive(Clone)]
struct AudioFileRecord {
    path: String,
    duration_secs: f64,
    sample_rate: f64,
    channels: u32,
    total_frames: i64,
    file_asbd: crate::media::AudioStreamBasicDesc,
    client_asbd: crate::media::AudioStreamBasicDesc,
    pcm_f32: Option<Vec<f32>>,
    cursor_frame: usize,
}

static AUDIO_FILES: Mutex<Option<HashMap<usize, AudioFileRecord>>> = Mutex::new(None);
static NEXT_AUDIO_FILE_ID: AtomicUsize = AtomicUsize::new(0x4146_0001);

fn resolve_url_host_path(url: *const c_void) -> Option<String> {
    if url.is_null() {
        return None;
    }
    let fs_cf = crate::cf::cf_url_copy_file_system_path(url, 0);
    let raw = crate::cf::read_cf_string(fs_cf).or_else(|| crate::cf::read_cf_url_path(url))?;
    if !fs_cf.is_null() {
        crate::cf::cf_release(fs_cf);
    }
    if raw.is_empty() {
        return None;
    }
    let host = darwin_sys::vfs::translate_path_str(&raw);
    if std::path::Path::new(&host).exists() {
        Some(host)
    } else if std::path::Path::new(&raw).exists() {
        Some(raw)
    } else {
        None
    }
}

fn build_audio_file_record(path: String) -> Option<AudioFileRecord> {
    let detail = crate::host_bridges::probe_media_streams(&path)?;
    let astream = detail.streams.iter().find(|s| s.codec_type == "audio")?;
    let sr = (astream.sample_rate.max(8000)) as f64;
    let ch = astream.channels.clamp(1, 32);
    let dur = if astream.duration_secs > 0.0 {
        astream.duration_secs
    } else {
        detail.duration_secs
    };
    let total_frames = (dur * sr).round() as i64;
    let file_asbd = crate::media::AudioStreamBasicDesc {
        sample_rate: sr,
        format_id: u32::from_be_bytes(*b"lpcm"),
        format_flags: (1 << 0) | (1 << 3), // float32 packed interleaved
        bytes_per_packet: 4 * ch,
        frames_per_packet: 1,
        bytes_per_frame: 4 * ch,
        channels_per_frame: ch,
        bits_per_channel: 32,
        reserved: 0,
    };
    Some(AudioFileRecord {
        path,
        duration_secs: dur,
        sample_rate: sr,
        channels: ch,
        total_frames,
        file_asbd,
        client_asbd: file_asbd,
        pcm_f32: None,
        cursor_frame: 0,
    })
}

pub extern "C" fn audio_file_open_url(
    url: *const c_void,
    _perms: i8,
    _hint: u32,
    out_id: *mut *mut c_void,
) -> i32 {
    if out_id.is_null() {
        return PARAM_ERR;
    }
    unsafe { *out_id = core::ptr::null_mut() };
    let Some(path) = resolve_url_host_path(url) else {
        return -43; // fnfErr
    };
    let Some(rec) = build_audio_file_record(path) else {
        return -195; // kAudioFileUnsupportedFileTypeError
    };
    let id = NEXT_AUDIO_FILE_ID.fetch_add(1, Ordering::Relaxed);
    AUDIO_FILES
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(id, rec);
    unsafe { *out_id = id as *mut c_void };
    NO_ERR
}

pub extern "C" fn audio_file_close(af: *const c_void) -> i32 {
    let id = af as usize;
    if let Some(m) = AUDIO_FILES.lock().unwrap().as_mut() {
        m.remove(&id);
    }
    NO_ERR
}

pub extern "C" fn audio_file_get_property_info(
    af: *const c_void,
    prop: u32,
    out_size: *mut u32,
    out_writable: *mut u32,
) -> i32 {
    if !out_writable.is_null() {
        unsafe { *out_writable = 0 };
    }
    let guard = AUDIO_FILES.lock().unwrap();
    let Some(_rec) = guard.as_ref().and_then(|m| m.get(&(af as usize))) else {
        if !out_size.is_null() {
            unsafe { *out_size = 0 };
        }
        return PARAM_ERR;
    };
    let sz: u32 = match &prop.to_be_bytes() {
        b"dfmt" => core::mem::size_of::<crate::media::AudioStreamBasicDesc>() as u32,
        b"bcnt" | b"pcnt" | b"pdur" => 8,
        b"chan" => 12,
        b"mgic" => 0,
        _ => {
            if !out_size.is_null() {
                unsafe { *out_size = 0 };
            }
            return PARAM_ERR;
        }
    };
    if !out_size.is_null() {
        unsafe { *out_size = sz };
    }
    NO_ERR
}

pub extern "C" fn audio_file_get_property(
    af: *const c_void,
    prop: u32,
    io_size: *mut u32,
    out_data: *mut c_void,
) -> i32 {
    let guard = AUDIO_FILES.lock().unwrap();
    let Some(rec) = guard.as_ref().and_then(|m| m.get(&(af as usize))) else {
        if !io_size.is_null() {
            unsafe { *io_size = 0 };
        }
        return PARAM_ERR;
    };
    if io_size.is_null() || out_data.is_null() {
        return PARAM_ERR;
    }
    let avail = unsafe { *io_size } as usize;
    match &prop.to_be_bytes() {
        b"dfmt" => {
            let need = core::mem::size_of::<crate::media::AudioStreamBasicDesc>();
            if avail < need {
                return PARAM_ERR;
            }
            unsafe {
                *(out_data as *mut crate::media::AudioStreamBasicDesc) = rec.file_asbd;
                *io_size = need as u32;
            }
            NO_ERR
        }
        b"bcnt" => {
            if avail < 8 {
                return PARAM_ERR;
            }
            let bytes = (rec.total_frames.max(0) as u64) * (rec.channels as u64) * 4;
            unsafe {
                *(out_data as *mut u64) = bytes;
                *io_size = 8;
            }
            NO_ERR
        }
        b"pcnt" => {
            if avail < 8 {
                return PARAM_ERR;
            }
            unsafe {
                *(out_data as *mut u64) = rec.total_frames.max(0) as u64;
                *io_size = 8;
            }
            NO_ERR
        }
        b"pdur" => {
            if avail < 8 {
                return PARAM_ERR;
            }
            unsafe {
                *(out_data as *mut f64) = rec.duration_secs;
                *io_size = 8;
            }
            NO_ERR
        }
        b"chan" => {
            if avail < 12 {
                return PARAM_ERR;
            }
            let tag = match rec.channels {
                1 => (100u32 << 16) | 1,
                2 => (101u32 << 16) | 2,
                c => (147u32 << 16) | c,
            };
            unsafe {
                *(out_data as *mut crate::media::AudioChannelLayoutHeader) =
                    crate::media::AudioChannelLayoutHeader {
                        channel_layout_tag: tag,
                        channel_bitmap: 0,
                        number_channel_descriptions: 0,
                    };
                *io_size = 12;
            }
            NO_ERR
        }
        _ => PARAM_ERR,
    }
}

pub extern "C" fn ext_audio_file_open_url(url: *const c_void, out_id: *mut *mut c_void) -> i32 {
    audio_file_open_url(url, 1, 0, out_id)
}

pub extern "C" fn ext_audio_file_wrap_audio_file_id(
    af: *const c_void,
    _for_writing: u8,
    out_ext: *mut *mut c_void,
) -> i32 {
    if out_ext.is_null() {
        return PARAM_ERR;
    }
    let Some(rec) = AUDIO_FILES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(af as usize)).cloned())
    else {
        unsafe { *out_ext = core::ptr::null_mut() };
        return PARAM_ERR;
    };
    let id = NEXT_AUDIO_FILE_ID.fetch_add(1, Ordering::Relaxed);
    AUDIO_FILES
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(id, rec);
    unsafe { *out_ext = id as *mut c_void };
    NO_ERR
}

pub extern "C" fn ext_audio_file_dispose(ext: *const c_void) -> i32 {
    audio_file_close(ext)
}

pub extern "C" fn ext_audio_file_get_property(
    ext: *const c_void,
    prop: u32,
    io_size: *mut u32,
    out_data: *mut c_void,
) -> i32 {
    let guard = AUDIO_FILES.lock().unwrap();
    let Some(rec) = guard.as_ref().and_then(|m| m.get(&(ext as usize))) else {
        return PARAM_ERR;
    };
    if io_size.is_null() || out_data.is_null() {
        return PARAM_ERR;
    }
    let avail = unsafe { *io_size } as usize;
    match &prop.to_be_bytes() {
        b"ffmt" => {
            let need = core::mem::size_of::<crate::media::AudioStreamBasicDesc>();
            if avail < need { return PARAM_ERR; }
            unsafe {
                *(out_data as *mut crate::media::AudioStreamBasicDesc) = rec.file_asbd;
                *io_size = need as u32;
            }
            NO_ERR
        }
        b"cfmt" => {
            let need = core::mem::size_of::<crate::media::AudioStreamBasicDesc>();
            if avail < need { return PARAM_ERR; }
            unsafe {
                *(out_data as *mut crate::media::AudioStreamBasicDesc) = rec.client_asbd;
                *io_size = need as u32;
            }
            NO_ERR
        }
        b"#frm" => {
            if avail < 8 { return PARAM_ERR; }
            unsafe {
                *(out_data as *mut i64) = rec.total_frames;
                *io_size = 8;
            }
            NO_ERR
        }
        _ => {
            drop(guard);
            audio_file_get_property(ext, prop, io_size, out_data)
        }
    }
}

pub extern "C" fn ext_audio_file_set_property(
    ext: *mut c_void,
    prop: u32,
    size: u32,
    data: *const c_void,
) -> i32 {
    if data.is_null() {
        return PARAM_ERR;
    }
    let mut guard = AUDIO_FILES.lock().unwrap();
    let Some(rec) = guard.as_mut().and_then(|m| m.get_mut(&(ext as usize))) else {
        return PARAM_ERR;
    };
    if &prop.to_be_bytes() == b"cfmt" && (size as usize) >= core::mem::size_of::<crate::media::AudioStreamBasicDesc>() {
        let asbd = unsafe { *(data as *const crate::media::AudioStreamBasicDesc) };
        rec.client_asbd = asbd;
        rec.pcm_f32 = None; // Re-decode at requested client sample rate / channels on next read
        NO_ERR
    } else {
        NO_ERR
    }
}

pub extern "C" fn ext_audio_file_seek(ext: *mut c_void, frame_offset: i64) -> i32 {
    let mut guard = AUDIO_FILES.lock().unwrap();
    let Some(rec) = guard.as_mut().and_then(|m| m.get_mut(&(ext as usize))) else {
        return PARAM_ERR;
    };
    rec.cursor_frame = frame_offset.max(0) as usize;
    NO_ERR
}

#[repr(C)]
struct AudioBufC {
    m_number_channels: u32,
    m_data_byte_size: u32,
    m_data: *mut c_void,
}

#[repr(C)]
struct AudioBufListC {
    m_number_buffers: u32,
    m_buffers: [AudioBufC; 1],
}

pub extern "C" fn ext_audio_file_read(
    ext: *mut c_void,
    io_num_frames: *mut u32,
    io_data: *mut c_void,
) -> i32 {
    if io_num_frames.is_null() || io_data.is_null() {
        return PARAM_ERR;
    }
    let req_frames = unsafe { *io_num_frames } as usize;
    let (path, sr, ch, client_asbd, cursor, need_decode) = {
        let guard = AUDIO_FILES.lock().unwrap();
        let Some(rec) = guard.as_ref().and_then(|m| m.get(&(ext as usize))) else {
            unsafe { *io_num_frames = 0 };
            return PARAM_ERR;
        };
        let sr = if rec.client_asbd.sample_rate > 0.0 {
            rec.client_asbd.sample_rate.round() as u32
        } else {
            rec.sample_rate.round() as u32
        };
        let ch = rec.client_asbd.channels_per_frame.max(1);
        (rec.path.clone(), sr, ch, rec.client_asbd, rec.cursor_frame, rec.pcm_f32.is_none())
    };
    if need_decode {
        let decoded = crate::host_bridges::decode_audio_pcm_f32(&path, sr, ch, 0.0, None).unwrap_or_default();
        let mut guard = AUDIO_FILES.lock().unwrap();
        if let Some(rec) = guard.as_mut().and_then(|m| m.get_mut(&(ext as usize))) {
            rec.pcm_f32 = Some(decoded);
        }
    }
    let mut guard = AUDIO_FILES.lock().unwrap();
    let Some(rec) = guard.as_mut().and_then(|m| m.get_mut(&(ext as usize))) else {
        unsafe { *io_num_frames = 0 };
        return PARAM_ERR;
    };
    let ch_usize = ch as usize;
    let pcm = rec.pcm_f32.as_deref().unwrap_or(&[]);
    let total_frames = pcm.len() / ch_usize.max(1);
    if cursor >= total_frames || req_frames == 0 {
        unsafe { *io_num_frames = 0 };
        return NO_ERR;
    }
    let avail_frames = (total_frames - cursor).min(req_frames);
    let non_interleaved = (client_asbd.format_flags & (1 << 5)) != 0;
    let is_float = (client_asbd.format_flags & (1 << 0)) != 0 || client_asbd.bits_per_channel == 32;
    unsafe {
        let abl = io_data as *mut AudioBufListC;
        let nbufs = (*abl).m_number_buffers as usize;
        let bufs = &raw mut (*abl).m_buffers as *mut AudioBufC;
        if non_interleaved {
            for b in 0..nbufs.min(ch_usize) {
                let dst = (*bufs.add(b)).m_data as *mut f32;
                if !dst.is_null() {
                    for f in 0..avail_frames {
                        *dst.add(f) = pcm[(cursor + f) * ch_usize + b];
                    }
                    (*bufs.add(b)).m_data_byte_size = (avail_frames * 4) as u32;
                }
            }
        } else if is_float {
            let dst = (*bufs).m_data as *mut f32;
            if !dst.is_null() {
                let n = avail_frames * ch_usize;
                core::ptr::copy_nonoverlapping(pcm[cursor * ch_usize..].as_ptr(), dst, n);
                (*bufs).m_data_byte_size = (n * 4) as u32;
            }
        } else {
            // 16-bit signed integer fallback
            let dst = (*bufs).m_data as *mut i16;
            if !dst.is_null() {
                for i in 0..(avail_frames * ch_usize) {
                    let v = (pcm[cursor * ch_usize + i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
                    *dst.add(i) = v;
                }
                (*bufs).m_data_byte_size = (avail_frames * ch_usize * 2) as u32;
            }
        }
        *io_num_frames = avail_frames as u32;
    }
    rec.cursor_frame = cursor + avail_frames;
    NO_ERR
}

pub extern "C" fn audio_component_copy_name(
    _comp: *const c_void,
    out_name: *mut *mut c_void,
) -> i32 {
    if !out_name.is_null() {
        unsafe { *out_name = crate::cf::create_cf_string_from_str("macrun AudioUnit") };
    }
    NO_ERR
}

pub extern "C" fn audio_component_get_description(
    _comp: *const c_void,
    out_desc: *mut [u32; 5],
) -> i32 {
    if !out_desc.is_null() {
        unsafe { *out_desc = [0; 5] };
    }
    NO_ERR
}

pub extern "C" fn audio_unit_get_parameter(
    _unit: *const c_void,
    _param_id: u32,
    _scope: u32,
    _element: u32,
    out_value: *mut f32,
) -> i32 {
    if !out_value.is_null() {
        unsafe { *out_value = 0.0 };
    }
    NO_ERR
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AudioObjectPropertyAddress {
    m_selector: u32,
    m_scope: u32,
    m_element: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AudioTimeStampC {
    m_sample_time: f64,
    m_host_time: u64,
    m_rate_scalar: f64,
    m_word_clock_time: u64,
    m_smpte_time: SMPTETime,
    m_flags: u32,
    m_reserved: u32,
}

#[derive(Clone)]
struct IoProcEntry {
    dev: u32,
    proc_ptr: usize,
    client_data: usize,
    running: Arc<AtomicBool>,
}

static IO_PROCS: Mutex<Option<HashMap<usize, IoProcEntry>>> = Mutex::new(None);
static NEXT_IO_PROC_ID: AtomicUsize = AtomicUsize::new(0x494F_0001);

fn lookup_hal_device(object_id: u32) -> crate::host_bridges::HostAudioDevice {
    let devs = crate::host_bridges::enumerate_host_audio_devices();
    devs.iter()
        .find(|d| d.device_id == object_id)
        .or_else(|| devs.iter().find(|d| d.is_default_output))
        .or_else(|| devs.first())
        .cloned()
        .unwrap_or_else(|| crate::host_bridges::HostAudioDevice {
            device_id: 100,
            node_name: "macrun-default-audio-device".to_string(),
            description: "macrun Audio Output".to_string(),
            manufacturer: "macrun".to_string(),
            sample_rate: 48000.0,
            output_channels: 2,
            input_channels: 0,
            is_default_output: true,
            is_default_input: false,
        })
}

pub extern "C" fn audio_object_has_property(
    object_id: u32,
    address: *const AudioObjectPropertyAddress,
) -> u8 {
    if address.is_null() {
        return 0;
    }
    let addr = unsafe { *address };
    let sel = addr.m_selector.to_be_bytes();
    let ok = match (object_id, &sel) {
        (1, b"dev#" | b"dOut" | b"sOut" | b"dIn ") => true,
        (
            1..,
            b"lnam" | b"uid " | b"muid" | b"lmak" | b"nsrt" | b"nsr#" | b"slay" | b"sfmt"
            | b"fsiz" | b"fsz#" | b"saft" | b"ltnc" | b"stms" | b"stm#" | b"livn" | b"hogm"
            | b"jack" | b"tran",
        ) => true,
        _ => false,
    };
    u8::from(ok)
}

pub extern "C" fn audio_object_get_property_data_size(
    object_id: u32,
    address: *const AudioObjectPropertyAddress,
    _qual_size: u32,
    _qual_data: *const c_void,
    out_data_size: *mut u32,
) -> i32 {
    if address.is_null() || out_data_size.is_null() {
        return PARAM_ERR;
    }
    let addr = unsafe { *address };
    let is_input = &addr.m_scope.to_be_bytes() == b"inpt";
    let sz: u32 = match (object_id, &addr.m_selector.to_be_bytes()) {
        (1, b"dev#") => (crate::host_bridges::enumerate_host_audio_devices().len().max(1) * 4) as u32,
        (1, b"dOut" | b"sOut" | b"dIn ") => 4,
        (_, b"lnam" | b"uid " | b"muid" | b"lmak") => 8, // CFStringRef
        (_, b"nsrt") => 8,                               // Float64
        (_, b"nsr#" | b"fsz#") => 16,                    // AudioValueRange { min: f64, max: f64 }
        (_, b"slay") => {
            let dev = lookup_hal_device(object_id);
            let ch = if is_input { dev.input_channels } else { dev.output_channels };
            if ch > 0 { 24 } else { 8 }
        }
        (_, b"sfmt") => core::mem::size_of::<crate::media::AudioStreamBasicDesc>() as u32,
        (_, b"fsiz" | b"saft" | b"ltnc" | b"livn" | b"tran") => 4,
        (_, b"stms" | b"stm#") => {
            let dev = lookup_hal_device(object_id);
            let ch = if is_input { dev.input_channels } else { dev.output_channels };
            if ch > 0 { 4 } else { 0 }
        }
        _ => {
            unsafe { *out_data_size = 0 };
            return 0x7768_6f3f_u32 as i32; // kAudioHardwareUnknownPropertyError ('who?')
        }
    };
    unsafe { *out_data_size = sz };
    NO_ERR
}

pub extern "C" fn audio_object_get_property_data(
    object_id: u32,
    address: *const AudioObjectPropertyAddress,
    _qual_size: u32,
    _qual_data: *const c_void,
    io_data_size: *mut u32,
    out_data: *mut c_void,
) -> i32 {
    if address.is_null() || io_data_size.is_null() || out_data.is_null() {
        return PARAM_ERR;
    }
    let addr = unsafe { *address };
    let avail = unsafe { *io_data_size } as usize;
    let is_input = &addr.m_scope.to_be_bytes() == b"inpt";
    match (object_id, &addr.m_selector.to_be_bytes()) {
        (1, b"dev#") => {
            let devs = crate::host_bridges::enumerate_host_audio_devices();
            let max_n = avail / 4;
            let take = devs.len().min(max_n);
            for (i, d) in devs.iter().take(take).enumerate() {
                unsafe { *(out_data as *mut u32).add(i) = d.device_id };
            }
            unsafe { *io_data_size = (take * 4) as u32 };
            NO_ERR
        }
        (1, b"dOut" | b"sOut") => {
            if avail < 4 { return PARAM_ERR; }
            let devs = crate::host_bridges::enumerate_host_audio_devices();
            let did = devs
                .iter()
                .find(|d| d.is_default_output)
                .or_else(|| devs.iter().find(|d| d.output_channels > 0))
                .or_else(|| devs.first())
                .map(|d| d.device_id)
                .unwrap_or(100);
            unsafe {
                *(out_data as *mut u32) = did;
                *io_data_size = 4;
            }
            NO_ERR
        }
        (1, b"dIn ") => {
            if avail < 4 { return PARAM_ERR; }
            let devs = crate::host_bridges::enumerate_host_audio_devices();
            let did = devs
                .iter()
                .find(|d| d.is_default_input)
                .or_else(|| devs.iter().find(|d| d.input_channels > 0))
                .map(|d| d.device_id)
                .unwrap_or(0);
            unsafe {
                *(out_data as *mut u32) = did;
                *io_data_size = 4;
            }
            NO_ERR
        }
        (_, b"lnam") => {
            if avail < 8 { return PARAM_ERR; }
            let dev = lookup_hal_device(object_id);
            let s = crate::cf::create_cf_string_from_str(&dev.description);
            unsafe {
                *(out_data as *mut *mut c_void) = s;
                *io_data_size = 8;
            }
            NO_ERR
        }
        (_, b"uid ") => {
            if avail < 8 { return PARAM_ERR; }
            let dev = lookup_hal_device(object_id);
            let s = crate::cf::create_cf_string_from_str(&dev.node_name);
            unsafe {
                *(out_data as *mut *mut c_void) = s;
                *io_data_size = 8;
            }
            NO_ERR
        }
        (_, b"muid") => {
            if avail < 8 { return PARAM_ERR; }
            let dev = lookup_hal_device(object_id);
            let s = crate::cf::create_cf_string_from_str(&format!("pipewire:{}", dev.node_name));
            unsafe {
                *(out_data as *mut *mut c_void) = s;
                *io_data_size = 8;
            }
            NO_ERR
        }
        (_, b"lmak") => {
            if avail < 8 { return PARAM_ERR; }
            let dev = lookup_hal_device(object_id);
            let s = crate::cf::create_cf_string_from_str(&dev.manufacturer);
            unsafe {
                *(out_data as *mut *mut c_void) = s;
                *io_data_size = 8;
            }
            NO_ERR
        }
        (_, b"nsrt") => {
            if avail < 8 { return PARAM_ERR; }
            let dev = lookup_hal_device(object_id);
            unsafe {
                *(out_data as *mut f64) = dev.sample_rate;
                *io_data_size = 8;
            }
            NO_ERR
        }
        (_, b"nsr#") => {
            if avail < 16 { return PARAM_ERR; }
            unsafe {
                let p = out_data as *mut f64;
                *p = 44100.0;
                *p.add(1) = 96000.0;
                *io_data_size = 16;
            }
            NO_ERR
        }
        (_, b"fsz#") => {
            if avail < 16 { return PARAM_ERR; }
            unsafe {
                let p = out_data as *mut f64;
                *p = 64.0;
                *p.add(1) = 2048.0;
                *io_data_size = 16;
            }
            NO_ERR
        }
        (_, b"tran") => {
            if avail < 4 { return PARAM_ERR; }
            let dev = lookup_hal_device(object_id);
            let tr = if dev.node_name.contains("usb") {
                u32::from_be_bytes(*b"usb ")
            } else if dev.node_name.contains("hdmi") {
                u32::from_be_bytes(*b"hdmi")
            } else {
                u32::from_be_bytes(*b"bltn")
            };
            unsafe {
                *(out_data as *mut u32) = tr;
                *io_data_size = 4;
            }
            NO_ERR
        }
        (_, b"slay") => {
            if avail < 8 { return PARAM_ERR; }
            let dev = lookup_hal_device(object_id);
            let ch = if is_input { dev.input_channels } else { dev.output_channels };
            unsafe {
                let abl = out_data as *mut AudioBufListC;
                if ch == 0 || avail < 24 {
                    (*abl).m_number_buffers = 0;
                    *io_data_size = 8;
                } else {
                    (*abl).m_number_buffers = 1;
                    (*abl).m_buffers[0] = AudioBufC {
                        m_number_channels: ch,
                        m_data_byte_size: 0,
                        m_data: core::ptr::null_mut(),
                    };
                    *io_data_size = 24;
                }
            }
            NO_ERR
        }
        (_, b"sfmt") => {
            let need = core::mem::size_of::<crate::media::AudioStreamBasicDesc>();
            if avail < need { return PARAM_ERR; }
            let dev = lookup_hal_device(object_id);
            let ch = if is_input { dev.input_channels.max(1) } else { dev.output_channels.max(1) };
            let asbd = crate::media::AudioStreamBasicDesc {
                sample_rate: dev.sample_rate,
                format_id: u32::from_be_bytes(*b"lpcm"),
                format_flags: (1 << 0) | (1 << 3), // float32 packed
                bytes_per_packet: ch * 4,
                frames_per_packet: 1,
                bytes_per_frame: ch * 4,
                channels_per_frame: ch,
                bits_per_channel: 32,
                reserved: 0,
            };
            unsafe {
                *(out_data as *mut crate::media::AudioStreamBasicDesc) = asbd;
                *io_data_size = need as u32;
            }
            NO_ERR
        }
        (_, b"fsiz") => {
            if avail < 4 { return PARAM_ERR; }
            unsafe {
                *(out_data as *mut u32) = 512;
                *io_data_size = 4;
            }
            NO_ERR
        }
        (_, b"saft" | b"ltnc") => {
            if avail < 4 { return PARAM_ERR; }
            unsafe {
                *(out_data as *mut u32) = 0;
                *io_data_size = 4;
            }
            NO_ERR
        }
        (_, b"livn") => {
            if avail < 4 { return PARAM_ERR; }
            unsafe {
                *(out_data as *mut u32) = 1;
                *io_data_size = 4;
            }
            NO_ERR
        }
        (_, b"stms") => {
            if avail < 4 { return PARAM_ERR; }
            unsafe {
                *(out_data as *mut u32) = if is_input { 0 } else { 1 };
                *io_data_size = 4;
            }
            NO_ERR
        }
        _ => 0x7768_6f3f_u32 as i32,
    }
}

pub extern "C" fn audio_device_create_io_proc_id(
    dev: u32,
    proc: *const c_void,
    client_data: *mut c_void,
    out_proc_id: *mut *mut c_void,
) -> i32 {
    if out_proc_id.is_null() {
        return PARAM_ERR;
    }
    let id = NEXT_IO_PROC_ID.fetch_add(1, Ordering::Relaxed);
    IO_PROCS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(
            id,
            IoProcEntry {
                dev,
                proc_ptr: proc as usize,
                client_data: client_data as usize,
                running: Arc::new(AtomicBool::new(false)),
            },
        );
    unsafe { *out_proc_id = id as *mut c_void };
    NO_ERR
}

pub extern "C" fn audio_device_destroy_io_proc_id(_dev: u32, proc_id: *mut c_void) -> i32 {
    if let Some(entry) = IO_PROCS.lock().unwrap().as_mut().and_then(|m| m.remove(&(proc_id as usize))) {
        entry.running.store(false, Ordering::Release);
    }
    NO_ERR
}

pub extern "C" fn audio_device_start(_dev: u32, proc_id: *mut c_void) -> i32 {
    let entry_opt = IO_PROCS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(proc_id as usize)).cloned());
    let Some(entry) = entry_opt else {
        return NO_ERR;
    };
    if entry.proc_ptr == 0 || entry.running.swap(true, Ordering::AcqRel) {
        return NO_ERR;
    }
    let _ = std::thread::Builder::new().name("coreaudio-hal".into()).spawn(move || {
        const FRAMES: usize = 512;
        const CH: usize = 2;
        const SR: u32 = 48000;
        let mut sink = crate::host_bridges::spawn_host_audio_sink(SR, CH as u32);
        let mut out_pcm = vec![0.0_f32; FRAMES * CH];
        let mut sample_pos: f64 = 0.0;
        let period = std::time::Duration::from_nanos((FRAMES as u64 * 1_000_000_000) / (SR as u64));
        let mut next_tick = Instant::now();
        let io_fn: extern "C" fn(
            u32,
            *const AudioTimeStampC,
            *const AudioBufListC,
            *const AudioTimeStampC,
            *mut AudioBufListC,
            *const AudioTimeStampC,
            *mut c_void,
        ) -> i32 = unsafe { core::mem::transmute(entry.proc_ptr) };

        while entry.running.load(Ordering::Acquire) {
            out_pcm.fill(0.0);
            let now_ns = current_host_time_ns();
            let ts = AudioTimeStampC {
                m_sample_time: sample_pos,
                m_host_time: now_ns,
                m_rate_scalar: 1.0,
                m_word_clock_time: 0,
                m_smpte_time: SMPTETime::default(),
                m_flags: 7,
                m_reserved: 0,
            };
            let in_abl = AudioBufListC {
                m_number_buffers: 0,
                m_buffers: [AudioBufC {
                    m_number_channels: 0,
                    m_data_byte_size: 0,
                    m_data: core::ptr::null_mut(),
                }],
            };
            let mut out_abl = AudioBufListC {
                m_number_buffers: 1,
                m_buffers: [AudioBufC {
                    m_number_channels: CH as u32,
                    m_data_byte_size: (FRAMES * CH * 4) as u32,
                    m_data: out_pcm.as_mut_ptr() as *mut c_void,
                }],
            };
            let _ = io_fn(
                entry.dev,
                &raw const ts,
                &raw const in_abl,
                &raw const ts,
                &raw mut out_abl,
                &raw const ts,
                entry.client_data as *mut c_void,
            );
            if let Some(ref mut child) = sink {
                if let Some(ref mut stdin) = child.stdin {
                    let bytes = unsafe {
                        std::slice::from_raw_parts(out_pcm.as_ptr() as *const u8, out_pcm.len() * 4)
                    };
                    if stdin.write_all(bytes).is_err() {
                        sink = None;
                    }
                }
            }
            sample_pos += FRAMES as f64;
            next_tick += period;
            let now = Instant::now();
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
    NO_ERR
}

pub extern "C" fn audio_device_stop(_dev: u32, proc_id: *mut c_void) -> i32 {
    if let Some(entry) = IO_PROCS.lock().unwrap().as_ref().and_then(|m| m.get(&(proc_id as usize))) {
        entry.running.store(false, Ordering::Release);
    }
    NO_ERR
}

pub extern "C" fn audio_device_get_current_time(_dev: u32, out_time: *mut AudioTimeStampC) -> i32 {
    if !out_time.is_null() {
        unsafe {
            *out_time = AudioTimeStampC {
                m_sample_time: 0.0,
                m_host_time: current_host_time_ns(),
                m_rate_scalar: 1.0,
                m_word_clock_time: 0,
                m_smpte_time: SMPTETime::default(),
                m_flags: 7,
                m_reserved: 0,
            };
        }
    }
    NO_ERR
}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $fn:expr) => {
            s.insert($name, $fn as *const () as usize);
        };
    }
    reg!("_CAClockNew", ca_clock_new);
    reg!("_CAClockDispose", ca_clock_dispose);
    reg!("_CAClockGetPropertyInfo", ca_clock_get_property_info);
    reg!("_CAClockGetProperty", ca_clock_get_property);
    reg!("_CAClockSetProperty", ca_clock_set_property);
    reg!("_CAClockAddListener", ca_clock_add_listener);
    reg!("_CAClockRemoveListener", ca_clock_remove_listener);
    reg!("_CAClockSetCurrentTime", ca_clock_set_current_time);
    reg!("_CAClockGetCurrentTime", ca_clock_get_current_time);
    reg!("_CAClockGetStartTime", ca_clock_get_start_time);
    reg!("_CAClockTranslateTime", ca_clock_translate_time);
    reg!("_CAClockStart", ca_clock_start);
    reg!("_CAClockStop", ca_clock_stop);
    reg!("_CAClockArm", ca_clock_arm);
    reg!("_CAClockDisarm", ca_clock_disarm);
    reg!("_CAClockSetPlayRate", ca_clock_set_play_rate);
    reg!("_CAClockGetPlayRate", ca_clock_get_play_rate);
    reg!("_CAClockGetCurrentTempo", ca_clock_get_current_tempo);
    reg!("_CAClockSetCurrentTempo", ca_clock_set_current_tempo);
    reg!("_CAClockSecondsToSMPTETime", ca_clock_seconds_to_smpte_time);
    reg!("_CAClockSMPTETimeToSeconds", ca_clock_smpte_time_to_seconds);
    reg!("_CAClockBeatsToBarBeatTime", ca_clock_beats_to_bar_beat_time);
    reg!("_CAClockBarBeatTimeToBeats", ca_clock_bar_beat_time_to_beats);

    // AudioToolbox: AUListener / AUEventListener / AUParameter
    reg!("_AUListenerCreate", au_listener_create);
    reg!("_AUListenerDispose", au_dispose_box);
    reg!("_AUListenerAddParameter", audio_return_ok);
    reg!("_AUListenerRemoveParameter", audio_return_ok);
    reg!("_AUEventListenerCreate", au_event_listener_create);
    reg!("_AUEventListenerAddEventType", audio_return_ok);
    reg!("_AUEventListenerRemoveEventType", audio_return_ok);
    reg!("_AUParameterListenerNotify", audio_return_ok);
    reg!("_AUParameterSet", audio_return_ok);

    // AudioToolbox: AudioFile & ExtAudioFile
    reg!("_AudioFileOpenURL", audio_file_open_url);
    reg!("_AudioFileClose", audio_file_close);
    reg!("_AudioFileGetPropertyInfo", audio_file_get_property_info);
    reg!("_AudioFileGetProperty", audio_file_get_property);
    reg!("_ExtAudioFileOpenURL", ext_audio_file_open_url);
    reg!("_ExtAudioFileWrapAudioFileID", ext_audio_file_wrap_audio_file_id);
    reg!("_ExtAudioFileDispose", ext_audio_file_dispose);
    reg!("_ExtAudioFileGetPropertyInfo", audio_file_get_property_info);
    reg!("_ExtAudioFileGetProperty", ext_audio_file_get_property);
    reg!("_ExtAudioFileSetProperty", ext_audio_file_set_property);
    reg!("_ExtAudioFileSeek", ext_audio_file_seek);
    reg!("_ExtAudioFileRead", ext_audio_file_read);

    // AudioToolbox: MusicSequence / MusicPlayer / MusicTrack / MusicEventIterator
    reg!("_NewMusicSequence", music_new_handle);
    reg!("_DisposeMusicSequence", au_dispose_box);
    reg!("_NewMusicPlayer", music_new_handle);
    reg!("_DisposeMusicPlayer", au_dispose_box);
    reg!("_NewMusicEventIterator", music_new_event_iterator);
    reg!("_DisposeMusicEventIterator", au_dispose_box);
    reg!("_MusicEventIteratorHasNextEvent", music_event_iterator_has_next);
    reg!("_MusicEventIteratorNextEvent", audio_return_ok);
    reg!("_MusicEventIteratorGetEventInfo", music_event_iterator_get_info);
    reg!("_MusicPlayerSetSequence", audio_return_ok);
    reg!("_MusicPlayerPreroll", audio_return_ok);
    reg!("_MusicPlayerStart", audio_return_ok);
    reg!("_MusicPlayerStop", audio_return_ok);
    reg!("_MusicPlayerGetTime", music_player_get_f64);
    reg!("_MusicPlayerSetTime", audio_return_ok);
    reg!("_MusicPlayerGetPlayRateScalar", music_player_get_play_rate);
    reg!("_MusicPlayerSetPlayRateScalar", audio_return_ok);
    reg!("_MusicPlayerGetHostTimeForBeats", music_player_get_host_time_for_beats);
    reg!("_MusicPlayerGetBeatsForHostTime", music_player_get_beats_for_host_time);
    reg!("_MusicSequenceBarBeatTimeToBeats", music_seq_bar_beat_to_beats);
    reg!("_MusicSequenceBeatsToBarBeatTime", music_seq_beats_to_bar_beat);
    reg!("_MusicSequenceDisposeTrack", audio_return_ok);
    reg!("_MusicSequenceFileCreateData", music_seq_file_create_data);
    reg!("_MusicSequenceFileLoad", audio_return_ok);
    reg!("_MusicSequenceFileLoadData", audio_return_ok);
    reg!("_MusicSequenceGetBeatsForSeconds", music_seq_get_beats_for_seconds);
    reg!("_MusicSequenceGetSecondsForBeats", music_seq_get_seconds_for_beats);
    reg!("_MusicSequenceGetTrackCount", music_seq_get_track_count);
    reg!("_MusicSequenceGetIndTrack", music_seq_get_ind_track);
    reg!("_MusicSequenceGetTempoTrack", music_seq_get_tempo_track);
    reg!("_MusicSequenceGetTrackIndex", music_seq_get_track_index);
    reg!("_MusicSequenceSetMIDIEndpoint", audio_return_ok);
    reg!("_MusicSequenceSetUserCallback", audio_return_ok);
    reg!("_MusicTrackGetProperty", music_track_get_property);
    reg!("_MusicTrackGetSequence", music_track_get_sequence);
    reg!("_MusicTrackNewAUPresetEvent", audio_return_ok);
    reg!("_MusicTrackNewExtendedNoteEvent", audio_return_ok);
    reg!("_MusicTrackNewExtendedTempoEvent", audio_return_ok);
    reg!("_MusicTrackNewMIDIChannelEvent", audio_return_ok);
    reg!("_MusicTrackNewMIDINoteEvent", audio_return_ok);
    reg!("_MusicTrackNewMIDIRawDataEvent", audio_return_ok);
    reg!("_MusicTrackNewParameterEvent", audio_return_ok);
    reg!("_MusicTrackNewUserEvent", audio_return_ok);

    // AudioUnit
    reg!("_AudioComponentCopyName", audio_component_copy_name);
    reg!("_AudioComponentGetDescription", audio_component_get_description);
    reg!("_AudioUnitAddRenderNotify", audio_return_ok);
    reg!("_AudioUnitRemoveRenderNotify", audio_return_ok);
    reg!("_AudioUnitGetParameter", audio_unit_get_parameter);
    reg!("_AudioUnitSetParameter", audio_return_ok);

    // CoreAudio HAL & device IO
    reg!("_AudioObjectHasProperty", audio_object_has_property);
    reg!("_AudioObjectGetPropertyDataSize", audio_object_get_property_data_size);
    reg!("_AudioObjectGetPropertyData", audio_object_get_property_data);
    reg!("_AudioObjectAddPropertyListener", audio_return_ok);
    reg!("_AudioObjectRemovePropertyListener", audio_return_ok);
    reg!("_AudioDeviceCreateIOProcID", audio_device_create_io_proc_id);
    reg!("_AudioDeviceDestroyIOProcID", audio_device_destroy_io_proc_id);
    reg!("_AudioDeviceGetCurrentTime", audio_device_get_current_time);
    reg!("_AudioDeviceStart", audio_device_start);
    reg!("_AudioDeviceStop", audio_device_stop);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn caclock_struct_sizes_match_darwin_abi() {
        assert_eq!(core::mem::size_of::<SMPTETime>(), 24);
        assert_eq!(core::mem::size_of::<CAClockTime>(), 32);
        assert_eq!(core::mem::size_of::<CABarBeatTime>(), 12);
    }

    #[test]
    fn caclock_lifecycle_time_and_listener() {
        static LAST_MSG: AtomicU32 = AtomicU32::new(0);
        extern "C" fn on_msg(_user: *mut c_void, msg: u32, _param: *const c_void) {
            LAST_MSG.store(msg, Ordering::SeqCst);
        }

        let mut clk = core::ptr::null_mut();
        assert_eq!(ca_clock_new(0, &raw mut clk), NO_ERR);
        assert!(!clk.is_null());

        assert_eq!(ca_clock_add_listener(clk, on_msg as *const c_void, core::ptr::null_mut()), NO_ERR);

        let t_in = CAClockTime {
            format: K_CACLOCK_TIME_FORMAT_SECONDS,
            reserved: 0,
            time: CAClockTimeUnion { seconds: 10.5 },
        };
        assert_eq!(ca_clock_set_current_time(clk, &raw const t_in), NO_ERR);
        assert_eq!(LAST_MSG.load(Ordering::SeqCst), K_CACLOCK_MESSAGE_START_TIME_SET);

        let mut t_out = CAClockTime::default();
        assert_eq!(ca_clock_get_current_time(clk, K_CACLOCK_TIME_FORMAT_BEATS, &raw mut t_out), NO_ERR);
        assert!((unsafe { t_out.time.beats } - 21.0).abs() < 1e-6);

        assert_eq!(ca_clock_start(clk), NO_ERR);
        assert_eq!(LAST_MSG.load(Ordering::SeqCst), K_CACLOCK_MESSAGE_STARTED);
        std::thread::sleep(std::time::Duration::from_millis(15));
        assert_eq!(ca_clock_stop(clk), NO_ERR);
        assert_eq!(LAST_MSG.load(Ordering::SeqCst), K_CACLOCK_MESSAGE_STOPPED);

        assert_eq!(ca_clock_get_current_time(clk, K_CACLOCK_TIME_FORMAT_SECONDS, &raw mut t_out), NO_ERR);
        assert!(unsafe { t_out.time.seconds } >= 10.51);

        let mut smpte = SMPTETime::default();
        assert_eq!(ca_clock_seconds_to_smpte_time(clk, 3661.5, 80, &raw mut smpte), NO_ERR);
        assert_eq!((smpte.m_hours, smpte.m_minutes, smpte.m_seconds, smpte.m_frames), (1, 1, 1, 15));
        let mut secs = 0.0;
        assert_eq!(ca_clock_smpte_time_to_seconds(clk, &raw const smpte, &raw mut secs), NO_ERR);
        assert!((secs - 3661.5).abs() < 1e-3);

        assert_eq!(ca_clock_dispose(clk), NO_ERR);
    }

    #[test]
    fn coreaudio_hal_default_device_and_audio_file_read() {
        let addr_dout = AudioObjectPropertyAddress {
            m_selector: u32::from_be_bytes(*b"dOut"),
            m_scope: u32::from_be_bytes(*b"glob"),
            m_element: 0,
        };
        let mut dev_id: u32 = 0;
        let mut sz: u32 = 4;
        assert_eq!(
            audio_object_get_property_data(
                1,
                &raw const addr_dout,
                0,
                core::ptr::null(),
                &raw mut sz,
                (&raw mut dev_id) as *mut c_void,
            ),
            NO_ERR
        );
        assert!(dev_id >= 100, "expected real CoreAudio HAL device ID >= 100, got {dev_id}");

        let addr_nsrt = AudioObjectPropertyAddress {
            m_selector: u32::from_be_bytes(*b"nsrt"),
            m_scope: u32::from_be_bytes(*b"outp"),
            m_element: 0,
        };
        let mut sr: f64 = 0.0;
        sz = 8;
        assert_eq!(
            audio_object_get_property_data(
                dev_id,
                &raw const addr_nsrt,
                0,
                core::ptr::null(),
                &raw mut sz,
                (&raw mut sr) as *mut c_void,
            ),
            NO_ERR
        );
        assert!(sr >= 44100.0 && sr <= 192000.0);

        let wav_path = std::env::temp_dir().join("macrun_audio_test.wav");
        let _ = std::fs::remove_file(&wav_path);
        let ok = std::process::Command::new("ffmpeg")
            .args([
                "-v", "error", "-y", "-f", "lavfi", "-i",
                "sine=frequency=440:duration=0.1:sample_rate=44100",
                "-ac", "2", wav_path.to_str().unwrap(),
            ])
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return;
        }
        let p_cf = crate::cf::create_cf_string_from_str(wav_path.to_str().unwrap());
        let url = crate::cf::cf_url_create_with_file_system_path(core::ptr::null(), p_cf, 0, 0);
        let mut af: *mut c_void = core::ptr::null_mut();
        assert_eq!(audio_file_open_url(url, 1, 0, &raw mut af), NO_ERR);
        assert!(!af.is_null());

        let mut ext: *mut c_void = core::ptr::null_mut();
        assert_eq!(ext_audio_file_wrap_audio_file_id(af, 0, &raw mut ext), NO_ERR);
        assert!(!ext.is_null());

        let mut buf = vec![0.0_f32; 512 * 2];
        let mut abl = AudioBufListC {
            m_number_buffers: 1,
            m_buffers: [AudioBufC {
                m_number_channels: 2,
                m_data_byte_size: (buf.len() * 4) as u32,
                m_data: buf.as_mut_ptr() as *mut c_void,
            }],
        };
        let mut nframes: u32 = 512;
        assert_eq!(ext_audio_file_read(ext, &raw mut nframes, (&raw mut abl) as *mut c_void), NO_ERR);
        assert_eq!(nframes, 512);
        assert!(buf.iter().any(|&v| v.abs() > 0.01));

        assert_eq!(ext_audio_file_dispose(ext), NO_ERR);
        assert_eq!(audio_file_close(af), NO_ERR);
        let _ = std::fs::remove_file(&wav_path);
    }
}
