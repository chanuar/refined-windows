use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const ICON: &str = "assets/app.ico";
const PRODUCT: &str = "Refined Windows";
/// Claude Code starts the app at every tool to run its hook, which uses none of these. Windows loads
/// them the first time something calls them, so the hook takes a fifth of the processor time.
const LOADED_WHEN_USED: [&str; 23] = [
    "advapi32.dll",
    "api-ms-win-core-winrt-l1-1-0.dll",
    "api-ms-win-shcore-scaling-l1-1-1.dll",
    "combase.dll",
    "coremessaging.dll",
    "d2d1.dll",
    "d3d11.dll",
    "dwmapi.dll",
    "dwrite.dll",
    "dxva2.dll",
    "gdi32.dll",
    "iphlpapi.dll",
    "ole32.dll",
    "oleacc.dll",
    "oleaut32.dll",
    "powrprof.dll",
    "propsys.dll",
    "shell32.dll",
    "uiautomationcore.dll",
    "user32.dll",
    "version.dll",
    "winhttp.dll",
    "wlanapi.dll",
];

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ICON}");
    if env::var("CARGO_CFG_TARGET_ENV")? != "msvc" {
        return Ok(());
    }
    for library in LOADED_WHEN_USED {
        println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{library}");
    }
    println!("cargo:rustc-link-arg-bins=delayimp.lib");
    let Some(compiler) = resource_compiler() else {
        println!("cargo:warning=rc.exe was not found; the executable gets no icon or version info");
        return Ok(());
    };
    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    let icon = Path::new(&env::var("CARGO_MANIFEST_DIR")?).join(ICON);
    let script = out_dir.join("app.rc");
    let resources = out_dir.join("app.res");
    fs::write(
        &script,
        resource_script(&icon, &env::var("CARGO_PKG_VERSION")?),
    )?;
    let status = Command::new(compiler)
        .arg("/nologo")
        .arg("/fo")
        .arg(&resources)
        .arg(&script)
        .status()?;
    if !status.success() {
        return Err(format!("rc.exe failed with {status}").into());
    }
    println!("cargo:rustc-link-arg-bins={}", resources.display());
    Ok(())
}

fn resource_compiler() -> Option<PathBuf> {
    let kits = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
    let host = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let mut versions: Vec<(Vec<u32>, PathBuf)> = fs::read_dir(kits)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let numbers = version_numbers(&entry.file_name().to_string_lossy())?;
            let compiler = entry.path().join(host).join("rc.exe");
            compiler.is_file().then_some((numbers, compiler))
        })
        .collect();
    versions.sort();
    versions.pop().map(|(_, compiler)| compiler)
}

fn version_numbers(name: &str) -> Option<Vec<u32>> {
    name.split('.').map(|part| part.parse().ok()).collect()
}

fn resource_script(icon: &Path, version: &str) -> String {
    let icon = icon.display().to_string().replace('\\', "\\\\");
    let numeric = numeric_version(version);
    format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numeric}
PRODUCTVERSION {numeric}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "FileDescription", "{PRODUCT}"
      VALUE "FileVersion", "{version}"
      VALUE "ProductName", "{PRODUCT}"
      VALUE "ProductVersion", "{version}"
      VALUE "OriginalFilename", "refined-windows.exe"
      VALUE "LegalCopyright", "GPL-3.0-or-later"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}

fn numeric_version(version: &str) -> String {
    let mut parts: Vec<String> = version
        .split(['.', '-', '+'])
        .take(3)
        .map(|part| part.parse::<u16>().unwrap_or(0).to_string())
        .collect();
    parts.resize(4, "0".to_owned());
    parts.join(",")
}
