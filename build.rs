//! Puts the icon, name and version into the Windows exe, so Explorer shows them.

// glues a tiny angry tank commander to the exe.
// he lives there now. he pays no rent.
fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .set("ProductName", "BlitzKit Rust")
        .set("FileDescription", "BlitzKit Rust")
        .set("LegalCopyright", "AGPL-3.0, github.com/arthiccc/blitzkit-rust")
        .compile()
        .expect("couldn't put the icon into the exe");
}
