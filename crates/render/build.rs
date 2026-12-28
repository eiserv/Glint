//! Compiles the shaders at build time, so the shipped programs never load the shader compiler.

use std::ffi::{c_char, c_void, CString};
use std::path::Path;

#[repr(C)]
struct Blob {
    vtable: *const BlobVtable,
}

#[repr(C)]
struct BlobVtable {
    query_interface: *const c_void,
    add_ref: *const c_void,
    release: unsafe extern "system" fn(*mut Blob) -> u32,
    pointer: unsafe extern "system" fn(*mut Blob) -> *const u8,
    size: unsafe extern "system" fn(*mut Blob) -> usize,
}

#[link(name = "d3dcompiler_47", kind = "raw-dylib")]
extern "system" {
    fn D3DCompile(
        source: *const c_void,
        length: usize,
        name: *const c_char,
        defines: *const c_void,
        include: *const c_void,
        entry: *const c_char,
        target: *const c_char,
        flags: u32,
        effect_flags: u32,
        code: *mut *mut Blob,
        errors: *mut *mut Blob,
    ) -> i32;
}

const OPTIMIZE: u32 = 1 << 15;
const WARNINGS_ARE_ERRORS: u32 = 1 << 18;

fn main() {
    let path = "src/shaders.hlsl";
    println!("cargo:rerun-if-changed={path}");
    let source = std::fs::read_to_string(path).unwrap();
    let out = std::env::var("OUT_DIR").unwrap();
    for (entry, target) in [
        ("stamp_vs", "vs_5_0"),
        ("stamp_ps", "ps_5_0"),
        ("shape_vs", "vs_5_0"),
        ("shape_ps", "ps_5_0"),
        ("resolve_vs", "vs_5_0"),
        ("resolve_ps", "ps_5_0"),
        ("ribbon_ps", "ps_5_0"),
    ] {
        std::fs::write(Path::new(&out).join(format!("{entry}.cso")), compile(&source, entry, target))
            .unwrap();
    }
}

fn compile(source: &str, entry: &str, target: &str) -> Vec<u8> {
    let (entry_c, target_c) = (CString::new(entry).unwrap(), CString::new(target).unwrap());
    let (mut code, mut errors) = (std::ptr::null_mut::<Blob>(), std::ptr::null_mut::<Blob>());
    unsafe {
        let read = |blob: *mut Blob| {
            let table = &*(*blob).vtable;
            let bytes = std::slice::from_raw_parts((table.pointer)(blob), (table.size)(blob)).to_vec();
            (table.release)(blob);
            bytes
        };
        let result = D3DCompile(
            source.as_ptr() as *const _,
            source.len(),
            c"shaders.hlsl".as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            entry_c.as_ptr(),
            target_c.as_ptr(),
            OPTIMIZE | WARNINGS_ARE_ERRORS,
            0,
            &mut code,
            &mut errors,
        );
        if result < 0 {
            let message = if errors.is_null() { Vec::new() } else { read(errors) };
            panic!("{entry}: {}", String::from_utf8_lossy(&message));
        }
        read(code)
    }
}
