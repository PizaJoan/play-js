//! Puts the icon in the Windows program. `ui::look::icon` is the one in the window.

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=assets/icon.ico");
    // Not `cfg!(windows)`, which is about the machine that runs the build.
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .compile()?;
    }
    Ok(())
}
