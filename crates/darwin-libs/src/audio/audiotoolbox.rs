use super::*;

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
pub(super) struct AudioFileRecord {
    pub(super) path: String,
    pub(super) duration_secs: f64,
    pub(super) sample_rate: f64,
    pub(super) channels: u32,
    pub(super) total_frames: i64,
    pub(super) file_asbd: crate::media::AudioStreamBasicDesc,
    pub(super) client_asbd: crate::media::AudioStreamBasicDesc,
    pub(super) pcm_f32: Option<Vec<f32>>,
    pub(super) cursor_frame: usize,
}

pub(super) static AUDIO_FILES: crate::StateMap<usize, AudioFileRecord> = crate::StateMap::new();
pub(super) static NEXT_AUDIO_FILE_ID: AtomicUsize = AtomicUsize::new(0x4146_0001);

pub(super) fn resolve_url_host_path(url: *const c_void) -> Option<String> {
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

pub(super) fn build_audio_file_record(path: String) -> Option<AudioFileRecord> {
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
    AUDIO_FILES.lock()
        .insert(id, rec);
    unsafe { *out_id = id as *mut c_void };
    NO_ERR
}

pub extern "C" fn audio_file_close(af: *const c_void) -> i32 {
    let id = af as usize;
    { let mut m = AUDIO_FILES.lock();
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
    let guard = AUDIO_FILES.lock();
    let Some(_rec) = guard.get(&(af as usize)) else {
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
    let guard = AUDIO_FILES.lock();
    let Some(rec) = guard.get(&(af as usize)) else {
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
    let Some(rec) = AUDIO_FILES.lock().get(&(af as usize)).cloned()
    else {
        unsafe { *out_ext = core::ptr::null_mut() };
        return PARAM_ERR;
    };
    let id = NEXT_AUDIO_FILE_ID.fetch_add(1, Ordering::Relaxed);
    AUDIO_FILES.lock()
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
    let guard = AUDIO_FILES.lock();
    let Some(rec) = guard.get(&(ext as usize)) else {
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
    let mut guard = AUDIO_FILES.lock();
    let Some(rec) = guard.get_mut(&(ext as usize)) else {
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
    let mut guard = AUDIO_FILES.lock();
    let Some(rec) = guard.get_mut(&(ext as usize)) else {
        return PARAM_ERR;
    };
    rec.cursor_frame = frame_offset.max(0) as usize;
    NO_ERR
}

#[repr(C)]
pub(super) struct AudioBufC {
    pub(super) m_number_channels: u32,
    pub(super) m_data_byte_size: u32,
    pub(super) m_data: *mut c_void,
}

#[repr(C)]
pub(super) struct AudioBufListC {
    pub(super) m_number_buffers: u32,
    pub(super) m_buffers: [AudioBufC; 1],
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
        let guard = AUDIO_FILES.lock();
        let Some(rec) = guard.get(&(ext as usize)) else {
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
        let mut guard = AUDIO_FILES.lock();
        if let Some(rec) = guard.get_mut(&(ext as usize)) {
            rec.pcm_f32 = Some(decoded);
        }
    }
    let mut guard = AUDIO_FILES.lock();
    let Some(rec) = guard.get_mut(&(ext as usize)) else {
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

pub extern "C" fn audio_file_read_packet_data(
    af: *const c_void,
    _use_cache: u8,
    io_num_bytes: *mut u32,
    _out_packet_descs: *mut c_void,
    in_starting_packet: i64,
    io_num_packets: *mut u32,
    out_buffer: *mut c_void,
) -> i32 {
    if io_num_bytes.is_null() || io_num_packets.is_null() || out_buffer.is_null() {
        return PARAM_ERR;
    }
    let req_packets = unsafe { *io_num_packets } as usize;
    let max_bytes = unsafe { *io_num_bytes } as usize;
    let (path, sr, ch, need_decode) = {
        let guard = AUDIO_FILES.lock();
        let Some(rec) = guard.get(&(af as usize)) else {
            unsafe {
                *io_num_bytes = 0;
                *io_num_packets = 0;
            }
            return PARAM_ERR;
        };
        (
            rec.path.clone(),
            rec.sample_rate.round().max(8000.0) as u32,
            rec.channels.max(1),
            rec.pcm_f32.is_none(),
        )
    };
    if need_decode {
        let decoded =
            crate::host_bridges::decode_audio_pcm_f32(&path, sr, ch, 0.0, None).unwrap_or_default();
        if let Some(rec) = AUDIO_FILES.lock().get_mut(&(af as usize)) {
            rec.pcm_f32 = Some(decoded);
        }
    }
    let guard = AUDIO_FILES.lock();
    let Some(rec) = guard.get(&(af as usize)) else {
        return PARAM_ERR;
    };
    let ch_u = ch as usize;
    let frame_bytes = ch_u * 4;
    let pcm = rec.pcm_f32.as_deref().unwrap_or(&[]);
    let total_frames = pcm.len() / ch_u.max(1);
    let start = in_starting_packet.max(0) as usize;
    if start >= total_frames || req_packets == 0 || max_bytes < frame_bytes {
        unsafe {
            *io_num_bytes = 0;
            *io_num_packets = 0;
        }
        return NO_ERR;
    }
    let avail = (total_frames - start)
        .min(req_packets)
        .min(max_bytes / frame_bytes);
    let byte_count = avail * frame_bytes;
    unsafe {
        core::ptr::copy_nonoverlapping(
            pcm[start * ch_u..].as_ptr() as *const u8,
            out_buffer as *mut u8,
            byte_count,
        );
        *io_num_bytes = byte_count as u32;
        *io_num_packets = avail as u32;
    }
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
