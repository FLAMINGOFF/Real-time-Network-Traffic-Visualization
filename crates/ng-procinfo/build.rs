fn main() {
    println!("cargo::rerun-if-changed=src/darwin.c");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("src/darwin.c")
            .compile("netglobe_darwin");
        for name in ["Security", "CoreFoundation"] {
            println!("cargo::rustc-link-lib=framework={name}");
        }
        println!("cargo::rustc-link-lib=bsm");
        println!("cargo::rustc-link-lib=proc");
    }
}
