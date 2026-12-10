//! Compiles the `.slint` UI files into Rust code, and gives seismo.exe its Windows resources:
//! the icon, the version information shown in Explorer and Task Manager, and the
//! application manifest.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

// The icon is drawn by the same code the app uses for its window and tray icon.
#[path = "src/app_icon.rs"]
#[allow(dead_code)]
mod app_icon;

/// The sizes Windows asks an exe icon for, from the notification area at 100% scale to
/// Explorer's extra large icons.
const ICON_SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

fn main() {
    // The "fluent" style follows the Windows light or dark app theme. It only affects the few
    // standard widgets Seismo uses (scroll bars, menus); Seismo draws everything else.
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/app.slint", config).expect("the Slint UI compiles");

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/app_icon.rs");
    println!("cargo:rerun-if-env-changed=RC");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let ico = out.join("seismo.ico");
    std::fs::write(&ico, icon_file()).expect("the icon is written");
    let manifest = out.join("seismo.manifest");
    std::fs::write(&manifest, manifest_xml()).expect("the manifest is written");
    let rc = out.join("seismo.rc");
    std::fs::write(&rc, resource_script(&ico, &manifest)).expect("the resource script is written");
    let res = out.join("seismo.res");
    compile_resources(&rc, &res);
    // Only the seismo binary gets them; test binaries do not need an icon.
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// Version parts from the crate version, for example 1.2.3 gives (1, 2, 3).
fn version() -> (u16, u16, u16) {
    let part = |name: &str| -> u16 {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .expect("cargo sets the version parts")
    };
    (
        part("CARGO_PKG_VERSION_MAJOR"),
        part("CARGO_PKG_VERSION_MINOR"),
        part("CARGO_PKG_VERSION_PATCH"),
    )
}

/// An .ico file with one uncompressed 32-bit image per size in `ICON_SIZES`.
fn icon_file() -> Vec<u8> {
    let images: Vec<(u32, Vec<u8>)> = ICON_SIZES
        .iter()
        .map(|&size| (size, dib(size, &app_icon::draw(size))))
        .collect();
    let mut file = Vec::new();
    // ICONDIR: reserved, type 1 (icon), count.
    file.extend_from_slice(&0u16.to_le_bytes());
    file.extend_from_slice(&1u16.to_le_bytes());
    file.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, data) in &images {
        // ICONDIRENTRY: width and height (0 means 256), colours, reserved, planes, bits,
        // bytes, offset.
        let side = if *size >= 256 { 0 } else { *size as u8 };
        file.extend_from_slice(&[side, side, 0, 0]);
        file.extend_from_slice(&1u16.to_le_bytes());
        file.extend_from_slice(&32u16.to_le_bytes());
        file.extend_from_slice(&(data.len() as u32).to_le_bytes());
        file.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in &images {
        file.extend_from_slice(data);
    }
    file
}

/// One icon image: a BITMAPINFOHEADER, the BGRA pixels from the bottom row up, and an
/// all-clear AND mask (the alpha channel already says what is transparent).
fn dib(size: u32, rgba: &[u8]) -> Vec<u8> {
    let n = size as usize;
    let mask_row = n.div_ceil(32) * 4;
    let mut out = Vec::with_capacity(40 + n * n * 4 + mask_row * n);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes());
    // The height counts the colour image and the mask.
    out.extend_from_slice(&(2 * size as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&((n * n * 4 + mask_row * n) as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]); // resolution and palette: unused
    for y in (0..n).rev() {
        for x in 0..n {
            let at = (y * n + x) * 4;
            out.extend_from_slice(&[rgba[at + 2], rgba[at + 1], rgba[at], rgba[at + 3]]);
        }
    }
    out.resize(out.len() + mask_row * n, 0);
    out
}

/// The application manifest: runs as the user (never asks for admin), sharp at every
/// display scale, Windows 10 and 11 behaviour, long paths, and the current common controls.
fn manifest_xml() -> String {
    let (major, minor, patch) = version();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity type="win32" name="Seismo" version="{major}.{minor}.{patch}.0" processorArchitecture="*"/>
  <description>Seismo</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#
    )
}

/// A resource script with the icon, the manifest and the version information. Task
/// Manager shows FileDescription as the process name.
fn resource_script(ico: &Path, manifest: &Path) -> String {
    let (major, minor, patch) = version();
    let text = std::env::var("CARGO_PKG_VERSION").expect("cargo sets the version");
    let quoted = |p: &Path| p.display().to_string().replace('\\', "\\\\");
    let mut rc = String::new();
    let _ = writeln!(rc, "#pragma code_page(65001)");
    let _ = writeln!(rc, "1 ICON \"{}\"", quoted(ico));
    // 1 = CREATEPROCESS_MANIFEST_RESOURCE_ID, 24 = RT_MANIFEST.
    let _ = writeln!(rc, "1 24 \"{}\"", quoted(manifest));
    let _ = writeln!(
        rc,
        r#"1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3f
FILEFLAGS 0x0
FILEOS 0x40004
FILETYPE 0x1
FILESUBTYPE 0x0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Seismo"
      VALUE "FileDescription", "Seismo"
      VALUE "FileVersion", "{text}"
      VALUE "InternalName", "seismo"
      VALUE "LegalCopyright", "Copyright (c) 2026 Chetanya Trehan. MIT License."
      VALUE "OriginalFilename", "seismo.exe"
      VALUE "ProductName", "Seismo"
      VALUE "ProductVersion", "{text}"
      VALUE "Comments", "A fast task manager for Windows that remembers what slowed your PC down."
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END"#
    );
    rc
}

/// Runs the Windows SDK resource compiler. `RC` can name it; otherwise the newest one in the
/// Windows 10/11 SDK is used.
fn compile_resources(rc: &Path, res: &Path) {
    let compiler = std::env::var_os("RC")
        .map(PathBuf::from)
        .or_else(find_rc)
        .expect("rc.exe from the Windows SDK is needed to build Seismo (or set RC to its path)");
    let status = Command::new(&compiler)
        .args(["/nologo", "/fo"])
        .arg(res)
        .arg(rc)
        .status()
        .unwrap_or_else(|e| panic!("could not run {}: {e}", compiler.display()));
    assert!(status.success(), "rc.exe failed on {}", rc.display());
}

fn find_rc() -> Option<PathBuf> {
    let host = match std::env::var("HOST").ok()?.split('-').next()? {
        "aarch64" => "arm64",
        "i686" => "x86",
        _ => "x64",
    };
    // Set in a Visual Studio developer prompt.
    if let Some(bin) = std::env::var_os("WindowsSdkVerBinPath") {
        let rc = PathBuf::from(bin).join(host).join("rc.exe");
        if rc.is_file() {
            return Some(rc);
        }
    }
    let base = std::env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"))
        .join(r"Windows Kits\10\bin");
    let mut found: Vec<(Vec<u32>, PathBuf)> = std::fs::read_dir(&base)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let parts: Vec<u32> = name
                .split('.')
                .map(|p| p.parse().ok())
                .collect::<Option<_>>()?;
            let rc = entry.path().join(host).join("rc.exe");
            rc.is_file().then_some((parts, rc))
        })
        .collect();
    found.sort();
    found.pop().map(|(_, rc)| rc)
}
