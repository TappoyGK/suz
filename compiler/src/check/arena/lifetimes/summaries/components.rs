//! 寿命要約の依存グラフを強連結成分へ分ける。
use super::*;

// 呼び出し先の成分を先に並べる。再帰しない連鎖は各関数を一度だけ解けばよい。
pub(super) fn components(bodies: &BTreeMap<usize, Rc<Analysis>>) -> Vec<Vec<usize>> {
    let ids: Vec<_> = bodies.keys().copied().collect();
    let mut graph = vec![Vec::new(); ids.len()];
    let mut reverse = vec![Vec::new(); ids.len()];
    for (index, body) in bodies.values().enumerate() {
        for call in &body.direct_calls {
            if let Ok(callee) = ids.binary_search(&call.id) {
                graph[index].push(callee);
                reverse[callee].push(index);
            }
        }
    }
    let mut seen = vec![false; ids.len()];
    let mut order = Vec::with_capacity(ids.len());
    let mut stack = Vec::new();
    for index in 0..ids.len() {
        if seen[index] {
            continue;
        }
        seen[index] = true;
        stack.push((index, 0));
        while let Some((node, next)) = stack.last_mut() {
            if let Some(&callee) = graph[*node].get(*next) {
                *next += 1;
                if !seen[callee] {
                    seen[callee] = true;
                    stack.push((callee, 0));
                }
            } else {
                order.push(*node);
                stack.pop();
            }
        }
    }
    seen.fill(false);
    let mut result = Vec::new();
    let mut pending = Vec::new();
    for index in order.into_iter().rev() {
        if seen[index] {
            continue;
        }
        seen[index] = true;
        let mut component = Vec::new();
        pending.push(index);
        while let Some(node) = pending.pop() {
            component.push(ids[node]);
            for &caller in &reverse[node] {
                if !seen[caller] {
                    seen[caller] = true;
                    pending.push(caller);
                }
            }
        }
        result.push(component);
    }
    result.reverse();
    result
}
