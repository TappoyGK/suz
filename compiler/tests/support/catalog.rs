use super::{
    Outcome, Result, Source,
    cases::valid_id,
    extract,
    markdown::{fence, heading, number, table_cells, table_separator, unique},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

pub fn load(docs: &Path) -> Result<BTreeMap<String, Source>> {
    let index = docs.join("spec-cases.md");
    let index =
        fs::read_to_string(&index).map_err(|error| format!("{}: {error}", index.display()))?;
    let directory = docs.join("spec-cases");
    let mut paths = fs::read_dir(&directory)
        .map_err(|error| format!("{}: {error}", directory.display()))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|error| format!("{}: {error}", directory.display()))?;
    paths.retain(|path| path.extension().is_some_and(|extension| extension == "md"));
    paths.sort();
    let mut sources = BTreeMap::new();
    for path in paths {
        let markdown =
            fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let cases = extract(&markdown).map_err(|error| format!("{}: {error}", path.display()))?;
        for (id, source) in cases {
            if sources.insert(id.clone(), source).is_some() {
                return Err(format!(
                    "{}: duplicate ID across files: {id}",
                    path.display()
                ));
            }
        }
    }
    validate_inventory(&index, &sources)?;
    Ok(sources)
}

// 目次表（件数）と結果別件数表（件数・設定分）、および欠番一覧を実際の例と照合する。
pub fn validate_inventory(markdown: &str, sources: &BTreeMap<String, Source>) -> Result<()> {
    let mut groups = BTreeMap::<&str, usize>::new();
    for id in sources.keys() {
        *groups.entry(id.split_once('-').unwrap().0).or_default() += 1;
    }
    validate_count_table(
        markdown,
        2,
        "目次と件数",
        &["分野", "ID接頭辞", "対応する仕様", "件数"],
        |row| {
            row[1]
                .strip_prefix('`')
                .and_then(|s| s.strip_suffix('`'))
                .ok_or_else(|| "invalid inventory prefix".into())
        },
        &groups,
    )?;

    const COMPARISON: &str = "診断設定の比較";
    let mut outcomes: BTreeMap<_, (usize, usize)> =
        [Outcome::Exit, Outcome::CompileError, Outcome::Panic]
            .iter()
            .map(|outcome| (outcome.inventory_name(), (0, 0)))
            .chain([(COMPARISON, (0, 0))])
            .collect();
    for source in sources.values() {
        let category = if source.runs.len() > 1 {
            COMPARISON
        } else {
            source.runs[0].result.inventory_name()
        };
        let entry = outcomes.get_mut(category).unwrap();
        entry.0 += 1;
        entry.1 += source.runs.len();
    }
    validate_outcome_table(markdown, &outcomes)?;
    for id in retired_ids(markdown)? {
        let (prefix, _) = split_id(&id)?;
        if !groups.contains_key(prefix) {
            return Err(format!("unknown retired ID prefix: {id}"));
        }
        if sources.contains_key(&id) {
            return Err(format!("reused retired ID: {id}"));
        }
    }
    Ok(())
}

