//! Code emitters for `@native -> XPtr` (`#![no_std]` Rust, `gctorture`-safe C shim, C99 fallback, Makevars, and R wrapper).

use crate::native_lower::NativeKernelSpec;

pub(crate) fn render_r_wrapper(k: &NativeKernelSpec) -> String {
    let pnames: Vec<&str> = k.params.iter().map(|(n, _)| n.as_str()).collect();
    let sig_plain = pnames.join(", ");
    let sig_with_xptr = if pnames.is_empty() {
        ".xptr = NULL".to_string()
    } else {
        format!("{sig_plain}, .xptr = NULL")
    };
    let call_args = if pnames.is_empty() {
        ".xptr".to_string()
    } else {
        format!(".xptr, {sig_plain}")
    };
    let name = &k.fn_name;
    format!(
        r#".xr_fallback_{name} <- function({sig_plain}) {{
{body}}}
{name}_make_xptr <- function() .Call("C_xr_native_{name}_xptr")
{name} <- function({sig_with_xptr}) {{
  if (is.null(.xptr) && is.loaded("C_xr_native_{name}_xptr")) {{
    .xptr <- .Call("C_xr_native_{name}_xptr")
  }}
  if (!is.null(.xptr) && is.loaded("C_xr_native_{name}_invoke")) {{
    return(.Call("C_xr_native_{name}_invoke", {call_args}))
  }}
  .xr_fallback_{name}({sig_plain})
}}"#,
        body = k.r_fallback_body
    )
}

pub(crate) fn render_rust_kernels(kernels: &[NativeKernelSpec]) -> String {
    let mut out = String::from(
        "#![no_std]\n#![allow(non_snake_case, unused_variables, unused_mut)]\n\n#[cfg(not(test))]\n#[panic_handler]\nfn panic(_info: &core::panic::PanicInfo) -> ! {\n    #[cfg(any(target_arch = \"x86_64\", target_arch = \"x86\"))]\n    unsafe { core::arch::asm!(\"ud2\", options(noreturn, nostack)); }\n    #[cfg(target_arch = \"aarch64\")]\n    unsafe { core::arch::asm!(\"brk #0x1\", options(noreturn, nostack)); }\n    #[cfg(not(any(target_arch = \"x86_64\", target_arch = \"x86\", target_arch = \"aarch64\")))]\n    loop { core::hint::spin_loop(); }\n}\n\n#[unsafe(no_mangle)]\npub extern \"C\" fn rust_eh_personality() {}\n\n#[unsafe(no_mangle)]\npub extern \"C\" fn xr_native_backend_id() -> i32 { 1 }\n\nunsafe extern \"C\" {\n    fn exp(x: f64) -> f64;\n    fn log(x: f64) -> f64;\n    fn log1p(x: f64) -> f64;\n    fn sqrt(x: f64) -> f64;\n    fn fabs(x: f64) -> f64;\n    fn sin(x: f64) -> f64;\n    fn cos(x: f64) -> f64;\n    fn tanh(x: f64) -> f64;\n    fn pow(x: f64, y: f64) -> f64;\n}\n\n",
    );
    for k in kernels {
        let mut c_params = Vec::new();
        let mut slice_binds = String::new();
        for (p, is_v) in &k.params {
            if *is_v {
                c_params.push(format!("{p}_ptr: *const f64, {p}_len: usize"));
                slice_binds.push_str(&format!(
                    "    let {p}_in: &[f64] = unsafe {{ core::slice::from_raw_parts({p}_ptr, {p}_len) }};\n"
                ));
            } else {
                c_params.push(format!("{p}: f64"));
            }
        }
        c_params.push("out_ptr: *mut f64, out_len: usize".to_string());
        out.push_str(&format!(
            "#[unsafe(no_mangle)]\npub unsafe extern \"C\" fn xr_native_{name}({params}) -> i32 {{\n    if out_ptr.is_null() || out_len == 0 {{ return -1; }}\n{slices}    let out_out: &mut [f64] = unsafe {{ core::slice::from_raw_parts_mut(out_ptr, out_len) }};\n{body}    0\n}}\n\n",
            name = k.fn_name,
            params = c_params.join(", "),
            slices = slice_binds,
            body = k.rs_body,
        ));
    }
    out
}

