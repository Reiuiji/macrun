//! Native ABI thunks for Apple Accelerate `vDSP` vector, filter, and FFT routines.

use std::collections::HashMap;
use std::f64::consts::PI;
use std::ffi::{c_int, c_void};

/// Apple `DSPSplitComplex` split real/imaginary float buffer pair.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct DSPSplitComplex {
    pub realp: *mut f32,
    pub imagp: *mut f32,
}

/// Apple `DSPDoubleSplitComplex` split real/imaginary f64 buffer pair.
#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct DSPDoubleSplitComplex {
    pub realp: *mut f64,
    pub imagp: *mut f64,
}

struct FftSetup {
    #[allow(dead_code)]
    log2n: usize,
}

const FFT_FORWARD: i32 = 1;
const FFT_INVERSE: i32 = -1;

/// Vector add: `c[k*ic] = a[k*ia] + b[k*ib]`.
pub extern "C" fn vdsp_vadd(
    a: *const f32,
    ia: isize,
    b: *const f32,
    ib: isize,
    c: *mut f32,
    ic: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || b.is_null() || c.is_null() {
        return;
    }
    for k in 0..n {
        let ki = k as isize;
        unsafe {
            *c.offset(ki * ic) = *a.offset(ki * ia) + *b.offset(ki * ib);
        }
    }
}

/// Vector subtract (Apple argument order): `c[k*ic] = a[k*ia] - b[k*ib]`.
pub extern "C" fn vdsp_vsub(
    b: *const f32,
    ib: isize,
    a: *const f32,
    ia: isize,
    c: *mut f32,
    ic: isize,
    n: usize,
) {
    if n == 0 || b.is_null() || a.is_null() || c.is_null() {
        return;
    }
    for k in 0..n {
        let ki = k as isize;
        unsafe {
            *c.offset(ki * ic) = *a.offset(ki * ia) - *b.offset(ki * ib);
        }
    }
}

/// Vector multiply: `c[k*ic] = a[k*ia] * b[k*ib]`.
pub extern "C" fn vdsp_vmul(
    a: *const f32,
    ia: isize,
    b: *const f32,
    ib: isize,
    c: *mut f32,
    ic: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || b.is_null() || c.is_null() {
        return;
    }
    for k in 0..n {
        let ki = k as isize;
        unsafe {
            *c.offset(ki * ic) = *a.offset(ki * ia) * *b.offset(ki * ib);
        }
    }
}

/// Vector-scalar multiply: `c[k*ic] = a[k*ia] * (*b_scalar)`.
pub extern "C" fn vdsp_vsmul(
    a: *const f32,
    ia: isize,
    b_scalar: *const f32,
    c: *mut f32,
    ic: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || b_scalar.is_null() || c.is_null() {
        return;
    }
    let scalar = unsafe { *b_scalar };
    for k in 0..n {
        let ki = k as isize;
        unsafe {
            *c.offset(ki * ic) = *a.offset(ki * ia) * scalar;
        }
    }
}

/// Vector-scalar add: `c[k*ic] = a[k*ia] + (*b_scalar)`.
pub extern "C" fn vdsp_vsadd(
    a: *const f32,
    ia: isize,
    b_scalar: *const f32,
    c: *mut f32,
    ic: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || b_scalar.is_null() || c.is_null() {
        return;
    }
    let scalar = unsafe { *b_scalar };
    for k in 0..n {
        let ki = k as isize;
        unsafe {
            *c.offset(ki * ic) = *a.offset(ki * ia) + scalar;
        }
    }
}

/// Vector-scalar multiply and vector add: `d[k*id] = a[k*ia] * (*b_scalar) + c[k*ic]`.
pub extern "C" fn vdsp_vsma(
    a: *const f32,
    ia: isize,
    b_scalar: *const f32,
    c: *const f32,
    ic: isize,
    d: *mut f32,
    id: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || b_scalar.is_null() || c.is_null() || d.is_null() {
        return;
    }
    let scalar = unsafe { *b_scalar };
    for k in 0..n {
        let ki = k as isize;
        unsafe {
            *d.offset(ki * id) = *a.offset(ki * ia) * scalar + *c.offset(ki * ic);
        }
    }
}

/// Vector clip to `[*low, *high]`.
pub extern "C" fn vdsp_vclip(
    a: *const f32,
    ia: isize,
    low: *const f32,
    high: *const f32,
    c: *mut f32,
    ic: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || low.is_null() || high.is_null() || c.is_null() {
        return;
    }
    let lo = unsafe { *low };
    let hi = unsafe { *high };
    for k in 0..n {
        let ki = k as isize;
        unsafe {
            let v = *a.offset(ki * ia);
            *c.offset(ki * ic) = if v < lo {
                lo
            } else if v > hi {
                hi
            } else {
                v
            };
        }
    }
}

/// Sum of vector element squares: `*c_out = sum(a[k*ia]^2)`.
pub extern "C" fn vdsp_svesq(a: *const f32, ia: isize, c_out: *mut f32, n: usize) {
    if c_out.is_null() {
        return;
    }
    if n == 0 || a.is_null() {
        unsafe { *c_out = 0.0 };
        return;
    }
    let mut sum = 0.0f64;
    for k in 0..n {
        let v = unsafe { *a.offset(k as isize * ia) } as f64;
        sum += v * v;
    }
    unsafe { *c_out = sum as f32 };
}

/// Maximum magnitude of vector elements: `*c_out = max(|a[k*ia]|)` (0.0 if `n == 0`).
pub extern "C" fn vdsp_maxmgv(a: *const f32, ia: isize, c_out: *mut f32, n: usize) {
    if c_out.is_null() {
        return;
    }
    if n == 0 || a.is_null() {
        unsafe { *c_out = 0.0 };
        return;
    }
    let mut max_mag = 0.0f32;
    for k in 0..n {
        let mag = unsafe { (*a.offset(k as isize * ia)).abs() };
        if mag > max_mag {
            max_mag = mag;
        }
    }
    unsafe { *c_out = max_mag };
}

/// Convolution/correlation: `c[i*ic] = sum_{k=0..p} a[(i+k)*ia] * f[k*if_]`.
pub extern "C" fn vdsp_conv(
    a: *const f32,
    ia: isize,
    f: *const f32,
    if_: isize,
    c: *mut f32,
    ic: isize,
    n: usize,
    p: usize,
) {
    if n == 0 || a.is_null() || f.is_null() || c.is_null() {
        return;
    }
    for i in 0..n {
        let mut acc = 0.0f64;
        for k in 0..p {
            unsafe {
                let av = *a.offset((i + k) as isize * ia) as f64;
                let fv = *f.offset(k as isize * if_) as f64;
                acc += av * fv;
            }
        }
        unsafe {
            *c.offset(i as isize * ic) = acc as f32;
        }
    }
}

