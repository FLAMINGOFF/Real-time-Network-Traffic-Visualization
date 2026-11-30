use std::env;

fn main() {
    println!("cargo::rerun-if-env-changed=NG_BUILD_NUMBER");
    let number = env::var("NG_BUILD_NUMBER").unwrap_or_else(|_| "0".into());
    assert!(
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()),
        "NG_BUILD_NUMBER must contain only decimal digits"
    );
    let version = env!("CARGO_PKG_VERSION");
    println!("cargo::rustc-env=NETGLOBE_BUILD_VERSION={version}+{number}");
}
