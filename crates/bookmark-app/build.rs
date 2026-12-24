fn main() {
    // The texts are read while compiling, which Cargo cannot see.
    println!("cargo:rerun-if-changed=locales");
    println!("cargo:rerun-if-changed=../../assets/icon/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        // GPUI gives the window the icon numbered 1.
        resource.set_icon_with_id("../../assets/icon/icon.ico", "1");
        resource.set("ProductName", "BookMark");
        resource.set("FileDescription", "BookMark");
        if let Err(error) = resource.compile() {
            panic!("the Windows resources could not be compiled: {error}");
        }
    }
}