/// コードブロック外のATX見出しから対象節を一意に特定し、その節内の唯一の表の行を取り出す。
/// 同じ見出しの重複や、表の後に置かれた追加の表行はエラーとする。
fn section_table<'a>(
    markdown: &'a str,
    target_level: usize,
    target_title: &str,
    header: &[&str],
    label: &str,
) -> Result<Vec<Vec<&'a str>>> {
    let mut open_fence: Option<(u8, usize)> = None;
    let mut found_section: Option<Vec<&'a str>> = None;
    let mut in_target = false;
    for line in markdown.lines() {
        if let Some((marker, length)) = open_fence {
            if let Some((closing_marker, closing_length, tail)) = fence(line)
                && closing_marker == marker
                && closing_length >= length
                && tail.trim().is_empty()
            {
                open_fence = None;
            }
            continue;
        }
        if let Some((marker, length, _)) = fence(line) {
            open_fence = Some((marker, length));
            if in_target {
                // 節内でコードブロックが始まったら表が切れた扱いとし、後続の表行を別表として検出する。
                found_section.as_mut().unwrap().push("");
            }
            continue;
        }
        if let Some((level, title)) = heading(line) {
            in_target = false;
            if level == target_level && title == target_title {
                if found_section.is_some() {
                    return Err(format!("duplicate {label} section"));
                }
                found_section = Some(Vec::new());
                in_target = true;
            }
            continue;
        }
        if in_target {
            found_section.as_mut().unwrap().push(line);
        }
    }
    if open_fence.is_some() {
        return Err("unclosed fence".into());
    }
    let lines = found_section.ok_or_else(|| format!("missing {label} section"))?;
    let mut i = 0;
    while i < lines.len() && !lines[i].trim_start().starts_with('|') {
        i += 1;
    }
    let header_line = lines
        .get(i)
        .ok_or_else(|| format!("missing {label} table"))?;
    reject_indented_table_row(header_line, label)?;
    if table_cells(header_line, header.len())? != header {
        return Err(format!("invalid {label} header"));
    }
    i += 1;
    if let Some(sep_line) = lines.get(i) {
        reject_indented_table_row(sep_line, label)?;
    }
    table_separator(&lines, &mut i, header.len())?;
    let mut rows = Vec::new();
    while i < lines.len() && lines[i].trim_start().starts_with('|') {
        reject_indented_table_row(lines[i], label)?;
        let cells = table_cells(lines[i], header.len())?;
        if is_separator_cells(&cells) {
            return Err(format!("duplicate table separator in {label} table"));
        }
        rows.push(cells);
        i += 1;
    }
    if lines[i..]
        .iter()
        .any(|line| line.trim_start().starts_with('|'))
    {
        return Err(format!("unexpected table row after {label} table"));
    }
    Ok(rows)
}

fn reject_indented_table_row(line: &str, label: &str) -> Result<()> {
    if !line.starts_with('|') && line.trim_start().starts_with('|') {
        return Err(format!("indented table row in {label} table"));
    }
    Ok(())
}

fn is_separator_cells(cells: &[&str]) -> bool {
    cells.iter().all(|c| {
        let dashes = c.trim_matches(':');
        dashes.len() >= 3 && dashes.bytes().all(|b| b == b'-')
    })
}

pub fn retired_ids(markdown: &str) -> Result<BTreeSet<String>> {
    let rows = section_table(
        markdown,
        2,
        "欠番一覧",
        &["欠番ID", "移管先テスト"],
        "retired IDs",
    )?;
    let mut retired = BTreeSet::new();
    for row in rows {
        if row[1].is_empty() {
            return Err("empty retired ID destination".into());
        }
        for token in row[0].split('・') {
            if let Some((start, end)) = token.split_once('〜') {
                let start = parse_retired_id(start)?;
                let end = parse_retired_id(end)?;
                let (start_prefix, start_num) = split_id(start)?;
                let (end_prefix, end_num) = split_id(end)?;
                if start_prefix != end_prefix || start_num >= end_num {
                    return Err(format!("invalid retired ID range: {token}"));
                }
                for n in start_num..=end_num {
                    let id = format!("{start_prefix}-{n:03}");
                    if !retired.insert(id.clone()) {
                        return Err(format!("duplicate retired ID: {id}"));
                    }
                }
            } else {
                let id = parse_retired_id(token)?;
                if !retired.insert(id.to_owned()) {
                    return Err(format!("duplicate retired ID: {id}"));
                }
            }
        }
    }
    Ok(retired)
}

fn parse_retired_id(token: &str) -> Result<&str> {
    let id = token
        .strip_prefix('`')
        .and_then(|s| s.strip_suffix('`'))
        .ok_or_else(|| format!("invalid retired ID token: {token}"))?;
    if !valid_id(id) {
        return Err(format!("invalid retired ID: {id}"));
    }
    Ok(id)
}

fn split_id(id: &str) -> Result<(&str, u16)> {
    let (prefix, num_str) = id
        .split_once('-')
        .ok_or_else(|| format!("invalid ID: {id}"))?;
    let num = num_str
        .parse::<u16>()
        .map_err(|_| format!("invalid ID number: {id}"))?;
    Ok((prefix, num))
}

