// Embeds the quill icon and file details into scribe.exe on Windows.
fn main() {
    println!("cargo:rerun-if-changed=assets/scribe.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/scribe.ico")
            .set("ProductName", "Scribe")
            .set("FileDescription", "Scribe: types text one key at a time");
        if let Err(e) = res.compile() {
            println!("cargo:warning=couldn't embed the icon: {e}");
        }
    }
}
