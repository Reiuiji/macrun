use super::*;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AudioObjectPropertyAddress {
    pub(super) m_selector: u32,
    pub(super) m_scope: u32,
    pub(super) m_element: u32,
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
pub(super) struct IoProcEntry {
    pub(super) dev: u32,
    pub(super) proc_ptr: usize,
    pub(super) client_data: usize,
    pub(super) running: Arc<AtomicBool>,
}

pub(super) static IO_PROCS: crate::StateMap<usize, IoProcEntry> = crate::StateMap::new();
pub(super) static NEXT_IO_PROC_ID: AtomicUsize = AtomicUsize::new(0x494F_0001);
pub(super) static HAL_DEVICE_BUFFER_SIZES: crate::StateMap<u32, u32> = crate::StateMap::new();
pub(super) static HAL_DEVICE_SAMPLE_RATES: crate::StateMap<u32, f64> = crate::StateMap::new();

pub(super) fn hal_device_buffer_size(object_id: u32) -> u32 {
    HAL_DEVICE_BUFFER_SIZES.lock().get(&object_id).copied().unwrap_or(512)
}

pub(super) fn hal_device_sample_rate(object_id: u32, fallback: f64) -> f64 {
    HAL_DEVICE_SAMPLE_RATES.lock().get(&object_id).copied().unwrap_or(fallback)
}

pub(super) fn lookup_hal_device(object_id: u32) -> crate::host_bridges::HostAudioDevice {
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
            | b"oink" | b"jack" | b"tran" | b"sdir" | b"schn" | b"pft " | b"pft#" | b"vfmt"
            | b"cstm",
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
        (_, b"sfmt" | b"pft " | b"vfmt") => core::mem::size_of::<crate::media::AudioStreamBasicDesc>() as u32,
        (_, b"pft#") => (core::mem::size_of::<crate::media::AudioStreamBasicDesc>() + 16) as u32,
        (_, b"fsiz" | b"saft" | b"ltnc" | b"livn" | b"tran" | b"sdir" | b"schn" | b"oink" | b"hogm") => 4,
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
            let sr = hal_device_sample_rate(object_id, dev.sample_rate);
            unsafe {
                *(out_data as *mut f64) = sr;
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
        (_, b"sfmt" | b"pft " | b"vfmt") => {
            let need = core::mem::size_of::<crate::media::AudioStreamBasicDesc>();
            if avail < need { return PARAM_ERR; }
            let dev = lookup_hal_device(object_id);
            let sr = hal_device_sample_rate(object_id, dev.sample_rate);
            let ch = if is_input { dev.input_channels.max(1) } else { dev.output_channels.max(1) };
            let asbd = crate::media::AudioStreamBasicDesc {
                sample_rate: sr,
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
        (_, b"pft#") => {
            let asbd_sz = core::mem::size_of::<crate::media::AudioStreamBasicDesc>();
            let need = asbd_sz + 16;
            if avail < need { return PARAM_ERR; }
            let dev = lookup_hal_device(object_id);
            let sr = hal_device_sample_rate(object_id, dev.sample_rate);
            let ch = if is_input { dev.input_channels.max(1) } else { dev.output_channels.max(1) };
            let asbd = crate::media::AudioStreamBasicDesc {
                sample_rate: sr,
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
                let range_ptr = (out_data as *mut u8).add(asbd_sz) as *mut f64;
                *range_ptr = 44100.0;
                *range_ptr.add(1) = 96000.0;
                *io_data_size = need as u32;
            }
            NO_ERR
        }
        (_, b"fsiz") => {
            if avail < 4 { return PARAM_ERR; }
            let fsz = hal_device_buffer_size(object_id);
            unsafe {
                *(out_data as *mut u32) = fsz;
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
        (_, b"livn" | b"schn") => {
            if avail < 4 { return PARAM_ERR; }
            unsafe {
                *(out_data as *mut u32) = 1;
                *io_data_size = 4;
            }
            NO_ERR
        }
        (_, b"sdir") => {
            if avail < 4 { return PARAM_ERR; }
            unsafe {
                *(out_data as *mut u32) = if is_input { 1 } else { 0 };
                *io_data_size = 4;
            }
            NO_ERR
        }
        (_, b"oink" | b"hogm") => {
            if avail < 4 { return PARAM_ERR; }
            unsafe {
                *(out_data as *mut i32) = -1;
                *io_data_size = 4;
            }
            NO_ERR
        }
        (_, b"stms" | b"stm#") => {
            let dev = lookup_hal_device(object_id);
            let ch = if is_input { dev.input_channels } else { dev.output_channels };
            if ch == 0 {
                unsafe { *io_data_size = 0 };
                return NO_ERR;
            }
            if avail < 4 { return PARAM_ERR; }
            unsafe {
                *(out_data as *mut u32) = if is_input { 2 } else { 1 };
                *io_data_size = 4;
            }
            NO_ERR
        }
        _ => 0x7768_6f3f_u32 as i32,
    }
}

pub extern "C" fn audio_object_is_property_settable(
    _object_id: u32,
    address: *const AudioObjectPropertyAddress,
    out_is_settable: *mut u8,
) -> i32 {
    if address.is_null() || out_is_settable.is_null() {
        return PARAM_ERR;
    }
    let addr = unsafe { *address };
    let settable = matches!(
        &addr.m_selector.to_be_bytes(),
        b"fsiz" | b"nsrt" | b"sfmt" | b"pft " | b"vfmt" | b"oink" | b"hogm"
    );
    unsafe { *out_is_settable = u8::from(settable) };
    NO_ERR
}

pub extern "C" fn audio_object_set_property_data(
    object_id: u32,
    address: *const AudioObjectPropertyAddress,
    _qual_size: u32,
    _qual_data: *const c_void,
    data_size: u32,
    in_data: *const c_void,
) -> i32 {
    if address.is_null() {
        return PARAM_ERR;
    }
    let addr = unsafe { *address };
    if !in_data.is_null() {
        match &addr.m_selector.to_be_bytes() {
            b"fsiz" if data_size >= 4 => {
                let v = unsafe { *(in_data as *const u32) }.clamp(64, 4096);
                HAL_DEVICE_BUFFER_SIZES.lock().insert(object_id, v);
            }
            b"nsrt" if data_size >= 8 => {
                let sr = unsafe { *(in_data as *const f64) };
                if sr.is_finite() && (8000.0..=192000.0).contains(&sr) {
                    HAL_DEVICE_SAMPLE_RATES.lock().insert(object_id, sr);
                }
            }
            _ => {}
        }
    }
    NO_ERR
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
    IO_PROCS.lock()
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
    if let Some(entry) = IO_PROCS.lock().remove(&(proc_id as usize)) {
        entry.running.store(false, Ordering::Release);
    }
    NO_ERR
}

pub(super) struct AudioInputRing {
    samples: std::collections::VecDeque<f32>,
    max_samples: usize,
    carry: [u8; 4],
    carry_len: usize,
}

impl AudioInputRing {
    pub(super) fn new(max_samples: usize) -> Self {
        let cap = max_samples.max(1);
        Self {
            samples: std::collections::VecDeque::with_capacity(cap),
            max_samples: cap,
            carry: [0u8; 4],
            carry_len: 0,
        }
    }

    pub(super) fn push_f32le_bytes(&mut self, mut bytes: &[u8]) {
        if self.carry_len > 0 {
            let need = 4 - self.carry_len;
            let take = need.min(bytes.len());
            self.carry[self.carry_len..self.carry_len + take].copy_from_slice(&bytes[..take]);
            self.carry_len += take;
            bytes = &bytes[take..];
            if self.carry_len == 4 {
                self.push_sample(f32::from_le_bytes(self.carry));
                self.carry_len = 0;
            }
        }
        let mut chunks = bytes.chunks_exact(4);
        for ch in &mut chunks {
            self.push_sample(f32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]));
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            self.carry[..rem.len()].copy_from_slice(rem);
            self.carry_len = rem.len();
        }
    }

    #[inline]
    fn push_sample(&mut self, s: f32) {
        if self.samples.len() >= self.max_samples {
            self.samples.pop_front();
        }
        self.samples.push_back(s);
    }

    pub(super) fn pop_into(&mut self, dst: &mut [f32]) -> usize {
        let take = dst.len().min(self.samples.len());
        for slot in &mut dst[..take] {
            *slot = self.samples.pop_front().unwrap_or(0.0);
        }
        if take < dst.len() {
            dst[take..].fill(0.0);
        }
        take
    }
}

pub extern "C" fn audio_device_start(_dev: u32, proc_id: *mut c_void) -> i32 {
    let entry_opt = IO_PROCS.lock().get(&(proc_id as usize)).cloned();
    let Some(entry) = entry_opt else {
        return NO_ERR;
    };
    if entry.proc_ptr == 0 || entry.running.swap(true, Ordering::AcqRel) {
        return NO_ERR;
    }
    let _ = std::thread::Builder::new().name("coreaudio-hal".into()).spawn(move || {
        crate::init_thread_tsd();
        let dev_info = lookup_hal_device(entry.dev);
        let frames = hal_device_buffer_size(entry.dev) as usize;
        let in_ch = dev_info.input_channels.min(32) as usize;
        let mut out_ch = dev_info.output_channels.min(32) as usize;
        if in_ch == 0 && out_ch == 0 {
            out_ch = 2;
        }
        let sr = hal_device_sample_rate(entry.dev, dev_info.sample_rate)
            .round()
            .clamp(8000.0, 192000.0) as u32;
        let target = (!dev_info.node_name.is_empty()).then_some(dev_info.node_name.as_str());
        let mut sink = if out_ch > 0 {
            crate::host_bridges::spawn_host_audio_sink_for_target(sr, out_ch as u32, target)
        } else {
            None
        };
        let mut source = if in_ch > 0 {
            crate::host_bridges::spawn_host_audio_source_for_target(sr, in_ch as u32, target)
        } else {
            None
        };
        let in_ring = (in_ch > 0)
            .then(|| Arc::new(Mutex::new(AudioInputRing::new((frames * in_ch * 4).max(4096)))));
        let in_reader = if let (Some(child), Some(ring)) = (&mut source, &in_ring) {
            child.stdout.take().and_then(|mut stdout| {
                let ring_cl = Arc::clone(ring);
                let run_cl = Arc::clone(&entry.running);
                let read_sz = (frames * in_ch * 4).max(1024);
                std::thread::Builder::new()
                    .name("coreaudio-hal-in".into())
                    .spawn(move || {
                        let mut buf = vec![0u8; read_sz];
                        while run_cl.load(Ordering::Acquire) {
                            match std::io::Read::read(&mut stdout, &mut buf) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    ring_cl.lock().unwrap().push_f32le_bytes(&buf[..n]);
                                }
                            }
                        }
                    })
                    .ok()
            })
        } else {
            None
        };
        let mut in_pcm = if in_ch > 0 { vec![0.0_f32; frames * in_ch] } else { Vec::new() };
        let mut out_pcm = if out_ch > 0 { vec![0.0_f32; frames * out_ch] } else { Vec::new() };
        let mut sample_pos: f64 = 0.0;
        let period = std::time::Duration::from_nanos((frames as u64 * 1_000_000_000) / (sr as u64));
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
            if let Some(ref ring) = in_ring {
                let _ = ring.lock().unwrap().pop_into(&mut in_pcm);
            }
            if out_ch > 0 {
                out_pcm.fill(0.0);
            }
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
            let in_abl = if in_ch > 0 {
                AudioBufListC {
                    m_number_buffers: 1,
                    m_buffers: [AudioBufC {
                        m_number_channels: in_ch as u32,
                        m_data_byte_size: (frames * in_ch * 4) as u32,
                        m_data: in_pcm.as_mut_ptr() as *mut c_void,
                    }],
                }
            } else {
                AudioBufListC {
                    m_number_buffers: 0,
                    m_buffers: [AudioBufC {
                        m_number_channels: 0,
                        m_data_byte_size: 0,
                        m_data: core::ptr::null_mut(),
                    }],
                }
            };
            let mut out_abl = if out_ch > 0 {
                AudioBufListC {
                    m_number_buffers: 1,
                    m_buffers: [AudioBufC {
                        m_number_channels: out_ch as u32,
                        m_data_byte_size: (frames * out_ch * 4) as u32,
                        m_data: out_pcm.as_mut_ptr() as *mut c_void,
                    }],
                }
            } else {
                AudioBufListC {
                    m_number_buffers: 0,
                    m_buffers: [AudioBufC {
                        m_number_channels: 0,
                        m_data_byte_size: 0,
                        m_data: core::ptr::null_mut(),
                    }],
                }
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
            if out_ch > 0 {
                if let Some(ref mut child) = sink {
                    if let Some(ref mut stdin) = child.stdin {
                        let bytes = unsafe {
                            std::slice::from_raw_parts(
                                out_pcm.as_ptr() as *const u8,
                                out_pcm.len() * 4,
                            )
                        };
                        if stdin.write_all(bytes).is_err() {
                            sink = None;
                        }
                    }
                }
            }
            sample_pos += frames as f64;
            next_tick += period;
            let now = Instant::now();
            if next_tick > now {
                std::thread::sleep(next_tick - now);
            } else {
                next_tick = now;
            }
        }
        // Kill capture child before joining reader thread so blocking read() unblocks immediately.
        if let Some(mut child) = source {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(handle) = in_reader {
            let _ = handle.join();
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
    if let Some(entry) = IO_PROCS.lock().get(&(proc_id as usize)) {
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
