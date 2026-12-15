use super::*;

// ============================================================================
// Constants & C ABI types (`<AudioToolbox/CoreAudioClock.h>`)
// ============================================================================

pub(super) const NO_ERR: i32 = 0;
pub(super) const PARAM_ERR: i32 = -50;
pub(super) const K_CACLOCK_ERROR_UNKNOWN_PROPERTY: i32 = -66816;
pub(super) const K_CACLOCK_ERROR_INVALID_PROPERTY_SIZE: i32 = -66815;
pub(super) const K_CACLOCK_ERROR_INVALID_TIME_FORMAT: i32 = -66814;

pub(super) const K_CACLOCK_TIME_FORMAT_HOST_TIME: u32 = u32::from_be_bytes(*b"host");
pub(super) const K_CACLOCK_TIME_FORMAT_SAMPLES: u32 = u32::from_be_bytes(*b"smpl");
pub(super) const K_CACLOCK_TIME_FORMAT_BEATS: u32 = u32::from_be_bytes(*b"beat");
pub(super) const K_CACLOCK_TIME_FORMAT_SECONDS: u32 = u32::from_be_bytes(*b"secs");
pub(super) const K_CACLOCK_TIME_FORMAT_SMPTE_SECONDS: u32 = u32::from_be_bytes(*b"smps");
pub(super) const K_CACLOCK_TIME_FORMAT_SMPTE_TIME: u32 = u32::from_be_bytes(*b"smpt");

pub(super) const K_CACLOCK_MESSAGE_START_TIME_SET: u32 = u32::from_be_bytes(*b"stim");
pub(super) const K_CACLOCK_MESSAGE_STARTED: u32 = u32::from_be_bytes(*b"strt");
pub(super) const K_CACLOCK_MESSAGE_STOPPED: u32 = u32::from_be_bytes(*b"stop");
pub(super) const K_CACLOCK_MESSAGE_ARMED: u32 = u32::from_be_bytes(*b"armd");
pub(super) const K_CACLOCK_MESSAGE_DISARMED: u32 = u32::from_be_bytes(*b"darm");
pub(super) const K_CACLOCK_MESSAGE_PROPERTY_CHANGED: u32 = u32::from_be_bytes(*b"pchg");

pub(super) const K_CACLOCK_PROP_INTERNAL_TIMEBASE: u32 = u32::from_be_bytes(*b"intb");
pub(super) const K_CACLOCK_PROP_TIMEBASE_SOURCE: u32 = u32::from_be_bytes(*b"itbs");
pub(super) const K_CACLOCK_PROP_SYNC_MODE: u32 = u32::from_be_bytes(*b"synm");
pub(super) const K_CACLOCK_PROP_SYNC_SOURCE: u32 = u32::from_be_bytes(*b"syns");
pub(super) const K_CACLOCK_PROP_SMPTE_FORMAT: u32 = u32::from_be_bytes(*b"smpf");
pub(super) const K_CACLOCK_PROP_SMPTE_OFFSET: u32 = u32::from_be_bytes(*b"smpo");
pub(super) const K_CACLOCK_PROP_MTC_FREEWHEEL_TIME: u32 = u32::from_be_bytes(*b"mtfw");
pub(super) const K_CACLOCK_PROP_SEND_MIDI_SPP: u32 = u32::from_be_bytes(*b"mspp");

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

pub(super) type CAClockListenerProc = extern "C" fn(*mut c_void, u32, *const c_void);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ClockListener {
    pub(super) proc: usize,
    pub(super) user_data: usize,
}

pub(super) struct CAClockState {
    pub(super) running: bool,
    pub(super) armed: bool,
    pub(super) play_rate: f64,
    pub(super) tempo_bpm: f64,
    pub(super) sample_rate: f64,
    pub(super) smpte_fps: f64,
    /// Anchor time in seconds at `anchor_host_ns`.
    pub(super) anchor_seconds: f64,
    /// Host time (nanoseconds since process epoch) when `anchor_seconds` was captured.
    pub(super) anchor_host_ns: u64,
    /// Start time in seconds (for `CAClockGetStartTime`).
    pub(super) start_seconds: f64,
    pub(super) properties: HashMap<u32, Vec<u8>>,
    pub(super) listeners: Vec<ClockListener>,
}

pub(super) struct CAClockObj {
    pub(super) state: Mutex<CAClockState>,
}

pub(super) fn process_epoch() -> Instant {
    pub(super) static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

pub(super) fn current_host_time_ns() -> u64 {
    process_epoch().elapsed().as_nanos() as u64
}

impl CAClockState {
    pub(super) fn new() -> Self {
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

    pub(super) fn current_seconds(&self, now_ns: u64) -> f64 {
        if !self.running {
            return self.anchor_seconds;
        }
        let dt = now_ns.saturating_sub(self.anchor_host_ns) as f64 / 1_000_000_000.0;
        self.anchor_seconds + dt * self.play_rate
    }

    pub(super) fn seconds_to_clock_time(&self, secs: f64, now_ns: u64, fmt: u32) -> Result<CAClockTime, i32> {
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

    pub(super) fn clock_time_to_seconds(&self, t: &CAClockTime) -> Result<f64, i32> {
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

pub(super) fn seconds_to_smpte(secs: f64, fps: f64, subframe_divisor: u16) -> SMPTETime {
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

pub(super) fn smpte_to_seconds(smpte: &SMPTETime, fps: f64) -> f64 {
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

pub(super) fn notify_listeners(listeners: &[ClockListener], msg: u32, param: *const c_void) {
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
        } else if prop_id == 0x746d_706f && bytes.len() >= 16 {
            // kCAClockProperty_TempoMap ('tmpo'): CATempoMapEntry { beats: f64, tempo_bpm: f64 }
            let bpm = f64::from_ne_bytes(bytes[8..16].try_into().unwrap());
            if bpm.is_finite() && bpm > 0.0 {
                st.tempo_bpm = bpm;
            }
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
