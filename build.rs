use std::{env, fs, path::PathBuf, process::Command};

// Rasterize the Ethernet jack on a 32-unit grid with 8x supersampling.
fn pixel(x: f32, y: f32, small: bool) -> [u32; 4] {
    let x = (x - 16.).abs();
    let dx = (x - 10.).max(0.);
    let dy = ((y - 16.).abs() - 10.).max(0.);
    if dx * dx + dy * dy > 25. {
        return [0; 4];
    }
    let white = if small {
        (x < 10.
            && (8.0..20.).contains(&y)
            && (x >= 8.
                || y < 10.
                || (y >= 18. && x >= 4.)
                || (y < 14. && ((2.0..4.).contains(&x) || (6.0..7.).contains(&x)))))
            || (x < 6. && (20.0..24.).contains(&y) && (x >= 4. || y >= 22.))
    } else {
        (x < 10.
            && (8.0..19.).contains(&y)
            && (x >= 8.
                || y < 10.
                || (y >= 17. && x >= 5.)
                || (y < 14. && ((1.0..3.).contains(&x) || (5.0..7.).contains(&x)))))
            || (x < 7. && (19.0..21.).contains(&y) && (x >= 5. || y >= 20. && x >= 3.))
            || (x < 5. && (21.0..24.).contains(&y) && (x >= 3. || y >= 22.))
    };
    if white {
        [255; 4]
    } else {
        [0, 168, 75, 255]
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let sizes = [16usize, 20, 24, 32, 40, 48, 64, 128, 256];
    let mut ico = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut images = Vec::new();
    for n in sizes {
        let mut rgba = Vec::new();
        for y in 0..n {
            for x in 0..n {
                let mut sum = [0u32; 4];
                let pos = |v: usize| (v as f32 + 0.5) * 4. / n as f32;
                for i in 0..64 {
                    let p = pixel(pos(x * 8 + i % 8), pos(y * 8 + i / 8), n <= 20);
                    for c in 0..4 {
                        sum[c] += p[c];
                    }
                }
                for c in 0..3 {
                    rgba.push((sum[c] * 255 / sum[3].max(1)) as u8);
                }
                rgba.push(((sum[3] + 32) / 64) as u8);
            }
        }
        if n == 64 {
            fs::write(out.join("icon.rgba"), &rgba).unwrap();
        }
        let offset = 6 + sizes.len() * 16 + images.len();
        let mask_stride = n.div_ceil(32) * 4;
        let len = 40 + rgba.len() + n * mask_stride;
        ico.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((len as u32).to_le_bytes());
        ico.extend((offset as u32).to_le_bytes());
        for word in [40, n, n * 2, 0x200001, 0, rgba.len(), 0, 0, 0, 0] {
            images.extend((word as u32).to_le_bytes());
        }
        let mut mask = vec![0u8; n * mask_stride];
        for (y, row) in rgba.chunks_exact(n * 4).rev().enumerate() {
            for (x, p) in row.chunks_exact(4).enumerate() {
                images.extend([p[2], p[1], p[0], p[3]]);
                if p[3] == 0 {
                    mask[y * mask_stride + x / 8] |= 128 >> (x % 8);
                }
            }
        }
        images.extend(mask);
    }
    ico.extend(images);
    fs::write(out.join("ethernet.ico"), ico).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let numbers = version.replace('.', ",");
    let arch = if env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "x86" {
        "x86"
    } else {
        "x64"
    };
    let resources = format!(
        r#"1 ICON "ethernet.ico"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0
FILEOS 0x40004L
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "041604B0"
    BEGIN
      VALUE "ProductName", "Dispositivos Ethernet\0"
      VALUE "FileDescription", "Dispositivos Ethernet {arch}\0"
      VALUE "FileVersion", "{version}\0"
      VALUE "ProductVersion", "{version}\0"
      VALUE "OriginalFilename", "DispositivosEthernet-{version}-{arch}.exe\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0416, 1200
  END
END
"#
    );
    fs::write(out.join("icon.rc"), resources).unwrap();
    let msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
    let format = if env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "x86" {
        "pe-i386"
    } else {
        "pe-x86-64"
    };
    let (tool, args, obj) = if msvc {
        (
            "rc.exe",
            &["/nologo", "/foicon.res", "icon.rc"][..],
            "icon.res",
        )
    } else {
        (
            "windres.exe",
            &["-F", format, "icon.rc", "icon.o"][..],
            "icon.o",
        )
    };
    assert!(Command::new(tool)
        .current_dir(&out)
        .args(args)
        .status()
        .unwrap()
        .success());
    println!("cargo:rustc-link-arg={}", out.join(obj).display());
}
