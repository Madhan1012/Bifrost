use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/desktop.c");
    println!("cargo:rustc-check-cfg=cfg(has_desktop)");

    if env::var("CODE_DIAGRAM_NO_DESKTOP").is_ok()
        || env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux")
    {
        return;
    }

    let cflags = match Command::new("pkg-config")
        .args(["--cflags", "gtk4", "webkitgtk-6.0"])
        .output()
    {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).into_owned(),
        _ => return,
    };

    let libs = match Command::new("pkg-config")
        .args(["--libs", "gtk4", "webkitgtk-6.0"])
        .output()
    {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).into_owned(),
        _ => return,
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let obj_path = out_dir.join("desktop.o");
    let lib_path = out_dir.join("libcd_desktop.a");

    let mut cc = Command::new(env::var("CC").unwrap_or_else(|_| "cc".to_string()));
    cc.args(["-O2", "-c", "src/desktop.c", "-o"])
        .arg(&obj_path);
    for flag in cflags.split_whitespace() {
        cc.arg(flag);
    }

    let status = cc.status().expect("failed to invoke C compiler for desktop.c");
    if !status.success() {
        panic!("C compiler failed while building src/desktop.c");
    }

    let ar_status = Command::new("ar")
        .args(["crs"])
        .arg(&lib_path)
        .arg(&obj_path)
        .status()
        .expect("failed to invoke ar");
    if !ar_status.success() {
        panic!("ar failed while archiving libcd_desktop.a");
    }

    println!("cargo:rustc-cfg=has_desktop");
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=cd_desktop");

    // Link only needed shared libraries cleanly
    for token in libs.split_whitespace() {
        if let Some(lib) = token.strip_prefix("-l") {
            if matches!(
                lib,
                "gtk-4" | "webkitgtk-6.0" | "gio-2.0" | "gobject-2.0" | "glib-2.0"
            ) {
                println!("cargo:rustc-link-lib=dylib={lib}");
            }
        } else if let Some(dir) = token.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={dir}");
        }
    }
}
