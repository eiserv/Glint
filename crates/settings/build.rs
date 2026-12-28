fn main() {
    println!("cargo:rerun-if-changed=../../assets");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("../../assets/glint.ico")
        .set_manifest_file("../../assets/app.manifest")
        .set("ProductName", "Glint")
        .set("FileDescription", "Glint Settings")
        .set("LegalCopyright", "MIT License");
    resource.compile().expect("the Windows SDK provides the resource compiler");
}
