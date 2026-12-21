use std::{env, path::PathBuf, process::Command};
fn main() {
    let dst = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for name in ["qsound.inc", "spatial.inc", "qsf.cpp"] {
        println!("cargo:rerun-if-changed=../../chips/{name}");
    }
    let obj = dst.join("qsf.o");
    assert!(Command::new("c++")
        .args([
            "-std=c++17",
            "-O2",
            "-fwrapv",
            "-fno-strict-aliasing",
            "-fPIC",
            "-c",
            "../../chips/qsf.cpp",
            "-o"
        ])
        .arg(&obj)
        .status()
        .unwrap()
        .success());
    assert!(Command::new("ar")
        .arg("rcs")
        .arg(dst.join("libwtq.a"))
        .arg(obj)
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-search=native={}", dst.display());
    println!("cargo:rustc-link-lib=static=wtq");
    println!("cargo:rustc-link-lib=stdc++");
}