pub(crate) fn render_c_shim(kernels: &[NativeKernelSpec]) -> String {
    let mut out = String::from(
        "#include <R.h>\n#include <Rinternals.h>\n#include <R_ext/Rdynload.h>\n#include <R_ext/Visibility.h>\n#include <stdint.h>\n#include <stddef.h>\n\nextern int xr_native_backend_id(void);\n\nSEXP C_xr_native_backend_kind(void) {\n    int id = xr_native_backend_id();\n    const char *kind = \"c99-fallback\";\n    if (id == 1) {\n#ifdef XR_NATIVE_PREBUILT\n        kind = \"prebuilt-rust\";\n#else\n        kind = \"local-rustc\";\n#endif\n    }\n    return Rf_mkString(kind);\n}\n\nstatic void xr_native_noop_fin(SEXP xptr) { (void)xptr; }\n\n",
    );
    for k in kernels {
        let mut c_sig = Vec::new();
        let mut sexps = vec!["SEXP xptr".to_string()];
        let mut coerce_block = String::new();
        let mut ptr_block = String::new();
        let mut call_args = Vec::new();
        let mut nprot = 0usize;
        for (p, is_v) in &k.params {
            sexps.push(format!("SEXP s_{p}"));
            if *is_v {
                c_sig.push(format!("const double *{p}_ptr, size_t {p}_len"));
                coerce_block.push_str(&format!(
                    "    SEXP c_{p} = PROTECT(Rf_coerceVector(s_{p}, REALSXP));\n"
                ));
                nprot += 1;
                ptr_block.push_str(&format!(
                    "    const double *p_{p} = REAL(c_{p});\n    size_t l_{p} = (size_t)Rf_length(c_{p});\n"
                ));
                call_args.push(format!("p_{p}, l_{p}"));
            } else {
                c_sig.push(format!("double {p}"));
                ptr_block.push_str(&format!("    double v_{p} = Rf_asReal(s_{p});\n"));
                call_args.push(format!("v_{p}"));
            }
        }
        c_sig.push("double *out_ptr, size_t out_len".to_string());
        let c_sig_s = c_sig.join(", ");
        let nprot_out = nprot + 1;
        out.push_str(&format!(
            "extern int xr_native_{name}({c_sig_s});\ntypedef int (*xr_fn_{name})({c_sig_s});\n\nSEXP C_xr_native_{name}_xptr(void) {{\n    SEXP tag = Rf_install(\"xr_native_kernel_v1\");\n    SEXP xp = PROTECT(R_MakeExternalPtr((void *)(uintptr_t)&xr_native_{name}, tag, R_NilValue));\n    R_RegisterCFinalizerEx(xp, xr_native_noop_fin, TRUE);\n    UNPROTECT(1);\n    return xp;\n}}\n\nSEXP C_xr_native_{name}_invoke({sexps}) {{\n    SEXP tag = Rf_install(\"xr_native_kernel_v1\");\n    if (TYPEOF(xptr) != EXTPTRSXP || R_ExternalPtrTag(xptr) != tag) Rf_error(\"invalid @native XPtr\");\n    xr_fn_{name} fn = (xr_fn_{name})(uintptr_t)R_ExternalPtrAddr(xptr);\n    if (!fn) Rf_error(\"NULL @native XPtr\");\n{coerce}    size_t out_len = {out_len};\n    SEXP out = PROTECT(Rf_allocVector(REALSXP, (R_xlen_t)out_len));\n{ptrs}    double *p_out = REAL(out);\n    int rc = fn({call_args}, p_out, out_len);\n    UNPROTECT({nprot_out});\n    if (rc != 0) Rf_error(\"@native kernel returned %d\", rc);\n    return out;\n}}\n\n",
            name = k.fn_name,
            sexps = sexps.join(", "),
            coerce = coerce_block,
            out_len = k.out_len_expr_c,
            ptrs = ptr_block,
            call_args = call_args.join(", "),
        ));
    }
    out
}

