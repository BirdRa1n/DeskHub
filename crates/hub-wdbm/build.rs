//! Compiles the drivers of Wireless-Device-Battery-Monitor, which are only used on Windows.

use std::{env, fs};

fn main() {
    println!("cargo::rerun-if-changed=vendor");
    println!("cargo::rerun-if-changed=src/bridge.cpp");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut build = cc::Build::new();
    let drivers = fs::read_dir("vendor/drivers").unwrap().map(|entry| entry.unwrap().path());
    build
        .cpp(true)
        .std("c++17")
        .files(drivers.filter(|path| path.extension().is_some_and(|e| e == "cpp")))
        .files(["vendor/hid.cpp", "src/bridge.cpp"])
        .flag_if_supported("/permissive-")
        .flag_if_supported("/utf-8")
        .flag_if_supported("/EHsc")
        .warnings(false)
        // For size: speed does not matter here.
        .opt_level(1);
    for (name, value) in [
        ("NOMINMAX", None),
        ("_CRT_SECURE_NO_WARNINGS", None),
        ("UNICODE", None),
        ("_UNICODE", None),
        ("_WIN32_WINNT", Some("0x0A00")),
        ("WINVER", Some("0x0A00")),
    ] {
        build.define(name, value);
    }
    build.compile("wdbm");
    for library in [
        "hid",
        "setupapi",
        "cfgmgr32",
        "ole32",
        "oleaut32",
        "user32",
        "shell32",
        "advapi32",
        "runtimeobject",
        "ws2_32",
        "bcrypt",
        "bluetoothapis",
    ] {
        println!("cargo::rustc-link-lib={library}");
    }
}
