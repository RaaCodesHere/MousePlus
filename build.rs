fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rerun-if-changed=assets/mouse-plus.ico");
        println!("cargo:rerun-if-changed=assets/mouse-plus.manifest");
        let result = winres::WindowsResource::new()
            .set_icon("assets/mouse-plus.ico")
            .set_manifest_file("assets/mouse-plus.manifest")
            .set("FileDescription", "Mouse+ Disk Scanner")
            .set("ProductName", "Mouse+")
            .set("FileVersion", env!("CARGO_PKG_VERSION"))
            .set("ProductVersion", env!("CARGO_PKG_VERSION"))
            .compile();
        if let Err(error) = result {
            panic!("could not embed Windows executable metadata: {error}");
        }
    }
}
