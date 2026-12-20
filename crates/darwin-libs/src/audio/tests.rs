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

#[test]
fn coreaudio_hal_stream_ids_and_settable_properties_persist() {
    let dev_id = 9999u32;
    let out_scope = u32::from_be_bytes(*b"outp");
    let addr_stm = AudioObjectPropertyAddress {
        m_selector: u32::from_be_bytes(*b"stm#"),
        m_scope: out_scope,
        m_element: 0,
    };
    let mut stm_id = 0u32;
    let mut sz = 4u32;
    assert_eq!(
        audio_object_get_property_data(
            dev_id,
            &raw const addr_stm,
            0,
            core::ptr::null(),
            &raw mut sz,
            (&raw mut stm_id) as *mut c_void,
        ),
        NO_ERR
    );
    assert_eq!(stm_id, 1);

    let addr_fsiz = AudioObjectPropertyAddress {
        m_selector: u32::from_be_bytes(*b"fsiz"),
        m_scope: out_scope,
        m_element: 0,
    };
    let mut settable = 0u8;
    assert_eq!(
        audio_object_is_property_settable(dev_id, &raw const addr_fsiz, &raw mut settable),
        NO_ERR
    );
    assert_eq!(settable, 1);

    let new_fsiz = 256u32;
    assert_eq!(
        audio_object_set_property_data(
            dev_id,
            &raw const addr_fsiz,
            0,
            core::ptr::null(),
            4,
            (&raw const new_fsiz) as *const c_void,
        ),
        NO_ERR
    );
    let mut read_fsiz = 0u32;
    sz = 4;
    assert_eq!(
        audio_object_get_property_data(
            dev_id,
            &raw const addr_fsiz,
            0,
            core::ptr::null(),
            &raw mut sz,
            (&raw mut read_fsiz) as *mut c_void,
        ),
        NO_ERR
    );
    assert_eq!(read_fsiz, 256);

    let addr_nsrt = AudioObjectPropertyAddress {
        m_selector: u32::from_be_bytes(*b"nsrt"),
        m_scope: out_scope,
        m_element: 0,
    };
    let new_sr = 44100.0f64;
    assert_eq!(
        audio_object_set_property_data(
            dev_id,
            &raw const addr_nsrt,
            0,
            core::ptr::null(),
            8,
            (&raw const new_sr) as *const c_void,
        ),
        NO_ERR
    );
    let mut read_sr = 0.0f64;
    sz = 8;
    assert_eq!(
        audio_object_get_property_data(
            dev_id,
            &raw const addr_nsrt,
            0,
            core::ptr::null(),
            &raw mut sz,
            (&raw mut read_sr) as *mut c_void,
        ),
        NO_ERR
    );
    assert_eq!(read_sr, 44100.0);
}

#[test]
fn lookup_hal_device_preserves_channels_and_node_name() {
    let devs = crate::host_bridges::enumerate_host_audio_devices();
    assert!(!devs.is_empty());
    let first = &devs[0];
    let found = lookup_hal_device(first.device_id);
    assert_eq!(found.device_id, first.device_id);
    assert_eq!(found.node_name, first.node_name);
    assert_eq!(found.output_channels, first.output_channels);
    assert_eq!(found.input_channels, first.input_channels);
}

#[test]
fn audio_input_ring_decodes_f32le_handles_split_bytes_underrun_and_overflow() {
    let mut ring = AudioInputRing::new(3);
    let s1 = 0.25_f32.to_le_bytes();
    let s2 = (-0.5_f32).to_le_bytes();
    let s3 = 0.75_f32.to_le_bytes();
    let s4 = 1.0_f32.to_le_bytes();

    // Feed split byte boundaries across pushes.
    let mut stream = Vec::new();
    stream.extend_from_slice(&s1);
    stream.extend_from_slice(&s2);
    stream.extend_from_slice(&s3);
    stream.extend_from_slice(&s4);

    ring.push_f32le_bytes(&stream[..3]);
    ring.push_f32le_bytes(&stream[3..9]);
    ring.push_f32le_bytes(&stream[9..]);

    // Capacity is 3, so oldest sample (0.25) was evicted.
    let mut out = [9.0_f32; 5];
    let copied = ring.pop_into(&mut out);
    assert_eq!(copied, 3);
    assert_eq!(out, [-0.5, 0.75, 1.0, 0.0, 0.0]);
}
