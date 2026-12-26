use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(output) = Command::new("where.exe").arg("rc.exe").output()
        && output.status.success()
        && let Some(line) = String::from_utf8_lossy(&output.stdout).lines().next()
    {
        let p = PathBuf::from(line.trim());
        if p.exists() {
            return Some(p);
        }
    }
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = fs::read_dir(kits).ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path().join(r"x64\rc.exe"))
        .filter(|path| path.exists())
        .collect();
    candidates.sort();
    candidates.pop()
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap_or_default());

    // Embed release bicktop.exe when BICKTOP_EMBED_EXE points to an existing file.
    println!("cargo:rerun-if-env-changed=BICKTOP_EMBED_EXE");
    let embedded_dst = out_dir.join("embedded_bicktop.bin");
    let embed_source = env::var_os("BICKTOP_EMBED_EXE").map(PathBuf::from);
    if let Some(src) = embed_source
        && src.is_file()
    {
        println!("cargo:rerun-if-changed={}", src.display());
        fs::copy(&src, &embedded_dst).expect("copy BICKTOP_EMBED_EXE into OUT_DIR");
    } else {
        fs::write(&embedded_dst, []).expect("write empty embedded_bicktop.bin placeholder");
    }

    // Embed release bicktop_tap.dll when BICKTOP_EMBED_TAP_DLL points to an existing file.
    println!("cargo:rerun-if-env-changed=BICKTOP_EMBED_TAP_DLL");
    let embedded_tap_dst = out_dir.join("embedded_bicktop_tap.bin");
    let tap_source = env::var_os("BICKTOP_EMBED_TAP_DLL").map(PathBuf::from);
    if let Some(src) = tap_source
        && src.is_file()
    {
        println!("cargo:rerun-if-changed={}", src.display());
        fs::copy(&src, &embedded_tap_dst).expect("copy BICKTOP_EMBED_TAP_DLL into OUT_DIR");
    } else {
        fs::write(&embedded_tap_dst, []).expect("write empty embedded_bicktop_tap.bin placeholder");
    }

    // Embed Bicktop icon resource into bicktop-setup.exe.
    let rc_path = manifest_dir.join(r"..\bicktop\assets\bicktop.rc");
    let ico_path = manifest_dir.join(r"..\bicktop\assets\bicktop.ico");
    println!("cargo:rerun-if-changed={}", rc_path.display());
    println!("cargo:rerun-if-changed={}", ico_path.display());
    if !ico_path.exists() {
        return;
    }
    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=rc.exe not found; skipping installer icon resource");
        return;
    };
    // Write a local .rc referencing the absolute ICO path so rc.exe resolves it reliably.
    let local_rc = out_dir.join("installer.rc");
    let ico_escaped = ico_path.display().to_string().replace('\\', "\\\\");
    let rc_content = format!("1 ICON \"{ico_escaped}\"\r\n");
    if fs::write(&local_rc, rc_content).is_err() {
        return;
    }
    let res_path = out_dir.join("installer.res");
    let status = Command::new(rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&local_rc)
        .status();
    if status.is_ok_and(|s| s.success()) && res_path.exists() {
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    } else {
        println!("cargo:warning=failed to compile installer.rc; skipping installer icon resource");
    }
}
