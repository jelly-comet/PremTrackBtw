fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The app's icon, for Explorer, the taskbar and the window.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=../desktop/assets/app.ico");
        winresource::WindowsResource::new().set_icon("../desktop/assets/app.ico").compile().expect("the program's icon");
    }
}
