fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The icon Explorer and the taskbar show for the program, and its window.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=assets/app.ico");
        winresource::WindowsResource::new().set_icon("assets/app.ico").compile().expect("the program's icon");
    }
}