pub fn next_ids(docs: &Path, target_prefix: Option<&str>) -> Result<Vec<String>> {
    let sources = load(docs)?;
    let index = fs::read_to_string(docs.join("spec-cases.md"))
        .map_err(|error| format!("spec-cases.md: {error}"))?;
    let retired = retired_ids(&index)?;
    let mut max_by_prefix = BTreeMap::<String, u16>::new();
    for id in sources.keys().chain(&retired) {
        let (prefix, num) = split_id(id)?;
        let entry = max_by_prefix.entry(prefix.to_owned()).or_default();
        if num > *entry {
            *entry = num;
        }
    }
    let format_next = |prefix: &str, max: u16| -> Result<String> {
        let next_num = max + 1;
        if next_num > 999 {
            return Err(format!("ID number overflow for prefix: {prefix}"));
        }
        Ok(format!("{prefix}-{next_num:03}"))
    };
    if let Some(prefix) = target_prefix {
        let max = max_by_prefix
            .get(prefix)
            .copied()
            .ok_or_else(|| format!("unknown prefix: {prefix}"))?;
        Ok(vec![format_next(prefix, max)?])
    } else {
        max_by_prefix
            .into_iter()
            .map(|(prefix, max)| format_next(&prefix, max))
            .collect()
    }
}

fn validate_count_table<'a>(
    markdown: &'a str,
    level: usize,
    title: &str,
    header: &[&str],
    key: impl Fn(&[&'a str]) -> Result<&'a str>,
    actual: &BTreeMap<&str, usize>,
) -> Result<()> {
    let rows = section_table(markdown, level, title, header, "inventory")?;
    let mut declared = BTreeMap::new();
    let mut total: Option<(usize, usize)> = None;
    let row_count = rows.len();
    for (idx, row) in rows.into_iter().enumerate() {
        let count = number::<usize>(row[header.len() - 1])?;
        if row[0] == "合計" {
            if row[1..row.len() - 1].iter().any(|cell| !cell.is_empty()) {
                return Err("invalid inventory total".into());
            }
            unique(&mut total, (count, idx), "inventory total")?;
        } else if declared.insert(key(&row)?, count).is_some() {
            return Err("duplicate inventory category".into());
        }
    }
    let (total, total_idx) = total.ok_or("missing inventory total row")?;
    if total_idx + 1 != row_count {
        return Err("inventory total must be the last row".into());
    }
    if &declared != actual || total != actual.values().sum() {
        return Err("inventory and cases disagree".into());
    }
    Ok(())
}

fn validate_outcome_table(markdown: &str, actual: &BTreeMap<&str, (usize, usize)>) -> Result<()> {
    let header = ["結果", "件数", "設定分"];
    let rows = section_table(markdown, 3, "結果別件数", &header, "inventory")?;
    let mut declared = BTreeMap::new();
    let mut total: Option<((usize, usize), usize)> = None;
    let row_count = rows.len();
    for (idx, row) in rows.into_iter().enumerate() {
        let cases = number::<usize>(row[1])?;
        let runs = number::<usize>(row[2])?;
        if row[0] == "合計" {
            unique(&mut total, ((cases, runs), idx), "inventory total")?;
        } else {
            if !actual.contains_key(row[0]) {
                return Err(format!("unknown outcome category: {}", row[0]));
            }
            if declared.insert(row[0], (cases, runs)).is_some() {
                return Err("duplicate inventory category".into());
            }
        }
    }
    let (total, total_idx) = total.ok_or("missing inventory total row")?;
    if total_idx + 1 != row_count {
        return Err("inventory total must be the last row".into());
    }
    let expected_cases: usize = actual.values().map(|(cases, _)| *cases).sum();
    let expected_runs: usize = actual.values().map(|(_, runs)| *runs).sum();
    if &declared != actual || total != (expected_cases, expected_runs) {
        return Err("inventory and cases disagree".into());
    }
    Ok(())
}
