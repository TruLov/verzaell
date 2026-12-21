fn main() {
    // llama.cpp ships as dylibs: tauri-build adds the Frameworks rpath, this adds beside-the-binary for dev.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,@executable_path");
    }
    tauri_build::build()
}
