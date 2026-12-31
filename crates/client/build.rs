//! Builds the icon, and what the program is, into the Windows program.

fn main() {
    const ICON: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../packaging/icons/icon.ico"
    );
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let program = "berts";
    winresource::WindowsResource::new()
        .set_icon(ICON)
        // What Windows calls it, such as in Task Manager.
        .set("FileDescription", program)
        .set("ProductName", program)
        .compile_for(program)
        .expect("the icon builds into the program");
}