/// Double-precision two-pole two-zero IIR biquad difference equation.
pub extern "C" fn vdsp_deq22_d(
    a: *const f64,
    ia: isize,
    b: *const f64,
    c: *mut f64,
    ic: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || b.is_null() || c.is_null() {
        return;
    }
    let (b0, b1, b2, b3, b4) =
        unsafe { (*b, *b.offset(1), *b.offset(2), *b.offset(3), *b.offset(4)) };
    for k in 2..(n + 2) {
        let ki = k as isize;
        unsafe {
            let y = *a.offset(ki * ia) * b0
                + *a.offset((ki - 1) * ia) * b1
                + *a.offset((ki - 2) * ia) * b2
                - *c.offset((ki - 1) * ic) * b3
                - *c.offset((ki - 2) * ic) * b4;
            *c.offset(ki * ic) = y;
        }
    }
}

/// Convert interleaved complex `c` (stepped in floats by `ic`) to split-complex `z`.
pub extern "C" fn vdsp_ctoz(
    c: *const f32,
    ic: isize,
    z: *const DSPSplitComplex,
    iz: isize,
    n: usize,
) {
    if n == 0 || c.is_null() || z.is_null() {
        return;
    }
    let z_ref = unsafe { &*z };
    if z_ref.realp.is_null() || z_ref.imagp.is_null() {
        return;
    }
    for i in 0..n {
        let ii = i as isize;
        unsafe {
            let re = *c.offset(ii * ic);
            let im = *c.offset(ii * ic + 1);
            *z_ref.realp.offset(ii * iz) = re;
            *z_ref.imagp.offset(ii * iz) = im;
        }
    }
}

/// Convert split-complex `z` to interleaved complex `c` (stepped in floats by `ic`).
pub extern "C" fn vdsp_ztoc(
    z: *const DSPSplitComplex,
    iz: isize,
    c: *mut f32,
    ic: isize,
    n: usize,
) {
    if n == 0 || z.is_null() || c.is_null() {
        return;
    }
    let z_ref = unsafe { &*z };
    if z_ref.realp.is_null() || z_ref.imagp.is_null() {
        return;
    }
    for i in 0..n {
        let ii = i as isize;
        unsafe {
            let re = *z_ref.realp.offset(ii * iz);
            let im = *z_ref.imagp.offset(ii * iz);
            *c.offset(ii * ic) = re;
            *c.offset(ii * ic + 1) = im;
        }
    }
}

/// Complex split-vector multiply, optionally conjugating `a` when `conjugate < 0`.
pub extern "C" fn vdsp_zvmul(
    a: *const DSPSplitComplex,
    ia: isize,
    b: *const DSPSplitComplex,
    ib: isize,
    c: *const DSPSplitComplex,
    ic: isize,
    n: usize,
    conjugate: i32,
) {
    if n == 0 || a.is_null() || b.is_null() || c.is_null() {
        return;
    }
    let (a_ref, b_ref, c_ref) = unsafe { (&*a, &*b, &*c) };
    if a_ref.realp.is_null()
        || a_ref.imagp.is_null()
        || b_ref.realp.is_null()
        || b_ref.imagp.is_null()
        || c_ref.realp.is_null()
        || c_ref.imagp.is_null()
    {
        return;
    }
    for i in 0..n {
        let ii = i as isize;
        unsafe {
            let ar = *a_ref.realp.offset(ii * ia);
            let ai = *a_ref.imagp.offset(ii * ia);
            let br = *b_ref.realp.offset(ii * ib);
            let bi = *b_ref.imagp.offset(ii * ib);
            let ai_eff = if conjugate < 0 { -ai } else { ai };
            *c_ref.realp.offset(ii * ic) = ar * br - ai_eff * bi;
            *c_ref.imagp.offset(ii * ic) = ar * bi + ai_eff * br;
        }
    }
}

/// Allocate an opaque FFT setup handle for transforms up to `1 << log2n`.
pub extern "C" fn vdsp_create_fftsetup(log2n: usize, _radix: i32) -> *mut c_void {
    Box::into_raw(Box::new(FftSetup { log2n })) as *mut c_void
}

/// Destroy an FFT setup handle allocated by `vdsp_create_fftsetup`.
pub extern "C" fn vdsp_destroy_fftsetup(setup: *mut c_void) {
    if !setup.is_null() {
        unsafe {
            drop(Box::from_raw(setup as *mut FftSetup));
        }
    }
}

/// In-place radix-2 Cooley-Tukey complex DFT (`inverse = false` -> exp(-i...), `inverse = true` -> exp(+i...)).
fn fft_complex(buf: &mut [(f64, f64)], inverse: bool) {
    let n = buf.len();
    if n <= 1 {
        return;
    }

    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            buf.swap(i, j);
        }
    }

    let sign = if inverse { 1.0 } else { -1.0 };
    let mut len = 2usize;
    while len <= n {
        let ang = sign * 2.0 * PI / (len as f64);
        let wlen = (ang.cos(), ang.sin());
        let half = len >> 1;
        for i in (0..n).step_by(len) {
            let mut w = (1.0f64, 0.0f64);
            for k in 0..half {
                let u = buf[i + k];
                let t = buf[i + k + half];
                let v = (t.0 * w.0 - t.1 * w.1, t.0 * w.1 + t.1 * w.0);
                buf[i + k] = (u.0 + v.0, u.1 + v.1);
                buf[i + k + half] = (u.0 - v.0, u.1 - v.1);
                w = (w.0 * wlen.0 - w.1 * wlen.1, w.0 * wlen.1 + w.1 * wlen.0);
            }
        }
        len <<= 1;
    }
}

