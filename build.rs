// Spine. Copyright (c) 2026 Red CodeK and na7mur. All rights reserved.
// Proprietary: no copying, redistribution, derivative works or AI training without written permission. See LICENSE.
// Gives the exe its name in Task Manager ("Spine") using the Windows SDK's resource compiler.
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap_or_default());
    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut found: Vec<PathBuf> = fs::read_dir(&kits)
        .map(|d| {
            d.filter_map(|e| e.ok())
                .map(|e| e.path().join(r"x64\rc.exe"))
                .filter(|p| p.exists())
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    let Some(rc) = found.pop() else {
        println!("cargo:warning=rc.exe not found: the exe has no description");
        return;
    };
    let icon = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default())
        .join("assets")
        .join("spine.ico");
    println!("cargo:rerun-if-changed=assets/spine.ico");
    let script = r#"1 VERSIONINFO
FILEVERSION 0,8,0,0
PRODUCTVERSION 0,8,0,0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "Spine"
      VALUE "ProductName", "Spine"
      VALUE "OriginalFilename", "spine.exe"
      VALUE "CompanyName", "nazmur"
      VALUE "LegalCopyright", "Copyright (c) 2026 Red CodeK and na7mur. All rights reserved."
      VALUE "FileVersion", "0.8.0"
      VALUE "ProductVersion", "0.8.0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#;
    let source = out.join("version.rc");
    let compiled = out.join("version.res");
    let slashes = |p: PathBuf| p.display().to_string().replace('\\', "/");
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default())
        .join("assets")
        .join("spine.manifest");
    println!("cargo:rerun-if-changed=assets/spine.manifest");
    // Resource type 24 is the application manifest.
    let resources = format!(
        "2 ICON \"{}\"\n1 24 \"{}\"\n{script}",
        slashes(icon),
        slashes(manifest)
    );
    if fs::write(&source, resources).is_ok() {
        println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
        let ok = Command::new(rc)
            .arg("/nologo")
            .arg("/fo")
            .arg(&compiled)
            .arg(&source)
            .status();
        if ok.map(|s| s.success()).unwrap_or(false) {
            println!("cargo:rustc-link-arg-bins={}", compiled.display());
        }
    }
}
