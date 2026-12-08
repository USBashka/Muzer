fn main() {
    println!("cargo:rerun-if-changed=assets/muzer.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/muzer.ico")
        .set("ProductName", "Muzer")
        .set("FileDescription", "Muzer")
        .set("OriginalFilename", "Muzer.exe")
        .compile()
        .expect("Windows SDK resource compiler");
}
