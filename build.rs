//! 把岛仔图标作为 RT_GROUP_ICON #1 编进 exe，供 LoadImageW(hInst, 1, ...) 取用。
//! 不引入额外依赖：直接调用 Windows SDK 的 rc.exe，把 .res 交给链接器。

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    let roots = [
        r"C:\Program Files (x86)\Windows Kits\10\bin",
        r"C:\Program Files\Windows Kits\10\bin",
    ];
    let mut found: Vec<PathBuf> = Vec::new();
    for root in roots {
        let Ok(entries) = fs::read_dir(root) else { continue };
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            let rc = dir.join("x64").join("rc.exe");
            if rc.exists() {
                found.push(rc);
            }
        }
    }
    found.sort();
    found.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=assets/daozai.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DAOZAI_BUNDLED_CPU_PROBE");
    println!("cargo:rustc-check-cfg=cfg(daozai_bundled_cpu_probe)");
    println!("cargo:rerun-if-env-changed=DAOZAI_BUNDLED_HALO");
    println!("cargo:rustc-check-cfg=cfg(daozai_bundled_halo)");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    if let Some(path) = env::var_os("DAOZAI_BUNDLED_CPU_PROBE").filter(|p| !p.is_empty()) {
        let path = PathBuf::from(path);
        println!("cargo:rerun-if-changed={}", path.display());
        let size = fs::copy(path, out_dir.join("CpuTemperatureProbe.exe")).expect("无法内置 CPU 温度采集器");
        assert!(size > 0, "内置 CPU 温度采集器不能为空");
        println!("cargo:rustc-cfg=daozai_bundled_cpu_probe");
    }
    if let Some(path) = env::var_os("DAOZAI_BUNDLED_HALO").filter(|p| !p.is_empty()) {
        let path = PathBuf::from(path);
        assert!(path.is_absolute(), "DAOZAI_BUNDLED_HALO 需为电量组件的绝对路径");
        println!("cargo:rerun-if-changed={}", path.display());
        let size = fs::copy(path, out_dir.join("daozai-halo.exe")).expect("无法内置电量组件");
        assert!(size > 0, "内置电量组件不能为空");
        println!("cargo:rustc-cfg=daozai_bundled_halo");
    }
    let out = out_dir.join("daozai.res");
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe 未找到，跳过图标资源");
        return;
    };
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&out)
        .arg("app.rc")
        .status();
    if !status.map(|s| s.success()).unwrap_or(false) {
        println!("cargo:warning=rc.exe 编译 app.rc 失败");
        return;
    }
    println!("cargo:rustc-link-arg={}", out.display());
}
