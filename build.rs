//! On Windows, puts the icon, the name and the version into SamplerMPC.exe.
//! Elsewhere it does nothing: the Mac app takes its icon from the bundle, Linux from the .desktop file.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon/SamplerMPC.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows();
    }
}

/// `winresource` is only a build dependency on Windows hosts.
#[cfg(windows)]
fn windows() {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/icon/SamplerMPC.ico")
        .set("ProductName", "SamplerMPC")
        .set("FileDescription", "SamplerMPC")
        .set("OriginalFilename", "SamplerMPC.exe")
        .set("InternalName", "SamplerMPC")
        .set("LegalCopyright", "GPL-3.0-or-later")
        .set("ProductVersion", &version)
        .set("FileVersion", &version);
    if let Err(error) = resource.compile_for("samplermpc") {
        panic!("could not embed the icon into SamplerMPC.exe: {error}");
    }
}

#[cfg(not(windows))]
fn windows() {
    println!("cargo:warning=building for Windows from another system: SamplerMPC.exe gets no icon");
}
