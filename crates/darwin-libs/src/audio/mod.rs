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


mod clock;
mod audiotoolbox;
mod hal;

#[cfg(test)]
mod tests;

pub use clock::*;
pub use audiotoolbox::*;
pub use hal::*;

fn init_midi_thread_tsd() {
    let _ = crate::init_thread_tsd();
}

fn midi_block_copy(block: *mut c_void) -> *mut c_void {
    crate::dispatch::block_copy(block)
}

fn midi_block_release(block: *mut c_void) {
    crate::dispatch::block_release(block);
}

fn midi_create_cf_dict(entries: &[(&str, darwin_gui::coremidi::MidiPropVal)]) -> *mut c_void {
    let dict = crate::cf::cf_dictionary_create_mutable(
        core::ptr::null(),
        entries.len() as isize,
        core::ptr::null(),
        core::ptr::null(),
    );
    if dict.is_null() {
        return core::ptr::null_mut();
    }
    for (k, v) in entries {
        let cf_k = crate::cf::create_cf_string_from_str(k);
        let cf_v = match v {
            darwin_gui::coremidi::MidiPropVal::Str(s) => crate::cf::create_cf_string_from_str(s),
            darwin_gui::coremidi::MidiPropVal::Int(n) => {
                crate::cf::cf_number_create(core::ptr::null(), 3, (n as *const i32) as *const c_void)
            }
        };
        if !cf_k.is_null() && !cf_v.is_null() {
            crate::cf::cf_dictionary_set_value(dict, cf_k, cf_v);
        }
    }
    dict
}

fn midi_create_cf_data(bytes: &[u8]) -> *mut c_void {
    crate::cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize)
}

fn midi_read_cf_data(ptr: *const c_void) -> Option<Vec<u8>> {
    if ptr.is_null() {
        return None;
    }
    let len = crate::cf::cf_data_get_length(ptr);
    if len < 0 {
        return None;
    }
    if len == 0 {
        return Some(Vec::new());
    }
    let p = crate::cf::cf_data_get_byte_ptr(ptr);
    if p.is_null() {
        return None;
    }
    Some(unsafe { core::slice::from_raw_parts(p, len as usize) }.to_vec())
}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    darwin_gui::coremidi::set_coremidi_bridge(darwin_gui::coremidi::CoreMidiBridge {
        create_cf_str: crate::cf::create_cf_string_from_str,
        read_cf_str: crate::cf::read_cf_string,
        create_cf_dict: midi_create_cf_dict,
        create_cf_data: midi_create_cf_data,
        read_cf_data: midi_read_cf_data,
        wake_main_runloop: crate::cf::wake_main_runloop,
        block_copy: midi_block_copy,
        block_release: midi_block_release,
        init_thread_tsd: init_midi_thread_tsd,
    });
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
    reg!("_AudioFileReadPacketData", audio_file_read_packet_data);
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
    reg!("_MusicSequenceNewTrack", music_seq_new_track);
    reg!("_MusicSequenceGetTrackCount", music_seq_get_track_count_real);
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
    reg!("_MusicTrackNewMIDINoteEvent", music_track_new_midi_note_event);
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
    reg!("_AudioObjectIsPropertySettable", audio_object_is_property_settable);
    reg!("_AudioObjectSetPropertyData", audio_object_set_property_data);
    reg!("_AudioObjectAddPropertyListener", audio_return_ok);
    reg!("_AudioObjectRemovePropertyListener", audio_return_ok);
    reg!("_AudioDeviceCreateIOProcID", audio_device_create_io_proc_id);
    reg!("_AudioDeviceDestroyIOProcID", audio_device_destroy_io_proc_id);
    reg!("_AudioDeviceGetCurrentTime", audio_device_get_current_time);
    reg!("_AudioDeviceStart", audio_device_start);
    reg!("_AudioDeviceStop", audio_device_stop);
}