/// In-place 1D real-to-complex / complex-to-real FFT matching Apple `vDSP_fft_zrip` scaling (`2*N` roundtrip).
pub extern "C" fn vdsp_fft_zrip(
    _setup: *const c_void,
    c: *const DSPSplitComplex,
    ic: isize,
    log2n: usize,
    direction: i32,
) {
    if log2n == 0 || c.is_null() {
        return;
    }
    let Some(n) = 1usize.checked_shl(log2n as u32) else {
        return;
    };
    let c_ref = unsafe { &*c };
    if c_ref.realp.is_null() || c_ref.imagp.is_null() {
        return;
    }
    let half = n / 2;

    if direction == FFT_FORWARD {
        let mut buf = vec![(0.0f64, 0.0f64); n];
        for k in 0..half {
            let ki = k as isize * ic;
            unsafe {
                buf[2 * k] = (*c_ref.realp.offset(ki) as f64, 0.0);
                buf[2 * k + 1] = (*c_ref.imagp.offset(ki) as f64, 0.0);
            }
        }
        fft_complex(&mut buf, false);
        unsafe {
            *c_ref.realp.offset(0) = (2.0 * buf[0].0) as f32;
            *c_ref.imagp.offset(0) = (2.0 * buf[half].0) as f32;
            for k in 1..half {
                let ki = k as isize * ic;
                *c_ref.realp.offset(ki) = (2.0 * buf[k].0) as f32;
                *c_ref.imagp.offset(ki) = (2.0 * buf[k].1) as f32;
            }
        }
    } else if direction == FFT_INVERSE {
        let mut buf = vec![(0.0f64, 0.0f64); n];
        unsafe {
            buf[0] = (*c_ref.realp.offset(0) as f64, 0.0);
            buf[half] = (*c_ref.imagp.offset(0) as f64, 0.0);
            for k in 1..half {
                let ki = k as isize * ic;
                let re = *c_ref.realp.offset(ki) as f64;
                let im = *c_ref.imagp.offset(ki) as f64;
                buf[k] = (re, im);
                buf[n - k] = (re, -im);
            }
        }
        fft_complex(&mut buf, true);
        for k in 0..half {
            let ki = k as isize * ic;
            unsafe {
                *c_ref.realp.offset(ki) = buf[2 * k].0 as f32;
                *c_ref.imagp.offset(ki) = buf[2 * k + 1].0 as f32;
            }
        }
    }
}

pub extern "C" fn vdsp_vclr(c: *mut f32, ic: isize, n: usize) {
    if c.is_null() || n == 0 { return; }
    for i in 0..n {
        unsafe { *c.offset(i as isize * ic) = 0.0 };
    }
}

pub extern "C" fn vdsp_maxv(a: *const f32, ia: isize, c: *mut f32, n: usize) {
    if a.is_null() || c.is_null() || n == 0 { return; }
    let mut m = f32::NEG_INFINITY;
    for i in 0..n {
        let v = unsafe { *a.offset(i as isize * ia) };
        if v > m { m = v; }
    }
    unsafe { *c = m };
}

pub extern "C" fn vdsp_rmsqv(a: *const f32, ia: isize, c: *mut f32, n: usize) {
    if a.is_null() || c.is_null() || n == 0 { return; }
    let mut sum = 0.0f64;
    for i in 0..n {
        let v = unsafe { *a.offset(i as isize * ia) } as f64;
        sum += v * v;
    }
    unsafe { *c = (sum / (n as f64)).sqrt() as f32 };
}

pub extern "C" fn vdsp_vramp(a: *const f32, b: *const f32, c: *mut f32, ic: isize, n: usize) {
    if a.is_null() || b.is_null() || c.is_null() || n == 0 { return; }
    let start = unsafe { *a };
    let step = unsafe { *b };
    for i in 0..n {
        unsafe { *c.offset(i as isize * ic) = start + (i as f32) * step };
    }
}

pub extern "C" fn vdsp_vmaxmg(
    a: *const f32, ia: isize,
    b: *const f32, ib: isize,
    c: *mut f32, ic: isize,
    n: usize,
) {
    if a.is_null() || b.is_null() || c.is_null() || n == 0 { return; }
    for i in 0..n {
        let va = unsafe { *a.offset(i as isize * ia) }.abs();
        let vb = unsafe { *b.offset(i as isize * ib) }.abs();
        unsafe { *c.offset(i as isize * ic) = va.max(vb) };
    }
}

pub extern "C" fn vdsp_vmmsb(
    a: *const f32, ia: isize,
    b: *const f32, ib: isize,
    c: *const f32, ic: isize,
    d: *const f32, id: isize,
    e: *mut f32, ie: isize,
    n: usize,
) {
    if a.is_null() || b.is_null() || c.is_null() || d.is_null() || e.is_null() || n == 0 { return; }
    for i in 0..n {
        let va = unsafe { *a.offset(i as isize * ia) };
        let vb = unsafe { *b.offset(i as isize * ib) };
        let vc = unsafe { *c.offset(i as isize * ic) };
        let vd = unsafe { *d.offset(i as isize * id) };
        unsafe { *e.offset(i as isize * ie) = va * vb - vc * vd };
    }
}

pub extern "C" fn vdsp_vlint(
    a: *const f32,
    b: *const f32, ib: isize,
    c: *mut f32, ic: isize,
    n: usize,
    m: usize,
) {
    if a.is_null() || b.is_null() || c.is_null() || n == 0 || m == 0 { return; }
    for i in 0..n {
        let idx_f = unsafe { *b.offset(i as isize * ib) }.max(0.0);
        let idx = (idx_f.floor() as usize).min(m.saturating_sub(1));
        let frac = idx_f - (idx as f32);
        let v0 = unsafe { *a.add(idx) };
        let v1 = unsafe { *a.add((idx + 1).min(m - 1)) };
        unsafe { *c.offset(i as isize * ic) = v0 + frac * (v1 - v0) };
    }
}

/// Double-precision vector add (`vDSP_vaddD`): `c[k*ic] = a[k*ia] + b[k*ib]`.
pub extern "C" fn vdsp_vadd_d(
    a: *const f64,
    ia: isize,
    b: *const f64,
    ib: isize,
    c: *mut f64,
    ic: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || b.is_null() || c.is_null() {
        return;
    }
    for k in 0..n {
        let ki = k as isize;
        unsafe {
            *c.offset(ki * ic) = *a.offset(ki * ia) + *b.offset(ki * ib);
        }
    }
}

/// Double-precision dot product (`vDSP_dotprD`): `*c = sum_k a[k*ia] * b[k*ib]`.
pub extern "C" fn vdsp_dotpr_d(
    a: *const f64,
    ia: isize,
    b: *const f64,
    ib: isize,
    c: *mut f64,
    n: usize,
) {
    if c.is_null() {
        return;
    }
    if n == 0 || a.is_null() || b.is_null() {
        unsafe { *c = 0.0 };
        return;
    }
    let mut acc = 0.0f64;
    for k in 0..n {
        let ki = k as isize;
        unsafe {
            acc += (*a.offset(ki * ia)) * (*b.offset(ki * ib));
        }
    }
    unsafe { *c = acc };
}

