fn main() {
    println!("cargo::rerun-if-changed=src/signposts.c");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("src/signposts.c")
            .compile("netglobe_launch_signposts");
    }
}
