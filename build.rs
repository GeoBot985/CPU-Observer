fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=Cargo.lock");
    let build_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let build_time = build_epoch.as_secs();
    let build_nonce = build_epoch.as_nanos();
    println!(
        "cargo:rustc-env=ETW_PROBE_BUILD_ID={}-{}-{}",
        std::process::id(),
        build_nonce,
        std::env::var("CARGO_PKG_VERSION").unwrap()
    );
    println!("cargo:rustc-env=ETW_PROBE_BUILD_TIME={build_time}");
    #[cfg(windows)]
    {
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        let rc = out.join("cpuobserver.manifest.rc");
        std::fs::write(&rc, "1 24 \"app.manifest\"\n").unwrap();
        println!("cargo:rerun-if-changed=app.manifest");
        let obj = out.join("cpuobserver.manifest.res");
        let rc_tool = std::path::PathBuf::from(
            r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\rc.exe",
        );
        let status = std::process::Command::new(rc_tool)
            .args(["/nologo", "/fo"])
            .arg(&obj)
            .arg(&rc)
            .status()
            .expect("Windows SDK rc.exe required to embed elevation manifest");
        assert!(status.success(), "manifest resource compilation failed");
        println!("cargo:rustc-link-arg-bin=cpuobserver={}", obj.display());
        println!("cargo:rustc-link-arg-bin=etw_probe={}", obj.display());
    }
}
