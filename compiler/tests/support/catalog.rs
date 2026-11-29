use super::{
    Outcome, Result, Source,
    cases::valid_id,
    extract,
    markdown::{
        FenceStep, heading, is_separator_cells, number, step_fence, table_cells, table_separator,
        unique,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

pub fn load(docs: &Path) -> Result<BTreeMap<String, Source>> {
    let index_path = docs.join("spec-cases.md");
    let index = fs::read_to_string(&index_path)
        .map_err(|error| format!("{}: {error}", index_path.display()))?;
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
    validate_inventory(&index, &sources)
        .map_err(|error| format!("{}: {error}", index_path.display()))?;
    Ok(sources)
}

// 目次と件数の表、結果別件数の表、および欠番一覧を実際の例と照合する。
pub fn validate_inventory(markdown: &str, sources: &BTreeMap<String, Source>) -> Result<()> {
    let (declared_index, declared_total) = parse_index_table(markdown)?;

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

    let retired = retired_ids(markdown)?;
    let mut expected_groups = BTreeMap::<&str, usize>::new();
    for id in sources.keys() {
        *expected_groups
            .entry(id.split_once('-').unwrap().0)
            .or_default() += 1;
    }
    for id in &retired {
        let (prefix, _) = split_id(id).map_err(|e| format!("retired IDs: {e}"))?;
        if !declared_index.contains_key(prefix) {
            return Err(format!("retired IDs: unknown retired ID prefix: {id}"));
        }
        if sources.contains_key(id) {
            return Err(format!("retired IDs: reused retired ID: {id}"));
        }
        expected_groups.entry(prefix).or_insert(0);
    }

    for (&prefix, &count) in &declared_index {
        match expected_groups.get(prefix) {
            None => {
                return Err(format!(
                    "index: unexpected prefix `{prefix}` (declared {count}, actual 0)"
                ));
            }
            Some(&actual_count) if actual_count != count => {
                return Err(format!(
                    "index: count mismatch for `{prefix}` (declared {count}, actual {actual_count})"
                ));
            }
            Some(_) => {}
        }
    }
    for (&prefix, &actual_count) in &expected_groups {
        if !declared_index.contains_key(prefix) {
            return Err(format!(
                "index: missing prefix `{prefix}` (actual {actual_count})"
            ));
        }
    }
    let expected_total: usize = expected_groups.values().sum();
    if declared_total != expected_total {
        return Err(format!(
            "index: total mismatch (declared {declared_total}, actual {expected_total})"
        ));
    }
    Ok(())
}

/// コードブロック外のATX見出しから対象節を一意に特定し、その節内の唯一の表の行を取り出す。
/// 同じ見出しの重複や、表の後に置かれた追加の表の行はエラーとする。
fn section_table<'a>(
    markdown: &'a str,
    target_level: usize,
    target_title: &str,
    header: &[&str],
    label: &str,
) -> Result<Vec<Vec<&'a str>>> {
    let ctx = |msg: String| format!("{label}: {msg}");
    let mut open_fence: Option<(u8, usize)> = None;
    let mut found_section: Option<Vec<&'a str>> = None;
    let mut in_target = false;
    for line in markdown.lines() {
        match step_fence(&mut open_fence, line) {
            FenceStep::Opened => {
                if in_target {
                    // 節内でコードブロックが始まったら表が切れた扱いとし、後続の表の行を別表として検出する。
                    found_section.as_mut().unwrap().push("");
                }
                continue;
            }
            FenceStep::Inside | FenceStep::Closed => continue,
            FenceStep::Outside => {}
        }
        if let Some((level, title)) = heading(line) {
            in_target = false;
            if level == target_level && title == target_title {
                if found_section.is_some() {
                    return Err(format!("{label}: duplicate section"));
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
        return Err(format!("{label}: unclosed fence"));
    }
    let lines = found_section.ok_or_else(|| format!("{label}: missing section"))?;
    let mut i = 0;
    while i < lines.len() && !lines[i].trim_start().starts_with('|') {
        i += 1;
    }
    let header_line = lines
        .get(i)
        .ok_or_else(|| format!("{label}: missing table"))?;
    reject_indented_table_row(header_line, label)?;
    if table_cells(header_line, header.len()).map_err(ctx)? != header {
        return Err(format!("{label}: invalid header"));
    }
    i += 1;
    if let Some(sep_line) = lines.get(i) {
        reject_indented_table_row(sep_line, label)?;
    }
    table_separator(&lines, &mut i, header.len()).map_err(ctx)?;
    let mut rows = Vec::new();
    while i < lines.len() && lines[i].trim_start().starts_with('|') {
        reject_indented_table_row(lines[i], label)?;
        let cells = table_cells(lines[i], header.len()).map_err(ctx)?;
        if is_separator_cells(&cells) {
            return Err(format!("{label}: duplicate table separator"));
        }
        rows.push(cells);
        i += 1;
    }
    if lines[i..]
        .iter()
        .any(|line| line.trim_start().starts_with('|'))
    {
        return Err(format!("{label}: unexpected table row after table"));
    }
    Ok(rows)
}

fn reject_indented_table_row(line: &str, label: &str) -> Result<()> {
    if !line.starts_with('|') && line.trim_start().starts_with('|') {
        return Err(format!("{label}: indented table row"));
    }
    Ok(())
}

pub fn retired_ids(markdown: &str) -> Result<BTreeSet<String>> {
    const LABEL: &str = "retired IDs";
    let rows = section_table(markdown, 2, "欠番一覧", &["欠番ID", "移管先テスト"], LABEL)?;
    let mut retired = BTreeSet::new();
    for row in rows {
        if row[1].is_empty() {
            return Err(format!("{LABEL}: empty destination"));
        }
        for token in row[0].split('・') {
            if let Some((start, end)) = token.split_once('〜') {
                let start = parse_retired_id(start, LABEL)?;
                let end = parse_retired_id(end, LABEL)?;
                let (start_prefix, start_num) =
                    split_id(start).map_err(|e| format!("{LABEL}: {e}"))?;
                let (end_prefix, end_num) = split_id(end).map_err(|e| format!("{LABEL}: {e}"))?;
                if start_prefix != end_prefix || start_num >= end_num {
                    return Err(format!("{LABEL}: invalid retired ID range: {token}"));
                }
                for n in start_num..=end_num {
                    let id = format!("{start_prefix}-{n:03}");
                    if !retired.insert(id.clone()) {
                        return Err(format!("{LABEL}: duplicate retired ID: {id}"));
                    }
                }
            } else {
                let id = parse_retired_id(token, LABEL)?;
                if !retired.insert(id.to_owned()) {
                    return Err(format!("{LABEL}: duplicate retired ID: {id}"));
                }
            }
        }
    }
    Ok(retired)
}

fn parse_retired_id<'a>(token: &'a str, label: &str) -> Result<&'a str> {
    let id = token
        .strip_prefix('`')
        .and_then(|s| s.strip_suffix('`'))
        .ok_or_else(|| format!("{label}: invalid retired ID token: {token}"))?;
    if !valid_id(id) {
        return Err(format!("{label}: invalid retired ID: {id}"));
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
    let index_path = docs.join("spec-cases.md");
    let index = fs::read_to_string(&index_path)
        .map_err(|error| format!("{}: {error}", index_path.display()))?;
    let retired =
        retired_ids(&index).map_err(|error| format!("{}: {error}", index_path.display()))?;
    let mut max_by_prefix = BTreeMap::<String, u16>::new();
    for id in sources.keys().chain(&retired) {
        let (prefix, num) = split_id(id)?;
        let entry = max_by_prefix.entry(prefix.to_owned()).or_default();
        if num > *entry {
            *entry = num;
        }
    }
    if let Some(prefix) = target_prefix {
        let max = max_by_prefix
            .get(prefix)
            .copied()
            .ok_or_else(|| format!("unknown prefix: {prefix}"))?;
        let next_num = max + 1;
        if next_num > 999 {
            return Err(format!("ID number overflow for prefix: {prefix}"));
        }
        Ok(vec![format!("{prefix}-{next_num:03}")])
    } else {
        Ok(max_by_prefix
            .into_iter()
            .map(|(prefix, max)| {
                let next_num = max + 1;
                if next_num > 999 {
                    format!("{prefix}: overflow (max 999 reached)")
                } else {
                    format!("{prefix}-{next_num:03}")
                }
            })
            .collect())
    }
}

fn parse_index_table(markdown: &str) -> Result<(BTreeMap<&str, usize>, usize)> {
    const LABEL: &str = "index";
    let header = ["分野", "ID接頭辞", "対応する仕様", "件数"];
    let rows = section_table(markdown, 2, "目次と件数", &header, LABEL)?;
    let mut declared = BTreeMap::new();
    let mut total: Option<(usize, usize)> = None;
    let row_count = rows.len();
    for (idx, row) in rows.into_iter().enumerate() {
        let count = number::<usize>(row[3]).map_err(|e| format!("{LABEL}: {e}"))?;
        if row[0] == "合計" {
            if row[1..3].iter().any(|cell| !cell.is_empty()) {
                return Err(format!("{LABEL}: invalid total"));
            }
            unique(&mut total, (count, idx), "total").map_err(|e| format!("{LABEL}: {e}"))?;
        } else {
            if row[0].is_empty() {
                return Err(format!("{LABEL}: empty category name"));
            }
            if row[2].is_empty() {
                return Err(format!("{LABEL}: empty spec reference"));
            }
            let prefix = row[1]
                .strip_prefix('`')
                .and_then(|s| s.strip_suffix('`'))
                .ok_or_else(|| format!("{LABEL}: invalid prefix"))?;
            if declared.insert(prefix, count).is_some() {
                return Err(format!("{LABEL}: duplicate category"));
            }
        }
    }
    let (total, total_idx) = total.ok_or_else(|| format!("{LABEL}: missing total row"))?;
    if total_idx + 1 != row_count {
        return Err(format!("{LABEL}: total must be the last row"));
    }
    Ok((declared, total))
}

fn validate_outcome_table(markdown: &str, actual: &BTreeMap<&str, (usize, usize)>) -> Result<()> {
    const LABEL: &str = "outcome";
    let header = ["結果", "件数", "設定分"];
    let rows = section_table(markdown, 3, "結果別件数", &header, LABEL)?;
    let mut declared = BTreeMap::new();
    let mut total: Option<((usize, usize), usize)> = None;
    let row_count = rows.len();
    for (idx, row) in rows.into_iter().enumerate() {
        let cases = number::<usize>(row[1]).map_err(|e| format!("{LABEL}: {e}"))?;
        let runs = number::<usize>(row[2]).map_err(|e| format!("{LABEL}: {e}"))?;
        if row[0] == "合計" {
            unique(&mut total, ((cases, runs), idx), "total")
                .map_err(|e| format!("{LABEL}: {e}"))?;
        } else {
            if !actual.contains_key(row[0]) {
                return Err(format!("{LABEL}: unknown outcome category: {}", row[0]));
            }
            if declared.insert(row[0], (cases, runs)).is_some() {
                return Err(format!("{LABEL}: duplicate category"));
            }
        }
    }
    let (total, total_idx) = total.ok_or_else(|| format!("{LABEL}: missing total row"))?;
    if total_idx + 1 != row_count {
        return Err(format!("{LABEL}: total must be the last row"));
    }
    for (&category, &(expected_cases, expected_runs)) in actual {
        match declared.get(category) {
            None => {
                return Err(format!(
                    "{LABEL}: missing category `{category}` (actual {expected_cases} cases, {expected_runs} runs)"
                ));
            }
            Some(&(cases, runs)) if (cases, runs) != (expected_cases, expected_runs) => {
                return Err(format!(
                    "{LABEL}: mismatch for `{category}` (declared {cases} cases / {runs} runs, actual {expected_cases} cases / {expected_runs} runs)"
                ));
            }
            Some(_) => {}
        }
    }
    let expected_cases: usize = actual.values().map(|(cases, _)| *cases).sum();
    let expected_runs: usize = actual.values().map(|(_, runs)| *runs).sum();
    if total != (expected_cases, expected_runs) {
        return Err(format!(
            "{LABEL}: total mismatch (declared {} cases / {} runs, actual {expected_cases} cases / {expected_runs} runs)",
            total.0, total.1
        ));
    }
    Ok(())
}