/// Double-precision in-place 1D real-to-complex / complex-to-real FFT (`vDSP_fft_zripD`).
pub extern "C" fn vdsp_fft_zrip_d(
    _setup: *const c_void,
    c: *const DSPDoubleSplitComplex,
    ic: isize,
    log2n: usize,
    direction: i32,
) {
    if log2n == 0 || c.is_null() {
        return;
    }
    let Some(n) = 1usize.checked_shl(log2n as u32) else {
        return;
    };
    let c_ref = unsafe { &*c };
    if c_ref.realp.is_null() || c_ref.imagp.is_null() {
        return;
    }
    let half = n / 2;

    if direction == FFT_FORWARD {
        let mut buf = vec![(0.0f64, 0.0f64); n];
        for k in 0..half {
            let ki = k as isize * ic;
            unsafe {
                buf[2 * k] = (*c_ref.realp.offset(ki), 0.0);
                buf[2 * k + 1] = (*c_ref.imagp.offset(ki), 0.0);
            }
        }
        fft_complex(&mut buf, false);
        unsafe {
            *c_ref.realp.offset(0) = 2.0 * buf[0].0;
            *c_ref.imagp.offset(0) = 2.0 * buf[half].0;
            for k in 1..half {
                let ki = k as isize * ic;
                *c_ref.realp.offset(ki) = 2.0 * buf[k].0;
                *c_ref.imagp.offset(ki) = 2.0 * buf[k].1;
            }
        }
    } else if direction == FFT_INVERSE {
        let mut buf = vec![(0.0f64, 0.0f64); n];
        unsafe {
            buf[0] = (*c_ref.realp.offset(0), 0.0);
            buf[half] = (*c_ref.imagp.offset(0), 0.0);
            for k in 1..half {
                let ki = k as isize * ic;
                let re = *c_ref.realp.offset(ki);
                let im = *c_ref.imagp.offset(ki);
                buf[k] = (re, im);
                buf[n - k] = (re, -im);
            }
        }
        fft_complex(&mut buf, true);
        for k in 0..half {
            let ki = k as isize * ic;
            unsafe {
                *c_ref.realp.offset(ki) = buf[2 * k].0;
                *c_ref.imagp.offset(ki) = buf[2 * k + 1].0;
            }
        }
    }
}

/// Single-precision dot product: `*c = sum_i a[i*ia] * b[i*ib]`.
pub extern "C" fn vdsp_dotpr(
    a: *const f32,
    ia: isize,
    b: *const f32,
    ib: isize,
    c: *mut f32,
    n: usize,
) {
    if c.is_null() {
        return;
    }
    if n == 0 || a.is_null() || b.is_null() {
        unsafe { *c = 0.0 };
        return;
    }
    let mut acc = 0.0f64;
    for i in 0..n {
        let ii = i as isize;
        unsafe {
            acc += (*a.offset(ii * ia) as f64) * (*b.offset(ii * ib) as f64);
        }
    }
    unsafe { *c = acc as f32 };
}

/// Single-precision vector sum: `*c = sum_i a[i*ia]`.
pub extern "C" fn vdsp_sve(a: *const f32, ia: isize, c: *mut f32, n: usize) {
    if c.is_null() {
        return;
    }
    if n == 0 || a.is_null() {
        unsafe { *c = 0.0 };
        return;
    }
    let mut acc = 0.0f64;
    for i in 0..n {
        unsafe { acc += *a.offset((i as isize) * ia) as f64 };
    }
    unsafe { *c = acc as f32 };
}

/// Double-precision vector sum: `*c = sum_i a[i*ia]`.
pub extern "C" fn vdsp_sve_d(a: *const f64, ia: isize, c: *mut f64, n: usize) {
    if c.is_null() {
        return;
    }
    if n == 0 || a.is_null() {
        unsafe { *c = 0.0 };
        return;
    }
    let mut acc = 0.0f64;
    for i in 0..n {
        unsafe { acc += *a.offset((i as isize) * ia) };
    }
    unsafe { *c = acc };
}

/// vForce transcendental vector operations (`vvsinf`, `vvcosf`, `vvexpf`, `vvlogf`, `vvsin`, `vvcos`).
pub extern "C" fn vforce_sinf(out: *mut f32, inp: *const f32, n: *const i32) {
    if out.is_null() || inp.is_null() || n.is_null() { return; }
    let count = unsafe { (*n).max(0) as usize };
    for i in 0..count { unsafe { *out.add(i) = (*inp.add(i)).sin(); } }
}
pub extern "C" fn vforce_cosf(out: *mut f32, inp: *const f32, n: *const i32) {
    if out.is_null() || inp.is_null() || n.is_null() { return; }
    let count = unsafe { (*n).max(0) as usize };
    for i in 0..count { unsafe { *out.add(i) = (*inp.add(i)).cos(); } }
}
pub extern "C" fn vforce_expf(out: *mut f32, inp: *const f32, n: *const i32) {
    if out.is_null() || inp.is_null() || n.is_null() { return; }
    let count = unsafe { (*n).max(0) as usize };
    for i in 0..count { unsafe { *out.add(i) = (*inp.add(i)).exp(); } }
}
pub extern "C" fn vforce_logf(out: *mut f32, inp: *const f32, n: *const i32) {
    if out.is_null() || inp.is_null() || n.is_null() { return; }
    let count = unsafe { (*n).max(0) as usize };
    for i in 0..count { unsafe { *out.add(i) = (*inp.add(i)).ln(); } }
}
pub extern "C" fn vforce_sin(out: *mut f64, inp: *const f64, n: *const i32) {
    if out.is_null() || inp.is_null() || n.is_null() { return; }
    let count = unsafe { (*n).max(0) as usize };
    for i in 0..count { unsafe { *out.add(i) = (*inp.add(i)).sin(); } }
}
pub extern "C" fn vforce_cos(out: *mut f64, inp: *const f64, n: *const i32) {
    if out.is_null() || inp.is_null() || n.is_null() { return; }
    let count = unsafe { (*n).max(0) as usize };
    for i in 0..count { unsafe { *out.add(i) = (*inp.add(i)).cos(); } }
}

#[repr(C)]
pub struct VImageBuffer {
    pub data: *mut u8,
    pub height: usize,
    pub width: usize,
    pub row_bytes: usize,
}

