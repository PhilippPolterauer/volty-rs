fn main() {
    println!("cargo:rerun-if-changed=volty.manifest");
    println!("cargo:rerun-if-changed=assets/volty.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resources = winresource::WindowsResource::new();
        // GPUI Component enables GPUI's PerMonitorV2 manifest. Windows links
        // one application manifest per executable.
        if !cfg!(feature = "gpui-dashboard") {
            resources.set_manifest_file("volty.manifest");
        }
        resources
            .set_icon("assets/volty.ico")
            .compile()
            .expect("failed to embed the Windows application manifest and icon");
    }
}
