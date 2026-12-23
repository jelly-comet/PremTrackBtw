fn main() {
    glib_build_tools::compile_resources(&["data"], "data/resources.gresource.xml", "prem-track.gresource");
    // The icon Explorer and the taskbar show for the program.
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=data/icons/app.ico");
        winresource::WindowsResource::new().set_icon("data/icons/app.ico").compile().expect("the program's icon");
    }
}
