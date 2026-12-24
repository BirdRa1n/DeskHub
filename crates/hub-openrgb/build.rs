//! Compiles the controllers of OpenRGB for memory modules and graphics cards, which are only used
//! on Windows so far.

use std::path::{Path, PathBuf};
use std::{env, fs};

fn main() {
    println!("cargo::rerun-if-changed=vendor");
    println!("cargo::rerun-if-changed=shim");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut folders = Vec::new();
    let mut sources = Vec::new();
    collect(Path::new("vendor"), &mut folders, &mut sources);
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        // First, because it replaces some headers of OpenRGB.
        .include("shim")
        .include("shim/base")
        .includes(folders)
        .include("vendor/dependencies/json")
        .files(sources)
        .file("shim/base/base.cpp")
        .file("shim/bridge.cpp")
        .flag_if_supported("/utf-8")
        .flag_if_supported("/EHsc")
        .flag_if_supported("/bigobj")
        .warnings(false)
        // For size: the bus is far slower than any of this.
        .opt_level(1);
    for name in ["WIN32", "NOMINMAX", "_CRT_SECURE_NO_WARNINGS", "PawnIOLib_EXPORTS"] {
        build.define(name, None);
    }
    build.define("_WIN32_WINNT", "0x0A00");
    // The detectors register themselves, so nothing refers to their files.
    build.link_lib_modifier("+whole-archive");
    build.compile("openrgb");
    for library in ["advapi32", "ole32", "oleaut32", "shell32", "wbemuuid", "winmm"] {
        println!("cargo::rustc-link-lib={library}");
    }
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
