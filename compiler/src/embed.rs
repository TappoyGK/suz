//! `embed_text`・`embed_bytes` が指すファイルを、検査の前に1回だけ読み取る。
//!
//! 利用元: [`crate::analyze_in`]、[`crate::check`]、[`crate::codegen`]。
//! 主な対象規則: `[embed.path]`、`[embed.limit]`、`[embed.text]`、`[tool.embed]`。

use crate::{Diagnostic, ErrorKind, ast::Location};
use std::{
    collections::{BTreeMap, BTreeSet},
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

/// 読み取ったファイルの内容。UTF-8の検査は読み取りのときに1回だけ行う。
#[derive(Debug)]
pub(crate) enum Contents {
    Text { text: String, chars: u64 },
    Bytes(Vec<u8>),
}

/// 読み取ったファイル。同じファイルを指す埋め込みは、この値を共有する。
#[derive(Debug)]
pub(crate) struct File {
    pub id: usize,
    /// シンボリックリンクを解決する前の、読み取ったファイルのパス。
    pub source: PathBuf,
    pub contents: Contents,
    /// 出力ディレクトリから見たデータファイルのパス（[runtime.embed]）。出力を作るときだけ決める。
    name: std::cell::OnceCell<String>,
    /// `symbol` への変換・テンプレートで共有する内容。最初に使うときに1回だけ作る。
    shared: std::cell::OnceCell<Rc<str>>,
}

impl File {
    pub(crate) fn bytes(&self) -> &[u8] {
        match &self.contents {
            Contents::Text { text, .. } => text.as_bytes(),
            Contents::Bytes(bytes) => bytes,
        }
    }

    /// 内容がUTF-8として正しい場合の `text`。
    pub(crate) fn text(&self) -> Option<&str> {
        match &self.contents {
            Contents::Text { text, .. } => Some(text),
            Contents::Bytes(_) => None,
        }
    }

    /// データファイルのパス。[`assign_names`] で決めた後に使う。
    pub(crate) fn name(&self) -> &str {
        self.name
            .get()
            .expect("data file names are assigned before output")
    }

    /// 内容がUTF-8として正しい場合の、共有できる `text`。
    pub(crate) fn shared_text(&self) -> Option<Rc<str>> {
        let text = self.text()?;
        Some(self.shared.get_or_init(|| text.into()).clone())
    }

    /// 内容がUTF-8として正しい場合の文字数。
    pub(crate) fn chars(&self) -> Option<u64> {
        match &self.contents {
            Contents::Text { chars, .. } => Some(*chars),
            Contents::Bytes(_) => None,
        }
    }
}

/// 内容の64ビットのFNV-1aハッシュと長さから、データファイルの名前を決める。
fn data_name(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("embed/{hash:016x}-{}.bin", bytes.len())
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

/// 出力を作るときに、データファイルの名前を1回だけ決める。ハッシュと長さが同じで内容の違う
/// ファイルは、後に読んだほうへ通し番号を付けて区別する（[runtime.embed]）。
pub(crate) fn assign_names(files: &[Rc<File>]) {
    let mut names: BTreeMap<String, &Rc<File>> = BTreeMap::new();
    for file in files {
        if file.name.get().is_some() {
            continue;
        }
        let mut name = data_name(file.bytes());
        if names
            .get(&name)
            .is_some_and(|other| other.bytes() != file.bytes())
        {
            name = format!("{}-{}.bin", name.trim_end_matches(".bin"), file.id);
        }
        names.entry(name.clone()).or_insert(file);
        let _ = file.name.set(name);
    }
}

/// 1回のコンパイルで読んだディレクトリの項目名。同じディレクトリを走査し直さない。
pub(crate) type Directories = BTreeMap<PathBuf, BTreeSet<Vec<u8>>>;

/// 綴りの各要素が、実在するディレクトリの項目名とバイト単位で一致することを確かめる。
pub(crate) fn locate(
    root: &Path,
    path: &str,
    directories: &mut Directories,
) -> Result<PathBuf, String> {
    let mut current = root.to_path_buf();
    for part in path.split('/') {
        if !directories.contains_key(&current) {
            let entries =
                fs::read_dir(&current).map_err(|e| format!("{}: {e}", current.display()))?;
            let mut names = BTreeSet::new();
            for entry in entries {
                let entry = entry.map_err(|e| format!("{}: {e}", current.display()))?;
                names.insert(entry.file_name().as_encoded_bytes().to_vec());
            }
            directories.insert(current.clone(), names);
        }
        if !directories[&current].contains(part.as_bytes()) {
            return Err(format!("no entry named '{part}' in {}", current.display()));
        }
        current.push(part);
    }
    Ok(current)
}

/// ファイルの大きさの情報を信じず、読み取るバイト数にも上限を適用する。
fn read(path: &Path, limit: u64, expected: u64) -> Result<Option<Vec<u8>>, String> {
    let file = fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // 大きさの情報で確保し、読み終えた内容を複製せずに持つ。
    let mut bytes = Vec::with_capacity(expected.min(limit) as usize);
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
    let mut directories = Directories::new();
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
        let target = locate(root, &item.path, &mut directories).map_err(file_error)?;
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
            let bytes = read(&target, limit, metadata.len())
                .map_err(file_error)?
                .ok_or_else(too_large)?;
            let id = embeds.files.len();
            let contents = match String::from_utf8(bytes) {
                Ok(text) => {
                    let chars = text.chars().count() as u64;
                    Contents::Text { text, chars }
                }
                Err(error) => Contents::Bytes(error.into_bytes()),
            };
            let file = Rc::new(File {
                id,
                source: target.clone(),
                contents,
                name: std::cell::OnceCell::new(),
                shared: std::cell::OnceCell::new(),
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
    if !item.text || file.text().is_some() {
        return Ok(());
    }
    let offset = std::str::from_utf8(file.bytes())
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
