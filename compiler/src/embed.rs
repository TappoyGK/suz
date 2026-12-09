//! `embed_text`・`embed_bytes` が指すファイルを、検査の前に1回だけ読み取る。
//!
//! 利用元: [`crate::analyze_in`]、[`crate::check`]、[`crate::codegen`]。
//! 主な対象規則: `[embed.path]`、`[embed.limit]`、`[embed.text]`、`[tool.embed]`。

use crate::{Diagnostic, ErrorKind, ast::Location};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    rc::Rc,
};

/// 埋め込める内容の最大のバイト数。`len_t` の最大値である。
pub(crate) const LIMIT: u64 = (1 << 31) - 1;

/// 構文解析で見つけた埋め込みの式。
#[derive(Clone, Debug)]
pub(crate) struct Use {
    pub path: String,
    pub text: bool,
    pub location: Location,
}

/// 読み取ったファイルの内容。同じファイルを指す埋め込みは、この値を共有する。
#[derive(Debug)]
pub(crate) struct File {
    pub id: usize,
    /// シンボリックリンクを解決する前の、読み取ったファイルのパス。
    pub source: PathBuf,
    pub bytes: Rc<[u8]>,
    /// 内容がUTF-8として正しい場合の文字数。
    pub chars: Option<u64>,
}

/// パスの綴りから、読み取った内容を引く表。
#[derive(Clone, Debug, Default)]
pub(crate) struct Embeds {
    pub paths: BTreeMap<String, Rc<File>>,
    pub files: Vec<Rc<File>>,
}

impl Embeds {
    pub(crate) fn get(&self, path: &str) -> Option<Rc<File>> {
        self.paths.get(path).cloned()
    }
}

fn failure(location: Location, rule: &'static str, message: String) -> Diagnostic {
    location.error(
        ErrorKind::InvalidSource,
        crate::DiagnosticMessage {
            rule,
            text: message,
        },
    )
}

/// 綴りの各要素が、実在するディレクトリの項目名とバイト単位で一致することを確かめる。
fn locate(root: &Path, path: &str) -> Result<PathBuf, String> {
    let mut current = root.to_path_buf();
    for part in path.split('/') {
        let entries = fs::read_dir(&current).map_err(|e| format!("{}: {e}", current.display()))?;
        let mut found = false;
        for entry in entries {
            let entry = entry.map_err(|e| format!("{}: {e}", current.display()))?;
            if entry.file_name().as_encoded_bytes() == part.as_bytes() {
                found = true;
                break;
            }
        }
        if !found {
            return Err(format!("no entry named '{part}' in {}", current.display()));
        }
        current.push(part);
    }
    Ok(current)
}

/// ファイルの大きさの情報を信じず、読み取るバイト数にも上限を適用する。
fn read(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, String> {
    let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((bytes.len() as u64 <= limit).then_some(bytes))
}

/// 埋め込みをソースの位置の順に解決する。同じファイルは1回だけ読み、内容を共有する。
pub(crate) fn resolve(uses: &[Use], root: Option<&Path>, limit: u64) -> Result<Embeds, Diagnostic> {
    let mut uses: Vec<&Use> = uses.iter().collect();
    uses.sort_by_key(|u| (u.location.line, u.location.column));
    let mut embeds = Embeds::default();
    let mut identities: BTreeMap<(u64, u64), Rc<File>> = BTreeMap::new();
    for item in uses {
        if let Some(file) = embeds.paths.get(&item.path) {
            check_text(item, file)?;
            continue;
        }
        let Some(root) = root else {
            return Err(failure(
                item.location,
                "embed.base",
                "embedding a file requires the directory of the source file".into(),
            ));
        };
        let file_error = |message: String| failure(item.location, "embed.file", message);
        let target = locate(root, &item.path).map_err(file_error)?;
        let metadata =
            fs::metadata(&target).map_err(|e| file_error(format!("{}: {e}", target.display())))?;
        if !metadata.is_file() {
            return Err(file_error(format!(
                "not a regular file: {}",
                target.display()
            )));
        }
        let identity = {
            use std::os::unix::fs::MetadataExt;
            (metadata.dev(), metadata.ino())
        };
        let file = if let Some(file) = identities.get(&identity) {
            file.clone()
        } else {
            let too_large = || {
                failure(
                    item.location,
                    "embed.limit",
                    format!("embedded file exceeds {limit} bytes: {}", target.display()),
                )
            };
            if metadata.len() > limit {
                return Err(too_large());
            }
            let bytes = read(&target, limit)
                .map_err(file_error)?
                .ok_or_else(too_large)?;
            let chars = std::str::from_utf8(&bytes)
                .ok()
                .map(|text| text.chars().count() as u64);
            let file = Rc::new(File {
                id: embeds.files.len(),
                source: target.clone(),
                bytes: bytes.into(),
                chars,
            });
            embeds.files.push(file.clone());
            identities.insert(identity, file.clone());
            file
        };
        check_text(item, &file)?;
        embeds.paths.insert(item.path.clone(), file);
    }
    Ok(embeds)
}

fn check_text(item: &Use, file: &File) -> Result<(), Diagnostic> {
    if !item.text || file.chars.is_some() {
        return Ok(());
    }
    let offset = std::str::from_utf8(&file.bytes)
        .err()
        .map_or(0, |e| e.valid_up_to());
    Err(failure(
        item.location,
        "embed.text",
        format!(
            "embedded text is not valid UTF-8 at byte {offset}: {}",
            item.path
        ),
    ))
}
