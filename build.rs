use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn find_rc_exe() -> PathBuf {
    // 1. 先检查 PATH 中是否已有 rc.exe
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    // 2. 自动扫描 Windows SDK 安装目录，无需手动加载 vcvars64.bat
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => "x64",
    };

    let kit_roots = [
        PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin"),
        PathBuf::from(r"C:\Program Files\Windows Kits\10\bin"),
    ];

    for root in kit_roots {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        let mut versions: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        // 优先选择最新版本的 Windows SDK
        versions.sort_by(|a, b| b.file_name().cmp(&a.file_name()));

        for ver_dir in versions {
            let candidate = ver_dir.join(arch).join("rc.exe");
            if candidate.is_file() {
                return candidate;
            }
        }

        let fallback = root.join(arch).join("rc.exe");
        if fallback.is_file() {
            return fallback;
        }
    }

    PathBuf::from("rc.exe")
}

fn main() {
    println!("cargo:rerun-if-changed=tine.rc");
    println!("cargo:rerun-if-changed=assets/tine.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let res_path = out_dir.join("tine.res");
    let rc_exe = find_rc_exe();

    // 编译图标资源并直接链接进 tine.exe
    let status = Command::new(&rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg("tine.rc")
        .status();

    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
        Ok(s) => {
            println!(
                "cargo:warning=rc.exe ({}) 退出码 {:?}，跳过嵌入应用图标",
                rc_exe.display(),
                s.code()
            );
        }
        Err(err) => {
            println!(
                "cargo:warning=未找到 rc.exe（{}：{err}），跳过嵌入应用图标",
                rc_exe.display()
            );
        }
    }
}
