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
use std::sync::{Mutex, OnceLock};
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

pub extern "C" fn audio_file_open_url(
    _url: *const c_void,
    _perms: i8,
    _hint: u32,
    out_id: *mut *mut c_void,
) -> i32 {
    if !out_id.is_null() {
        unsafe { *out_id = core::ptr::null_mut() };
    }
    -43 // fnfErr
}

pub extern "C" fn audio_file_get_property_info(
    _af: *const c_void,
    _prop: u32,
    out_size: *mut u32,
    out_writable: *mut u32,
) -> i32 {
    if !out_size.is_null() { unsafe { *out_size = 0 }; }
    if !out_writable.is_null() { unsafe { *out_writable = 0 }; }
    PARAM_ERR
}

pub extern "C" fn audio_file_get_property(
    _af: *const c_void,
    _prop: u32,
    io_size: *mut u32,
    _out_data: *mut c_void,
) -> i32 {
    if !io_size.is_null() { unsafe { *io_size = 0 }; }
    PARAM_ERR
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

pub extern "C" fn audio_device_create_io_proc_id(
    _dev: u32,
    _proc: *const c_void,
    _client_data: *mut c_void,
    out_proc_id: *mut *mut c_void,
) -> i32 {
    if !out_proc_id.is_null() {
        unsafe { *out_proc_id = Box::into_raw(Box::new(1u64)) as *mut c_void };
    }
    NO_ERR
}

pub extern "C" fn audio_device_get_current_time(_dev: u32, out_time: *mut [u8; 64]) -> i32 {
    if !out_time.is_null() {
        unsafe { *out_time = [0u8; 64] };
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
    reg!("_AudioFileClose", audio_return_ok);
    reg!("_AudioFileGetPropertyInfo", audio_file_get_property_info);
    reg!("_AudioFileGetProperty", audio_file_get_property);
    reg!("_ExtAudioFileSeek", audio_return_ok);
    reg!("_ExtAudioFileWrapAudioFileID", au_create_out_ptr_arg3);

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

    // CoreAudio device IO
    reg!("_AudioDeviceCreateIOProcID", audio_device_create_io_proc_id);
    reg!("_AudioDeviceDestroyIOProcID", audio_return_ok);
    reg!("_AudioDeviceGetCurrentTime", audio_device_get_current_time);
    reg!("_AudioDeviceStart", audio_return_ok);
    reg!("_AudioDeviceStop", audio_return_ok);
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
}