pub(crate) fn render_c_fallback(kernels: &[NativeKernelSpec]) -> String {
    let mut out = String::from(
        "#include <math.h>\n#include <stdbool.h>\n#include <stddef.h>\n\nint xr_native_backend_id(void) { return 2; }\n\n",
    );
    for k in kernels {
        let mut c_params = Vec::new();
        for (p, is_v) in &k.params {
            if *is_v {
                c_params.push(format!("const double *{p}_in, size_t {p}_len"));
            } else {
                c_params.push(format!("double {p}"));
            }
        }
        c_params.push("double *out_out, size_t out_len".to_string());
        out.push_str(&format!(
            "int xr_native_{name}({params}) {{\n    if (!out_out || out_len == 0) return -1;\n{body}    return 0;\n}}\n\n",
            name = k.fn_name,
            params = c_params.join(", "),
            body = k.c_body,
        ));
    }
    out
}

pub(crate) fn render_makevars(win: bool) -> String {
    if win {
        "ifneq ($(wildcard prebuilt/windows-x86_64-gnu/libxr_native_kernels.a),)\nPKG_CPPFLAGS = -DXR_NATIVE_PREBUILT=1\nendif\nPKG_LIBS = libxr_native_kernels.a -lm\nall: $(SHLIB)\n$(SHLIB): libxr_native_kernels.a\nlibxr_native_kernels.a: xr_native_kernels.rs xr_native_c_fallback.c\n\t@if [ -f prebuilt/windows-x86_64-gnu/libxr_native_kernels.a ]; then cp prebuilt/windows-x86_64-gnu/libxr_native_kernels.a $@; elif command -v rustc >/dev/null 2>&1 && rustup target list --installed 2>/dev/null | grep -q x86_64-pc-windows-gnu; then rustc --edition=2021 --crate-type=staticlib --target x86_64-pc-windows-gnu -C opt-level=3 -C panic=abort -o $@ xr_native_kernels.rs; else $(CC) $(CFLAGS) -O3 -c xr_native_c_fallback.c -o xr_native_c_fallback.o && $(AR) rcs $@ xr_native_c_fallback.o; fi\n".to_string()
    } else {
        "XR_OS := $(shell uname -s | tr '[:upper:]' '[:lower:]' | sed 's/^darwin$$/macos/')\nXR_ARCH := $(shell uname -m | sed 's/^arm64$$/aarch64/')\nXR_TARGET_ID := $(XR_OS)-$(XR_ARCH)\nifneq ($(wildcard prebuilt/$(XR_TARGET_ID)/libxr_native_kernels.a),)\nPKG_CPPFLAGS = -DXR_NATIVE_PREBUILT=1\nendif\nPKG_LIBS = libxr_native_kernels.a -lm\nall: $(SHLIB)\n$(SHLIB): libxr_native_kernels.a\nlibxr_native_kernels.a: xr_native_kernels.rs xr_native_c_fallback.c\n\t@OS=$$(uname -s | tr '[:upper:]' '[:lower:]'); [ \"$$OS\" = \"darwin\" ] && OS=macos; ARCH=$$(uname -m); [ \"$$ARCH\" = \"arm64\" ] && ARCH=aarch64; TARGET_ID=\"$${OS}-$${ARCH}\"; if [ -f \"prebuilt/$$TARGET_ID/libxr_native_kernels.a\" ]; then cp \"prebuilt/$$TARGET_ID/libxr_native_kernels.a\" $@; elif command -v rustc >/dev/null 2>&1; then rustc --edition=2021 --crate-type=staticlib -C opt-level=3 -C panic=abort -o $@ xr_native_kernels.rs; else $(CC) $(CFLAGS) -O3 -c xr_native_c_fallback.c -o xr_native_c_fallback.o && $(AR) rcs $@ xr_native_c_fallback.o; fi\n".to_string()
    }
}
