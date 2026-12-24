//! Compiles the controllers of OpenRGB for USB devices, which are only used on Windows so far.

use std::path::{Path, PathBuf};
use std::{env, fs};

#[path = "../hub-core/src/branding.rs"]
#[allow(dead_code)]
mod branding;

/// Shared with the parts inside the computer, which are another program.
const BASE: &str = "../hub-openrgb";

fn main() {
    for path in ["vendor", "shim", "../hub-openrgb/shim/base", "../hub-core/src/branding.rs"] {
        println!("cargo::rerun-if-changed={path}");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut folders = Vec::new();
    let mut sources = Vec::new();
    collect(Path::new("vendor"), &mut folders, &mut sources);
    collect(Path::new("shim"), &mut Vec::new(), &mut sources);
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        // First, because they replace some headers of OpenRGB.
        .include("shim")
        .include(format!("{BASE}/shim/base"))
        .includes(folders);
    for folder in ["", "RGBController", "dmiinfo", "wmi", "dependencies/json", "dependencies/CRCpp"]
    {
        build.include(format!("{BASE}/vendor/{folder}"));
    }
    for file in [
        "shim/base/base.cpp",
        "vendor/StringUtils.cpp",
        "vendor/dmiinfo/dmiinfo.cpp",
        "vendor/wmi/wmi.cpp",
    ] {
        build.file(format!("{BASE}/{file}"));
    }
    build
        .files(sources)
        // Nothing reaches a device around the gate.
        .flag("/FIgate.h")
        .flag("/utf-8")
        .flag("/EHsc")
        .flag("/bigobj")
        .warnings(false)
        .opt_level(1);
    for name in ["WIN32", "NOMINMAX", "_CRT_SECURE_NO_WARNINGS", "_USE_MATH_DEFINES"] {
        build.define(name, None);
    }
    build.define("_WIN32_WINNT", "0x0A00");
    // The detectors register themselves, so nothing refers to their files.
    build.link_lib_modifier("+whole-archive");
    build.compile("openrgb_usb");
    for library in ["advapi32", "ole32", "oleaut32", "setupapi", "shell32", "user32", "wbemuuid"] {
        println!("cargo::rustc-link-lib={library}");
    }
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("../../assets/icon.ico")
        .set("ProductName", branding::APP_NAME)
        .set("FileDescription", &format!("{} USB lights", branding::APP_NAME))
        .set("LegalCopyright", "GPL-3.0")
        .compile()
        .expect("cannot compile the Windows resources");
}

fn collect(folder: &Path, folders: &mut Vec<PathBuf>, sources: &mut Vec<PathBuf>) {
    folders.push(folder.into());
    let mut entries: Vec<_> = fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect(&path, folders, sources);
        } else if path.extension().is_some_and(|e| e == "cpp") {
            sources.push(path);
        }
    }
}
