//! 同じ入力に対する公開検査APIの時間を測る。ソース生成とプロセス起動は測定外。
#[path = "../tests/support/facts_workload.rs"]
mod facts_workload;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [kind, count, samples] = args.as_slice() else {
        return Err("usage: facts_bench KIND COUNT SAMPLES".into());
    };
    if !matches!(
        kind.as_str(),
        "same"
            | "chain"
            | "len"
            | "len_if"
            | "assign_if"
            | "store_if"
            | "match"
            | "match_different"
            | "nested_if"
            | "closure"
            | "dense"
            | "nested_join"
            | "exclusions"
            | "exclusions_required"
            | "exclusions_branches"
            | "exclusions_joins"
    ) {
        return Err("unknown workload".into());
    }
    let count: usize = count.parse()?;
    let samples: usize = samples.parse()?;
    if count == 0 || samples == 0 {
        return Err("COUNT and SAMPLES must be positive".into());
    }
    let source = facts_workload::source(kind, count);
    // 短い入力でもプロセス起動直後のCPU状態だけを比較しない。
    let warmup = std::time::Instant::now();
    let mut repetitions = 0;
    loop {
        suz::check_source(source.as_bytes(), suz::ArithmeticMode::Default)?;
        repetitions += 1;
        if repetitions >= 3 && warmup.elapsed() >= std::time::Duration::from_millis(100) {
            break;
        }
    }
    let mut times = Vec::with_capacity(samples);
    for _ in 0..samples {
        let start = std::time::Instant::now();
        suz::check_source(source.as_bytes(), suz::ArithmeticMode::Default)?;
        times.push(start.elapsed().as_secs_f64());
    }
    times.sort_by(f64::total_cmp);
    println!("{:.9}", times[times.len() / 2]);
    Ok(())
}
