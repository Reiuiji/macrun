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

pub extern "C" fn audio_converter_new(
    _in_src: *const c_void,
    _in_dst: *const c_void,
    out_converter: *mut *mut c_void,
) -> i32 {
    write_out(out_converter, core::ptr::null_mut());
    PARAM_ERR
}

pub extern "C" fn audio_converter_dispose(_converter: *mut c_void) -> i32 {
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
// AudioUnit
// ============================================================================

pub extern "C" fn audio_component_find_next(
    _comp: *mut c_void,
    _desc: *const c_void,
) -> *mut c_void {
    core::ptr::null_mut()
}

pub extern "C" fn audio_component_instance_new(
    _comp: *mut c_void,
    out_instance: *mut *mut c_void,
) -> i32 {
    write_out(out_instance, core::ptr::null_mut());
    INVALID_COMPONENT_ID
}

pub extern "C" fn audio_component_instance_dispose(_instance: *mut c_void) -> i32 {
    0
}

pub extern "C" fn audio_unit_initialize(_unit: *mut c_void) -> i32 {
    0
}

pub extern "C" fn audio_unit_uninitialize(_unit: *mut c_void) -> i32 {
    0
}

pub extern "C" fn audio_unit_reset(_unit: *mut c_void, _scope: u32, _element: u32) -> i32 {
    0
}

pub extern "C" fn audio_output_unit_start(_unit: *mut c_void) -> i32 {
    0
}

pub extern "C" fn audio_output_unit_stop(_unit: *mut c_void) -> i32 {
    0
}

pub extern "C" fn audio_unit_get_property(
    _unit: *mut c_void,
    _id: u32,
    _scope: u32,
    _element: u32,
    _out_data: *mut c_void,
    _io_data_size: *mut u32,
) -> i32 {
    K_AUDIO_UNIT_ERR_INVALID_PROPERTY
}

pub extern "C" fn audio_unit_get_property_info(
    _unit: *mut c_void,
    _id: u32,
    _scope: u32,
    _element: u32,
    out_data_size: *mut u32,
    out_writable: *mut u8,
) -> i32 {
    write_out(out_data_size, 0);
    write_out(out_writable, 0);
    K_AUDIO_UNIT_ERR_INVALID_PROPERTY
}

pub extern "C" fn audio_unit_set_property(
    _unit: *mut c_void,
    _id: u32,
    _scope: u32,
    _element: u32,
    _in_data: *const c_void,
    _in_data_size: u32,
) -> i32 {
    K_AUDIO_UNIT_ERR_INVALID_PROPERTY
}

pub extern "C" fn audio_unit_render(
    _unit: *mut c_void,
    _io_action_flags: *mut u32,
    _in_time_stamp: *const c_void,
    _in_output_bus: u32,
    _in_num_frames: u32,
    _io_data: *mut c_void,
) -> i32 {
    K_AUDIO_UNIT_ERR_INVALID_PROPERTY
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
    _prop: *const c_void,
    out_val: *mut i32,
) -> i32 {
    if obj == 0 {
        write_out(out_val, 0);
        return K_MIDI_UNKNOWN_PROPERTY;
    }
    write_out(out_val, obj as i32);
    0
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

        assert_eq!(expected.len(), 38);
        assert_eq!(syms.len(), 38);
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
