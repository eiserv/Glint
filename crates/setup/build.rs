//! Compresses the programs into the installer. `build.ps1` sets `GLINT_PAYLOAD` to the folder that
//! contains them. Without it the installer still compiles, so checks work on the whole workspace.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-env-changed=GLINT_PAYLOAD");
    println!("cargo:rerun-if-changed=../../assets");
    let out = std::env::var("OUT_DIR").unwrap();
    let folder = std::env::var("GLINT_PAYLOAD").ok();
    for name in ["glint.exe", "glint-settings.exe"] {
        let packed = folder.as_ref().map_or(Vec::new(), |folder| {
            let path = Path::new(folder).join(name);
            println!("cargo:rerun-if-changed={}", path.display());
            let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let mut packed = (bytes.len() as u32).to_le_bytes().to_vec();
            packed.extend(miniz_oxide::deflate::compress_to_vec(&bytes, 10));
            packed
        });
        std::fs::write(Path::new(&out).join(name), packed).unwrap();
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("../../assets/glint.ico")
        .set_manifest_file("../../assets/app.manifest")
        .set("ProductName", "Glint")
        .set("FileDescription", "Glint Setup")
        .set("LegalCopyright", "MIT License");
    resource.compile().expect("the Windows SDK provides the resource compiler");
}
