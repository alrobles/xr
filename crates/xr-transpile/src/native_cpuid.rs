//! Portable `#![no_std]` CRAN `cpuid` SIMD multi-versioning (`AVX2+FMA` / `SSE2` / `NEON`).

use crate::native_lower::{NativeKernelSpec, ParamKind};

const KERNEL_PREAMBLE: &str = r#"#![no_std]
#![allow(non_snake_case, unused_variables, unused_mut)]

use core::sync::atomic::{AtomicU8, Ordering};

static XR_SIMD_TIER: AtomicU8 = AtomicU8::new(0);

#[cfg(not(test))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    #[cfg(any(target_arch = "x86_64", target_arch = "x86"))]
    unsafe { core::arch::asm!("ud2", options(noreturn, nostack)); }
    #[cfg(target_arch = "aarch64")]
    unsafe { core::arch::asm!("brk #0x1", options(noreturn, nostack)); }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64")))]
    loop { core::hint::spin_loop(); }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_eh_personality() {}

#[unsafe(no_mangle)]
pub extern "C" fn xr_native_backend_id() -> i32 { 1 }

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "xsave")]
unsafe fn xr_read_xcr0() -> u64 {
    unsafe { core::arch::x86_64::_xgetbv(0) }
}

#[cfg(target_arch = "x86_64")]
fn xr_detect_avx2_fma() -> bool {
    unsafe {
        let c0 = core::arch::x86_64::__cpuid(0);
        if c0.eax < 7 {
            return false;
        }
        let c1 = core::arch::x86_64::__cpuid(1);
        let has_osxsave = (c1.ecx & (1 << 27)) != 0;
        let has_avx = (c1.ecx & (1 << 28)) != 0;
        let has_fma = (c1.ecx & (1 << 12)) != 0;
        if !(has_osxsave && has_avx && has_fma) {
            return false;
        }
        if (xr_read_xcr0() & 0b110) != 0b110 {
            return false;
        }
        let c7 = core::arch::x86_64::__cpuid_count(7, 0);
        (c7.ebx & (1 << 5)) != 0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_native_init_dispatch() -> i32 {
    #[cfg(target_arch = "x86_64")]
    let tier: u8 = if xr_detect_avx2_fma() { 2 } else { 1 };
    #[cfg(not(target_arch = "x86_64"))]
    let tier: u8 = 1;
    XR_SIMD_TIER.store(tier, Ordering::Relaxed);
    tier as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_native_simd_tier() -> i32 {
    let cur = XR_SIMD_TIER.load(Ordering::Relaxed);
    if cur == 0 {
        return xr_native_init_dispatch();
    }
    cur as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn xr_native_select_simd_tier(requested: i32) -> i32 {
    if requested <= 0 {
        return xr_native_init_dispatch();
    }
    let tier: u8 = if requested >= 2 {
        #[cfg(target_arch = "x86_64")]
        {
            if xr_detect_avx2_fma() { 2 } else { 1 }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            1
        }
    } else {
        1
    };
    XR_SIMD_TIER.store(tier, Ordering::Relaxed);
    tier as i32
}

#[inline(always)]
#[allow(dead_code)]
fn xr_twosum_add(s: &mut f64, c: &mut f64, v: f64) {
    let s0 = *s;
    let t = core::hint::black_box(s0 + v);
    let v_eff = core::hint::black_box(t - s0);
    let s_rec = core::hint::black_box(t - v_eff);
    *c += (s0 - s_rec) + (v - v_eff);
    *s = t;
}

unsafe extern "C" {
    fn exp(x: f64) -> f64;
    fn expm1(x: f64) -> f64;
    fn log(x: f64) -> f64;
    fn log1p(x: f64) -> f64;
    fn lgamma(x: f64) -> f64;
    fn sqrt(x: f64) -> f64;
    fn fabs(x: f64) -> f64;
    fn sin(x: f64) -> f64;
    fn cos(x: f64) -> f64;
    fn tanh(x: f64) -> f64;
    fn atan2(y: f64, x: f64) -> f64;
    fn hypot(x: f64, y: f64) -> f64;
    fn pow(x: f64, y: f64) -> f64;
}

"#;

pub(crate) fn render_rust_kernels_multiversion(kernels: &[NativeKernelSpec]) -> String {
    let mut out = String::from(KERNEL_PREAMBLE);
    for k in kernels {
        let mut c_params = Vec::new();
        let mut fwd_args = Vec::new();
        let mut slice_binds = String::new();
        for ((p, _), kind) in k.params.iter().zip(k.param_kinds.iter()) {
            match kind {
                ParamKind::RealVec => {
                    c_params.push(format!("{p}_ptr: *const f64, {p}_len: usize"));
                    fwd_args.push(format!("{p}_ptr, {p}_len"));
                    slice_binds.push_str(&format!(
                        "    let {p}_in: &[f64] = unsafe {{ core::slice::from_raw_parts({p}_ptr, {p}_len) }};\n"
                    ));
                }
                ParamKind::IntVec => {
                    c_params.push(format!("{p}_ptr: *const i32, {p}_len: usize"));
                    fwd_args.push(format!("{p}_ptr, {p}_len"));
                    slice_binds.push_str(&format!(
                        "    let {p}_in: &[i32] = unsafe {{ core::slice::from_raw_parts({p}_ptr, {p}_len) }};\n"
                    ));
                }
                ParamKind::RealMat => {
                    c_params.push(format!(
                        "{p}_ptr: *const f64, {p}_nrow: usize, {p}_ncol: usize"
                    ));
                    fwd_args.push(format!("{p}_ptr, {p}_nrow, {p}_ncol"));
                    slice_binds.push_str(&format!(
                        "    let {p}_len: usize = {p}_nrow * {p}_ncol;\n    let {p}_in: &[f64] = unsafe {{ core::slice::from_raw_parts({p}_ptr, {p}_len) }};\n"
                    ));
                }
                ParamKind::Scalar => {
                    c_params.push(format!("{p}: f64"));
                    fwd_args.push(p.clone());
                }
            }
        }
        c_params.push("out_ptr: *mut f64, out_len: usize".to_string());
        fwd_args.push("out_ptr, out_len".to_string());
        let params_s = c_params.join(", ");
        let fwd_s = fwd_args.join(", ");

        for (sym_suffix, body) in [("", &k.rs_body), ("_unchk", &k.rs_unchk_body)] {
            let sym = format!("{}{sym_suffix}", k.fn_name);
            out.push_str(&format!(
                r#"#[inline(always)]
unsafe fn xr_kbody_{sym}({params_s}) -> i32 {{
    if out_len > 0 && out_ptr.is_null() {{ return -1; }}
{slice_binds}    let out_out: &mut [f64] = if out_len == 0 {{ &mut [] }} else {{ unsafe {{ core::slice::from_raw_parts_mut(out_ptr, out_len) }} }};
{body}    0
}}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn xr_kavx2_{sym}({params_s}) -> i32 {{
    unsafe {{ xr_kbody_{sym}({fwd_s}) }}
}}

#[inline(never)]
unsafe fn xr_kbase_{sym}({params_s}) -> i32 {{
    unsafe {{ xr_kbody_{sym}({fwd_s}) }}
}}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn xr_native_{sym}({params_s}) -> i32 {{
    let mut tier = XR_SIMD_TIER.load(Ordering::Relaxed);
    if tier == 0 {{
        tier = xr_native_init_dispatch() as u8;
    }}
    #[cfg(target_arch = "x86_64")]
    if tier == 2 {{
        return unsafe {{ xr_kavx2_{sym}({fwd_s}) }};
    }}
    unsafe {{ xr_kbase_{sym}({fwd_s}) }}
}}

"#
            ));
        }
    }
    out
}
