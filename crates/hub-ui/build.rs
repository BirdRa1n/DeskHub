//! Icon, name and version of the Windows executable.

#[path = "../hub-core/src/branding.rs"]
#[allow(dead_code)]
mod branding;

fn main() {
    println!("cargo::rerun-if-changed=../../assets/icon.ico");
    println!("cargo::rerun-if-changed=../hub-core/src/branding.rs");
    #[cfg(windows)]
    {
        use branding::APP_NAME;
        // Task Manager and the list of startup apps show the description.
        let description: String = format!("{APP_NAME} window");
        winresource::WindowsResource::new()
            .set_icon("../../assets/icon.ico")
            .set("ProductName", APP_NAME)
            .set("FileDescription", &description)
            .set("LegalCopyright", "GPL-3.0")
            .compile()
            .expect("cannot compile the Windows resources");
    }
}
