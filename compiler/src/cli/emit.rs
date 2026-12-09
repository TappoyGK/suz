//! 生成Cと同梱ランタイムを出力ディレクトリへ配置する。公開前の一時領域と環境ファイルの選択を扱う。
//!
//! 利用元: [`crate::cli`]、[`crate::cli::native`]。
//! 主な対象規則: `[tool.environment]`、`[tool.output]`、`[tool.publish-output]`。

use super::{Failure, Result, assets, output::StagedDirectory};
use std::{fs, path::Path};

pub fn emit(
    c: &str,
    files: &[suz::EmbeddedFile],
    destination: &Path,
    environment: Option<&Path>,
    foreign: &super::foreign::ForeignOptions,
) -> Result<()> {
    let failure = |error| {
        Failure::tool(
            2,
            "tool.publish-output",
            format!("{}: {error}", destination.display()),
        )
    };
    match fs::symlink_metadata(destination) {
        Ok(_) => {
            return Err(Failure::tool(
                2,
                "tool.output",
                format!("output path already exists: {}", destination.display()),
            ));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(failure(e)),
    }
    let environment = environment
        .map(|path| {
            fs::read(path).map_err(|e| {
                Failure::tool(2, "tool.environment", format!("{}: {e}", path.display()))
            })
        })
        .transpose()?;
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staged = StagedDirectory::new(parent).map_err(failure)?;
    unpack(c, files, staged.path(), environment.as_deref()).map_err(failure)?;
    if !foreign.args.is_empty() {
        let script = staged.path().join("scripts/build-c.sh");
        let bytes = fs::read(&script).map_err(failure)?;
        let marker = b"ffi_args=()";
        let start = bytes
            .windows(marker.len())
            .position(|w| w == marker)
            .expect("bundled FFI argument marker");
        let mut updated = bytes[..start].to_vec();
        updated.extend(foreign.script_assignment());
        updated.extend_from_slice(&bytes[start + marker.len()..]);
        fs::write(script, updated).map_err(failure)?;
    }
    staged.publish(destination).map_err(failure)
}

pub fn unpack(
    c: &str,
    files: &[suz::EmbeddedFile],
    directory: &Path,
    environment: Option<&[u8]>,
) -> std::io::Result<()> {
    // 生成Cが `#embed` で読むデータを、元ファイルに依存せず出力ディレクトリへ複製する。
    for file in files {
        let target = directory.join(&file.path);
        fs::create_dir_all(target.parent().unwrap())?;
        // 同じ名前で内容の違うデータを黙って上書きしない（[runtime.embed]）。
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(mut created) => std::io::Write::write_all(&mut created, file.bytes())?,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if fs::read(&target)? != file.bytes() {
                    return Err(std::io::Error::other(format!(
                        "{} already exists with different contents",
                        target.display()
                    )));
                }
            }
            Err(error) => return Err(error),
        }
    }
    for &(name, bytes) in assets::FILES {
        let target = directory.join(name);
        fs::create_dir_all(target.parent().unwrap())?;
        let bytes = if name == "runtime/suz_env.c" {
            environment.unwrap_or(bytes)
        } else {
            bytes
        };
        fs::write(&target, bytes)?;
        #[cfg(unix)]
        if name == "scripts/build-c.sh" {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&target, fs::Permissions::from_mode(0o755))?;
        }
    }
    fs::write(directory.join("program.c"), c)?;
    Ok(())
}
