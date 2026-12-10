fn main() {
    // Watching only the directory does not reliably invalidate the build script
    // when an existing source file changes. Emit a dependency for every source
    // file so the embedded build identity always identifies the actual code.
    println!("cargo:rerun-if-changed=build.rs");
    for entry in walk_source_tree(std::path::Path::new("src")) {
        println!("cargo:rerun-if-changed={}", entry.display());
    }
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

fn walk_source_tree(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let entries = std::fs::read_dir(&directory)
            .unwrap_or_else(|error| panic!("cannot inspect {}: {error}", directory.display()));
        for entry in entries {
            let entry =
                entry.unwrap_or_else(|error| panic!("cannot inspect source entry: {error}"));
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths
}
