//! 計測基盤の異常検出と、固定・生成入力のCLI受理およびCビルドを通常検査で維持する。
use std::{path::Path, process::Command};

#[test]
fn compile_benchmark_inputs_and_measurement_contracts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let output = Command::new("python3")
        .arg(root.join("scripts/test-bench.py"))
        .env("SUZ_BENCH_TEST_BINARY", env!("CARGO_BIN_EXE_suz"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}