/// Real `vImageHorizontalReflect_ARGB8888`.
pub extern "C" fn vimage_horizontal_reflect_argb8888(
    src: *const VImageBuffer,
    dst: *const VImageBuffer,
    _flags: u32,
) -> isize {
    if src.is_null() || dst.is_null() {
        return -21776; // kvImageNullPointerArgument
    }
    let (s, d) = unsafe { (&*src, &*dst) };
    if s.data.is_null() || d.data.is_null() {
        return -21776;
    }
    let h = s.height.min(d.height);
    let w = s.width.min(d.width);
    for y in 0..h {
        let srow = unsafe { s.data.add(y * s.row_bytes) };
        let drow = unsafe { d.data.add(y * d.row_bytes) };
        for x in 0..w {
            let sx = w - 1 - x;
            unsafe {
                core::ptr::copy_nonoverlapping(srow.add(sx * 4), drow.add(x * 4), 4);
            }
        }
    }
    0 // kvImageNoError
}

/// Real `vImageVerticalReflect_ARGB8888`.
pub extern "C" fn vimage_vertical_reflect_argb8888(
    src: *const VImageBuffer,
    dst: *const VImageBuffer,
    _flags: u32,
) -> isize {
    if src.is_null() || dst.is_null() {
        return -21776;
    }
    let (s, d) = unsafe { (&*src, &*dst) };
    if s.data.is_null() || d.data.is_null() {
        return -21776;
    }
    let h = s.height.min(d.height);
    let row_len = s.width.min(d.width) * 4;
    for y in 0..h {
        let srow = unsafe { s.data.add((h - 1 - y) * s.row_bytes) };
        let drow = unsafe { d.data.add(y * d.row_bytes) };
        unsafe { core::ptr::copy_nonoverlapping(srow, drow, row_len) };
    }
    0
}

// `_cblas_dgemm` and `_dgesv_` are canonically implemented & registered by `host_bridges`.
pub use crate::host_bridges::{darwin_cblas_dgemm as cblas_dgemm, darwin_dgesv as lapack_dgesv};

/// Vector absolute value: `c[k*ic] = |a[k*ia]|`.
pub extern "C" fn vdsp_vabs(a: *const f32, ia: isize, c: *mut f32, ic: isize, n: usize) {
    if n == 0 || a.is_null() || c.is_null() {
        return;
    }
    for k in 0..n {
        let ki = k as isize;
        unsafe { *c.offset(ki * ic) = (*a.offset(ki * ia)).abs() };
    }
}

/// Double-precision vector clear: `c[k*ic] = 0.0`.
pub extern "C" fn vdsp_vclr_d(c: *mut f64, ic: isize, n: usize) {
    if n == 0 || c.is_null() {
        return;
    }
    for k in 0..n {
        unsafe { *c.offset(k as isize * ic) = 0.0 };
    }
}

/// Vector divide (Apple argument order): `c[k*ic] = a[k*ia] / b[k*ib]`.
pub extern "C" fn vdsp_vdiv(
    b: *const f32,
    ib: isize,
    a: *const f32,
    ia: isize,
    c: *mut f32,
    ic: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || b.is_null() || c.is_null() {
        return;
    }
    for k in 0..n {
        let ki = k as isize;
        unsafe { *c.offset(ki * ic) = *a.offset(ki * ia) / *b.offset(ki * ib) };
    }
}

/// Vector multiply and add: `d[k*id] = a[k*ia] * b[k*ib] + c[k*ic]`.
pub extern "C" fn vdsp_vma(
    a: *const f32,
    ia: isize,
    b: *const f32,
    ib: isize,
    c: *const f32,
    ic: isize,
    d: *mut f32,
    id: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || b.is_null() || c.is_null() || d.is_null() {
        return;
    }
    for k in 0..n {
        let ki = k as isize;
        unsafe {
            *d.offset(ki * id) = *a.offset(ki * ia) * *b.offset(ki * ib) + *c.offset(ki * ic);
        }
    }
}

/// Vector elementwise maximum: `c[k*ic] = max(a[k*ia], b[k*ib])`.
pub extern "C" fn vdsp_vmax(
    a: *const f32,
    ia: isize,
    b: *const f32,
    ib: isize,
    c: *mut f32,
    ic: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || b.is_null() || c.is_null() {
        return;
    }
    for k in 0..n {
        let ki = k as isize;
        unsafe { *c.offset(ki * ic) = (*a.offset(ki * ia)).max(*b.offset(ki * ib)) };
    }
}

/// Vector mean: `*c = sum_k a[k*ia] / n`.
pub extern "C" fn vdsp_meanv(a: *const f32, ia: isize, c: *mut f32, n: usize) {
    if c.is_null() {
        return;
    }
    if n == 0 || a.is_null() {
        unsafe { *c = 0.0 };
        return;
    }
    let mut sum = 0.0f64;
    for k in 0..n {
        sum += unsafe { *a.offset(k as isize * ia) } as f64;
    }
    unsafe { *c = (sum / (n as f64)) as f32 };
}

/// Vector maximum value and index (index returned in strided element units `best_k * ia`).
pub extern "C" fn vdsp_maxvi(
    a: *const f32,
    ia: isize,
    c: *mut f32,
    i_out: *mut usize,
    n: usize,
) {
    if n == 0 || a.is_null() {
        return;
    }
    let mut best = unsafe { *a };
    let mut best_k = 0usize;
    for k in 1..n {
        let v = unsafe { *a.offset(k as isize * ia) };
        if v > best {
            best = v;
            best_k = k;
        }
    }
    if !c.is_null() {
        unsafe { *c = best };
    }
    if !i_out.is_null() {
        unsafe { *i_out = (best_k as isize * ia) as usize };
    }
}

/// Vector minimum value and index (index returned in strided element units `best_k * ia`).
pub extern "C" fn vdsp_minvi(
    a: *const f32,
    ia: isize,
    c: *mut f32,
    i_out: *mut usize,
    n: usize,
) {
    if n == 0 || a.is_null() {
        return;
    }
    let mut best = unsafe { *a };
    let mut best_k = 0usize;
    for k in 1..n {
        let v = unsafe { *a.offset(k as isize * ia) };
        if v < best {
            best = v;
            best_k = k;
        }
    }
    if !c.is_null() {
        unsafe { *c = best };
    }
    if !i_out.is_null() {
        unsafe { *i_out = (best_k as isize * ia) as usize };
    }
}

/// Complex vector magnitude: `c[k*ic] = hypot(a.realp[k*ia], a.imagp[k*ia])`.
pub extern "C" fn vdsp_zvabs(
    a: *const DSPSplitComplex,
    ia: isize,
    c: *mut f32,
    ic: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || c.is_null() {
        return;
    }
    let a_ref = unsafe { &*a };
    if a_ref.realp.is_null() || a_ref.imagp.is_null() {
        return;
    }
    for k in 0..n {
        let ki = k as isize;
        unsafe {
            let re = *a_ref.realp.offset(ki * ia);
            let im = *a_ref.imagp.offset(ki * ia);
            *c.offset(ki * ic) = re.hypot(im);
        }
    }
}

