//! Windows build resources, generated offline with the same artwork as the app.
//! The standalone GNU toolchain has no windres. Use Windows' resource converter
//! on a standard .res stream instead of depending on an installed Windows SDK.
use super::brand;
use std::{env, fs, path::PathBuf, process::Command};

fn words(dst: &mut Vec<u8>, data: &[u16]) {
    dst.extend(data.iter().flat_map(|v| v.to_le_bytes()));
}
fn wide(dst: &mut Vec<u8>, s: &str) {
    dst.extend(s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
}
fn align(dst: &mut Vec<u8>) {
    dst.resize(dst.len().next_multiple_of(4), 0);
}

// A VS_VERSIONINFO node. Text lengths are WCHAR counts; binary lengths are bytes.
fn node(dst: &mut Vec<u8>, key: &str, len: u16, text: bool, contents: impl FnOnce(&mut Vec<u8>)) {
    align(dst);
    let start = dst.len();
    words(dst, &[0, len, text as u16]);
    wide(dst, key);
    align(dst);
    contents(dst);
    let size = u16::try_from(dst.len()-start).unwrap();
    dst[start..start+2].copy_from_slice(&size.to_le_bytes());
}

fn version() -> Vec<u8> {
    let mut data = vec![];
    let v = env!("CARGO_PKG_VERSION");
    let major: u32 = env!("CARGO_PKG_VERSION_MAJOR").parse().unwrap();
    let minor: u32 = env!("CARGO_PKG_VERSION_MINOR").parse().unwrap();
    let patch: u32 = env!("CARGO_PKG_VERSION_PATCH").parse().unwrap();
    let (high, low) = ((major << 16) | minor, patch << 16);
    node(&mut data, "VS_VERSION_INFO", 52, false, |d| {
        let info = [0xFEEF04BD, 0x10000, high, low, high, low, 63, 0, 0x40004, 1, 0, 0, 0];
        d.extend(info.into_iter().flat_map(u32::to_le_bytes));
        node(d, "StringFileInfo", 0, true, |d| {
            node(d, "041204B0", 0, true, |d| {
                for (key, value) in [
                    ("CompanyName",brand::TEAM), ("Author",brand::AUTHOR),
                    ("ProductName",brand::NAME), ("FileDescription",env!("CARGO_PKG_DESCRIPTION")),
                    ("FileVersion",v), ("ProductVersion",v), ("OriginalFilename","Click for Keeps.exe"),
                    ("InternalName",brand::NAME), ("Comments",&format!("{} · {}",brand::BYLINE,brand::PROJECT)),
                ] {
                    node(d, key, value.encode_utf16().count() as u16+1, true, |d| wide(d,value));
                }
            });
        });
        node(d, "VarFileInfo", 0, true, |d| {
            node(d, "Translation", 4, false, |d| words(d, &[0x0412,1200]));
        });
    });
    data
}

fn resource(dst: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    align(dst);
    dst.extend((data.len() as u32).to_le_bytes());
    words(dst, &[32,0, 0xffff,kind, 0xffff,id, 0,0,
        if kind==0 {0} else {0x30}, 0, 0,0, 0,0]);
    dst.extend(data);
}

fn resources() -> Vec<u8> {
    let mut res = vec![];
    resource(&mut res, 0, 0, &[]);
    resource(&mut res, 16, 1, &version());
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let mut group = vec![];
    words(&mut group, &[0,1,sizes.len() as u16]);
    for (index,n) in sizes.into_iter().enumerate() {
        let id = index as u16 + 1;
        let mut dib = vec![];
        // BITMAPINFOHEADER + bottom-up BGRA and a DWORD-aligned AND mask.
        let header = [40,n,n*2,0x00200001,0,n*n*4,0,0,0,0];
        dib.extend(header.into_iter().flat_map(u32::to_le_bytes));
        let pitch = n.div_ceil(32) as usize * 4;
        let mut mask = vec![0; pitch*n as usize];
        for (y,row) in brand::mark(n).chunks_exact(n as usize*4).rev().enumerate() {
            for (x,c) in row.chunks_exact(4).enumerate() {
                dib.extend([c[2],c[1],c[0],c[3]]);
                if c[3]==0 { mask[y*pitch+x/8] |= 0x80 >> (x%8); }
            }
        }
        dib.extend(mask);
        resource(&mut res, 3, id, &dib);
        group.extend([n as u8,n as u8,0,0]);
        words(&mut group, &[1,32]);
        group.extend((dib.len() as u32).to_le_bytes());
        words(&mut group, &[id]);
    }
    resource(&mut res, 14, 1, &group);
    align(&mut res);
    res
}

pub fn install() {
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let res = dir.join("click-for-keeps.res");
    let obj = dir.join("click-for-keeps.obj");
    fs::write(&res, resources()).unwrap();
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg={}",res.display());
        return;
    }
    let framework = PathBuf::from(env::var_os("WINDIR").unwrap_or_default()).join("Microsoft.NET");
    let machine = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "x86_64"=>"X64", "x86"=>"X86", "aarch64"=>"ARM64", _=>panic!("unsupported Windows target"),
    };
    let exe = ["Framework64", "Framework"].iter()
        .map(|sub|framework.join(sub).join("v4.0.30319/cvtres.exe")).find(|p|p.is_file());
    let status = match exe {
        Some(path) => Command::new(path).arg("/NOLOGO").arg(format!("/MACHINE:{machine}"))
            .arg(format!("/OUT:{}",obj.display())).arg(&res).status(),
        None => Command::new("windres").args(["-J","res","-O","coff"]).arg(&res).arg(&obj).status(),
    }.expect("Install cvtres or windres to build the Windows branding resources");
    assert!(status.success(), "Could not build Windows branding resources");
    println!("cargo:rustc-link-arg={}",obj.display());
}
