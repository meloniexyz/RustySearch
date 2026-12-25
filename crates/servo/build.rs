fn main() {
    println!("cargo:rerun-if-changed=../../assets/rustysearch.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("../../assets/rustysearch.ico")
            .set("ProductName", "RustySearch")
            .set("FileDescription", "RustySearch (Servo)")
            .compile()
            .expect("could not add the icon to the program");
    }
}