/// Complex vector phase: `c[k*ic] = atan2(a.imagp[k*ia], a.realp[k*ia])`.
pub extern "C" fn vdsp_zvphas(
    a: *const DSPSplitComplex,
    ia: isize,
    c: *mut f32,
    ic: isize,
    n: usize,
) {
    if n == 0 || a.is_null() || c.is_null() {
        return;
    }
    let a_ref = unsafe { &*a };
    if a_ref.realp.is_null() || a_ref.imagp.is_null() {
        return;
    }
    for k in 0..n {
        let ki = k as isize;
        unsafe {
            let re = *a_ref.realp.offset(ki * ia);
            let im = *a_ref.imagp.offset(ki * ia);
            *c.offset(ki * ic) = im.atan2(re);
        }
    }
}

/// Out-of-place 1D complex FFT matching Apple `vDSP_fft_zop` (unscaled; roundtrip scales by `N`).
pub extern "C" fn vdsp_fft_zop(
    _setup: *const c_void,
    a: *const DSPSplitComplex,
    ia: isize,
    c: *const DSPSplitComplex,
    ic: isize,
    log2n: usize,
    direction: i32,
) {
    if a.is_null() || c.is_null() {
        return;
    }
    let Some(n) = 1usize.checked_shl(log2n as u32) else {
        return;
    };
    let (a_ref, c_ref) = unsafe { (&*a, &*c) };
    if a_ref.realp.is_null()
        || a_ref.imagp.is_null()
        || c_ref.realp.is_null()
        || c_ref.imagp.is_null()
    {
        return;
    }
    let inverse = match direction {
        FFT_FORWARD => false,
        FFT_INVERSE => true,
        _ => return,
    };
    let mut buf = vec![(0.0f64, 0.0f64); n];
    for k in 0..n {
        let ki = k as isize * ia;
        unsafe {
            buf[k] = (*a_ref.realp.offset(ki) as f64, *a_ref.imagp.offset(ki) as f64);
        }
    }
    if n > 1 {
        fft_complex(&mut buf, inverse);
    }
    for k in 0..n {
        let ki = k as isize * ic;
        unsafe {
            *c_ref.realp.offset(ki) = buf[k].0 as f32;
            *c_ref.imagp.offset(ki) = buf[k].1 as f32;
        }
    }
}

/// vForce elementwise square root: `z[k] = sqrt(x[k])`.
pub extern "C" fn vforce_sqrtf(z: *mut f32, x: *const f32, n: *const c_int) {
    if z.is_null() || x.is_null() || n.is_null() {
        return;
    }
    let count = unsafe { *n };
    if count <= 0 {
        return;
    }
    for k in 0..(count as usize) {
        unsafe { *z.add(k) = (*x.add(k)).sqrt() };
    }
}

/// vForce simultaneous sine/cosine: `(z_sin[k], z_cos[k]) = sin_cos(x[k])`.
pub extern "C" fn vforce_sincosf(
    z_sin: *mut f32,
    z_cos: *mut f32,
    x: *const f32,
    n: *const c_int,
) {
    if z_sin.is_null() || z_cos.is_null() || x.is_null() || n.is_null() {
        return;
    }
    let count = unsafe { *n };
    if count <= 0 {
        return;
    }
    for k in 0..(count as usize) {
        let (s, c) = unsafe { (*x.add(k)).sin_cos() };
        unsafe {
            *z_sin.add(k) = s;
            *z_cos.add(k) = c;
        }
    }
}

