fn main() {
    let obj = format!("{}/gate.o", std::env::var("OUT_DIR").unwrap());
    assert!(std::process::Command::new("cc")
        .args(["-O2", "-c", "gate.c", "-o", &obj])
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-arg={obj}");
    println!("cargo:rerun-if-changed=gate.c");
    println!("cargo:rerun-if-changed=../../worker.h");
}
