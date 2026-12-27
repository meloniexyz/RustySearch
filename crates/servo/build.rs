fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut resource = winresource::WindowsResource::new();
        for file in std::fs::read_dir("../../assets/icons").expect("the icons are there") {
            let path = file.expect("the icons can be listed").path();
            let name = path.file_name().and_then(|name| name.to_str());
            // The number in front of the name is the one the program asks for.
            if let Some((number, name)) = name.and_then(|name| name.split_once('-'))
                && name.ends_with(".ico")
            {
                resource.set_icon_with_id(&path.to_string_lossy(), number);
            }
        }
        resource
            .set("ProductName", "RustySearch")
            .set("FileDescription", "RustySearch (Servo)")
            .compile()
            .expect("could not add the icon to the program");
    }
}