/// Register all Accelerate/vDSP symbols into the dyld symbol table.
pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    reg!("_vDSP_vadd", vdsp_vadd);
    reg!("_vDSP_vaddD", vdsp_vadd_d);
    reg!("_vDSP_dotpr", vdsp_dotpr);
    reg!("_vDSP_dotprD", vdsp_dotpr_d);
    reg!("_vDSP_sve", vdsp_sve);
    reg!("_vDSP_sveD", vdsp_sve_d);
    reg!("_vvsinf", vforce_sinf);
    reg!("_vvcosf", vforce_cosf);
    reg!("_vvexpf", vforce_expf);
    reg!("_vvlogf", vforce_logf);
    reg!("_vvsin", vforce_sin);
    reg!("_vvcos", vforce_cos);
    reg!("_vImageHorizontalReflect_ARGB8888", vimage_horizontal_reflect_argb8888);
    reg!("_vImageVerticalReflect_ARGB8888", vimage_vertical_reflect_argb8888);
    reg!("_vDSP_vsub", vdsp_vsub);
    reg!("_vDSP_vmul", vdsp_vmul);
    reg!("_vDSP_vsmul", vdsp_vsmul);
    reg!("_vDSP_vsadd", vdsp_vsadd);
    reg!("_vDSP_vsma", vdsp_vsma);
    reg!("_vDSP_vclip", vdsp_vclip);
    reg!("_vDSP_svesq", vdsp_svesq);
    reg!("_vDSP_maxmgv", vdsp_maxmgv);
    reg!("_vDSP_conv", vdsp_conv);
    reg!("_vDSP_deq22D", vdsp_deq22_d);
    reg!("_vDSP_ctoz", vdsp_ctoz);
    reg!("_vDSP_ztoc", vdsp_ztoc);
    reg!("_vDSP_zvmul", vdsp_zvmul);
    reg!("_vDSP_create_fftsetup", vdsp_create_fftsetup);
    reg!("_vDSP_destroy_fftsetup", vdsp_destroy_fftsetup);
    reg!("_vDSP_fft_zrip", vdsp_fft_zrip);
    reg!("_vDSP_create_fftsetupD", vdsp_create_fftsetup);
    reg!("_vDSP_destroy_fftsetupD", vdsp_destroy_fftsetup);
    reg!("_vDSP_fft_zripD", vdsp_fft_zrip_d);
    reg!("_vDSP_vclr", vdsp_vclr);
    reg!("_vDSP_maxv", vdsp_maxv);
    reg!("_vDSP_rmsqv", vdsp_rmsqv);
    reg!("_vDSP_vramp", vdsp_vramp);
    reg!("_vDSP_vmaxmg", vdsp_vmaxmg);
    reg!("_vDSP_vmmsb", vdsp_vmmsb);
    reg!("_vDSP_vlint", vdsp_vlint);
    reg!("_vDSP_vabs", vdsp_vabs);
    reg!("_vDSP_vclrD", vdsp_vclr_d);
    reg!("_vDSP_vdiv", vdsp_vdiv);
    reg!("_vDSP_vma", vdsp_vma);
    reg!("_vDSP_vmax", vdsp_vmax);
    reg!("_vDSP_meanv", vdsp_meanv);
    reg!("_vDSP_maxvi", vdsp_maxvi);
    reg!("_vDSP_minvi", vdsp_minvi);
    reg!("_vDSP_zvabs", vdsp_zvabs);
    reg!("_vDSP_zvphas", vdsp_zvphas);
    reg!("_vDSP_fft_zop", vdsp_fft_zop);
    reg!("_vvsqrtf", vforce_sqrtf);
    reg!("_vvsincosf", vforce_sincosf);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_symbols_contains_all_17_entries() {
        let mut syms = HashMap::new();
        register_symbols(&mut syms);
        let expected = [
            "_vDSP_vadd",
            "_vDSP_vsub",
            "_vDSP_vmul",
            "_vDSP_vsmul",
            "_vDSP_vsadd",
            "_vDSP_vsma",
            "_vDSP_vclip",
            "_vDSP_svesq",
            "_vDSP_maxmgv",
            "_vDSP_conv",
            "_vDSP_deq22D",
            "_vDSP_ctoz",
            "_vDSP_ztoc",
            "_vDSP_zvmul",
            "_vDSP_create_fftsetup",
            "_vDSP_destroy_fftsetup",
            "_vDSP_fft_zrip",
        ];
        assert!(syms.len() >= expected.len());
        for name in expected {
            assert!(syms.get(name).copied().unwrap_or(0) != 0, "missing {name}");
        }
    }

    #[test]
    fn vsub_computes_second_minus_first() {
        let b = [1.0f32, 2.0, 3.0, 4.0];
        let a = [10.0f32, 20.0, 30.0, 40.0];
        let mut c = [0.0f32; 4];
        vdsp_vsub(b.as_ptr(), 1, a.as_ptr(), 1, c.as_mut_ptr(), 1, 4);
        assert_eq!(c, [9.0, 18.0, 27.0, 36.0]);
    }

    #[test]
    fn conv_supports_negative_filter_stride() {
        // Signal [1, 2, 3, 4, 5], filter [10, 20] reversed via negative stride
        let a = [1.0f32, 2.0, 3.0, 4.0, 5.0];
        let f = [10.0f32, 20.0];
        let mut c = [0.0f32; 4];
        unsafe {
            vdsp_conv(
                a.as_ptr(),
                1,
                f.as_ptr().add(1),
                -1,
                c.as_mut_ptr(),
                1,
                4,
                2,
            );
        }
        // c[i] = a[i]*20 + a[i+1]*10
        assert_eq!(c, [40.0, 70.0, 100.0, 130.0]);
    }

    #[test]
    fn deq22d_biquad_recurrence() {
        let a = [0.0f64, 0.0, 1.0, 2.0, 3.0];
        let b = [0.5f64, 0.25, 0.125, -0.5, 0.25];
        let mut c = [1.0f64, 2.0, 0.0, 0.0, 0.0];
        vdsp_deq22_d(a.as_ptr(), 1, b.as_ptr(), c.as_mut_ptr(), 1, 3);
        // k=2: 1*0.5 + 0*0.25 + 0*0.125 - 2*(-0.5) - 1*0.25 = 0.5 + 1.0 - 0.25 = 1.25
        // k=3: 2*0.5 + 1*0.25 + 0*0.125 - 1.25*(-0.5) - 2*0.25 = 1.0 + 0.25 + 0.625 - 0.5 = 1.375
        // k=4: 3*0.5 + 2*0.25 + 1*0.125 - 1.375*(-0.5) - 1.25*0.25 = 1.5 + 0.5 + 0.125 + 0.6875 - 0.3125 = 2.5
        assert!((c[2] - 1.25).abs() < 1e-12);
        assert!((c[3] - 1.375).abs() < 1e-12);
        assert!((c[4] - 2.5).abs() < 1e-12);
    }

    #[test]
    fn ctoz_ztoc_and_zvmul_roundtrip() {
        let interleaved_a = [1.0f32, 2.0, 3.0, -4.0, 5.0, 6.0];
        let interleaved_b = [-2.0f32, 1.0, 0.5, 2.0, 1.0, -1.0];
        let mut ra = [0.0f32; 3];
        let mut ia = [0.0f32; 3];
        let mut rb = [0.0f32; 3];
        let mut ib = [0.0f32; 3];
        let mut rc = [0.0f32; 3];
        let mut ic = [0.0f32; 3];

        let za = DSPSplitComplex {
            realp: ra.as_mut_ptr(),
            imagp: ia.as_mut_ptr(),
        };
        let zb = DSPSplitComplex {
            realp: rb.as_mut_ptr(),
            imagp: ib.as_mut_ptr(),
        };
        let zc = DSPSplitComplex {
            realp: rc.as_mut_ptr(),
            imagp: ic.as_mut_ptr(),
        };

        vdsp_ctoz(interleaved_a.as_ptr(), 2, &raw const za, 1, 3);
        vdsp_ctoz(interleaved_b.as_ptr(), 2, &raw const zb, 1, 3);
        assert_eq!(ra, [1.0, 3.0, 5.0]);
        assert_eq!(ia, [2.0, -4.0, 6.0]);

        let mut out_interleaved = [0.0f32; 6];
        vdsp_ztoc(&raw const za, 1, out_interleaved.as_mut_ptr(), 2, 3);
        assert_eq!(out_interleaved, interleaved_a);

        // Non-conjugated multiply: (1+2i)*(-2+1i) = -4 - 3i
        vdsp_zvmul(&raw const za, 1, &raw const zb, 1, &raw const zc, 1, 3, 1);
        assert_eq!(rc[0], -4.0);
        assert_eq!(ic[0], -3.0);

        // Conjugated a multiply: (1-2i)*(-2+1i) = (-2 + 2) + (1 + 4)i = 0 + 5i
        vdsp_zvmul(&raw const za, 1, &raw const zb, 1, &raw const zc, 1, 3, -1);
        assert_eq!(rc[0], 0.0);
        assert_eq!(ic[0], 5.0);
    }

    #[test]
    fn fft_zrip_forward_inverse_roundtrip_scales_by_2n() {
        let log2n = 4usize; // N = 16
        let n = 1usize << log2n;
        let half = n / 2;
        let input: Vec<f32> = (0..n).map(|i| ((i as f32) * 0.37).sin() + 0.25 * (i as f32)).collect();

        let mut re = vec![0.0f32; half];
        let mut im = vec![0.0f32; half];
        let split = DSPSplitComplex {
            realp: re.as_mut_ptr(),
            imagp: im.as_mut_ptr(),
        };

        vdsp_ctoz(input.as_ptr(), 2, &raw const split, 1, half);
        let setup = vdsp_create_fftsetup(log2n, 2);
        assert!(!setup.is_null());

        vdsp_fft_zrip(setup, &raw const split, 1, log2n, FFT_FORWARD);
        vdsp_fft_zrip(setup, &raw const split, 1, log2n, FFT_INVERSE);
        vdsp_destroy_fftsetup(setup);

        let mut output = vec![0.0f32; n];
        vdsp_ztoc(&raw const split, 1, output.as_mut_ptr(), 2, half);

        let scale = (2 * n) as f32;
        for i in 0..n {
            let expected = scale * input[i];
            assert!(
                (output[i] - expected).abs() < 1e-3,
                "idx {i}: got {}, expected {expected}",
                output[i]
            );
        }
    }

    #[test]
    fn arena_vdsp_and_vforce_ops() {
        let mut out = [0.0f32; 4];
        vdsp_vabs([-1.0f32, 2.0, -3.5, 0.0].as_ptr(), 1, out.as_mut_ptr(), 1, 4);
        assert_eq!(out, [1.0, 2.0, 3.5, 0.0]);

        let mut d = [1.0f64, 2.0, 3.0];
        vdsp_vclr_d(d.as_mut_ptr(), 1, 3);
        assert_eq!(d, [0.0, 0.0, 0.0]);

        // Apple vDSP_vdiv(B, IB, A, IA, C, IC, N) => C = A / B
        let b = [2.0f32, 4.0, 5.0, 10.0];
        let a = [10.0f32, 20.0, 25.0, 30.0];
        vdsp_vdiv(b.as_ptr(), 1, a.as_ptr(), 1, out.as_mut_ptr(), 1, 4);
        assert_eq!(out, [5.0, 5.0, 5.0, 3.0]);

        let c_add = [1.0f32, -1.0, 2.0, 0.0];
        vdsp_vma(a.as_ptr(), 1, b.as_ptr(), 1, c_add.as_ptr(), 1, out.as_mut_ptr(), 1, 4);
        assert_eq!(out, [21.0, 79.0, 127.0, 300.0]);

        vdsp_vmax(a.as_ptr(), 1, [15.0f32, 10.0, 30.0, 30.0].as_ptr(), 1, out.as_mut_ptr(), 1, 4);
        assert_eq!(out, [15.0, 20.0, 30.0, 30.0]);

        let mut mean = 0.0f32;
        vdsp_meanv([1.0f32, 3.0, 5.0, 7.0].as_ptr(), 1, &raw mut mean, 4);
        assert_eq!(mean, 4.0);

        let vals = [2.0f32, 9.0, -4.0, 5.0];
        let mut extremum = 0.0f32;
        let mut idx = 99usize;
        vdsp_maxvi(vals.as_ptr(), 1, &raw mut extremum, &raw mut idx, 4);
        assert_eq!((extremum, idx), (9.0, 1));
        vdsp_minvi(vals.as_ptr(), 1, &raw mut extremum, &raw mut idx, 4);
        assert_eq!((extremum, idx), (-4.0, 2));

        let mut re = [3.0f32, 0.0];
        let mut im = [4.0f32, 2.0];
        let sc = DSPSplitComplex { realp: re.as_mut_ptr(), imagp: im.as_mut_ptr() };
        let mut mag = [0.0f32; 2];
        let mut ph = [0.0f32; 2];
        vdsp_zvabs(&raw const sc, 1, mag.as_mut_ptr(), 1, 2);
        vdsp_zvphas(&raw const sc, 1, ph.as_mut_ptr(), 1, 2);
        assert!((mag[0] - 5.0).abs() < 1e-5 && (mag[1] - 2.0).abs() < 1e-5);
        assert!((ph[1] - std::f32::consts::FRAC_PI_2).abs() < 1e-5);

        // vDSP_fft_zop roundtrip scales by N
        let log2n = 3usize;
        let n = 1usize << log2n;
        let mut in_r: Vec<f32> = (0..n).map(|k| k as f32 * 0.5).collect();
        let mut in_i: Vec<f32> = (0..n).map(|k| -((k % 3) as f32)).collect();
        let mut mid_r = vec![0.0f32; n];
        let mut mid_i = vec![0.0f32; n];
        let mut rt_r = vec![0.0f32; n];
        let mut rt_i = vec![0.0f32; n];
        let z_in = DSPSplitComplex { realp: in_r.as_mut_ptr(), imagp: in_i.as_mut_ptr() };
        let z_mid = DSPSplitComplex { realp: mid_r.as_mut_ptr(), imagp: mid_i.as_mut_ptr() };
        let z_rt = DSPSplitComplex { realp: rt_r.as_mut_ptr(), imagp: rt_i.as_mut_ptr() };
        let setup = vdsp_create_fftsetup(log2n, 2);
        vdsp_fft_zop(setup, &raw const z_in, 1, &raw const z_mid, 1, log2n, FFT_FORWARD);
        vdsp_fft_zop(setup, &raw const z_mid, 1, &raw const z_rt, 1, log2n, FFT_INVERSE);
        vdsp_destroy_fftsetup(setup);
        for k in 0..n {
            assert!((rt_r[k] - in_r[k] * n as f32).abs() < 1e-3);
            assert!((rt_i[k] - in_i[k] * n as f32).abs() < 1e-3);
        }

        let cnt: c_int = 3;
        let mut sq = [0.0f32; 3];
        vforce_sqrtf(sq.as_mut_ptr(), [4.0f32, 9.0, 16.0].as_ptr(), &raw const cnt);
        assert_eq!(sq, [2.0, 3.0, 4.0]);

        let mut s_out = [0.0f32; 3];
        let mut c_out = [0.0f32; 3];
        let xs = [0.0f32, std::f32::consts::FRAC_PI_2, std::f32::consts::PI];
        vforce_sincosf(s_out.as_mut_ptr(), c_out.as_mut_ptr(), xs.as_ptr(), &raw const cnt);
        assert!((s_out[1] - 1.0).abs() < 1e-5 && c_out[1].abs() < 1e-5);
        assert!(s_out[2].abs() < 1e-5 && (c_out[2] + 1.0).abs() < 1e-5);
    }
}
