use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn sync_runtime_dlls() {
    let manifest_dir = match env::var("CARGO_MANIFEST_DIR") {
        Ok(dir) => PathBuf::from(dir),
        Err(_) => return,
    };
    let runtime_dir = manifest_dir.join("runtime");
    if !runtime_dir.is_dir() {
        return;
    }

    let out_dir = match env::var("OUT_DIR") {
        Ok(dir) => PathBuf::from(dir),
        Err(_) => return,
    };

    // OUT_DIR is typically target/<profile>/build/<pkg>-<hash>/out.
    let profile_dir = out_dir
        .ancestors()
        .nth(3)
        .map(Path::to_path_buf);

    let Some(profile_dir) = profile_dir else {
        return;
    };

    for dll_name in [
        "onnxruntime.dll",
        "onnxruntime_providers_shared.dll",
        "sherpa-onnx-c-api.dll",
        "sherpa-onnx-cxx-api.dll",
        "DirectML.dll",
    ] {
        let src = runtime_dir.join(dll_name);
        if src.is_file() {
            let dest = profile_dir.join(dll_name);
            let _ = fs::copy(&src, &dest);
            let deps_dest = profile_dir.join("deps").join(dll_name);
            if profile_dir.join("deps").is_dir() {
                let _ = fs::copy(&src, &deps_dest);
            }
        }
    }

    println!("cargo:rerun-if-changed=runtime");
}

fn main() {
    tauri_build::build();
    sync_runtime_dlls();
}
