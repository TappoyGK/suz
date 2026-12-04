#!/usr/bin/env python3
"""同じ入力で2コミットのCLI時間を交互に測る。性能差は終了コードに使わない。"""

import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib

sys.dont_write_bytecode = True
from bench_common import aggregate, checked, digest, increments, run, write_report

ROOT = Path(__file__).resolve().parent.parent
METRICS = ('check', 'emit-c', 'build-O0', 'build-O2', 'build-c-O0')
spec = importlib.util.spec_from_file_location('generate', ROOT / 'benches/compile/generate.py')
generator = importlib.util.module_from_spec(spec)
spec.loader.exec_module(generator)


def revision(ref):
    if ref.startswith('-'):
        raise ValueError('Revision must not start with a dash')
    return checked(['git', 'rev-parse', '--verify', f'{ref}^{{commit}}'], cwd=ROOT)


def compiler(sha, cache, toolchain, env):
    """ソースの正確なSHAからreleaseビルド。キャッシュはバイナリだけで測定値を含めない。"""
    identity = dict(sha=sha, os=platform.system(), arch=platform.machine(),
                    rust=checked(['rustc', '--version', '--verbose'], env=env),
                    cargo=checked(['cargo', '--version'], env=env), toolchain=toolchain,
                    profile='release', locked=True,
                    settings={k: v for k, v in env.items() if k in ('RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS')
                              or k.startswith('CARGO_PROFILE_RELEASE_')})
    key = hashlib.sha256(json.dumps(identity, sort_keys=True).encode()).hexdigest()
    cached = cache / key
    binary, metadata = cached / 'suz', cached / 'build.json'
    if binary.is_file() and metadata.is_file():
        saved = json.loads(metadata.read_text())
        if saved['identity'] == identity and saved['binary_sha256'] == digest(binary):
            return binary, dict(saved, cache_hit=True)
    cached.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='suz-bench-build-') as temporary:
        directory = Path(temporary)
        archive = directory / 'source.tar'
        with archive.open('wb') as output:
            subprocess.run(['git', 'archive', sha], cwd=ROOT, stdout=output, check=True)
        source = directory / 'source'
        source.mkdir()
        with tarfile.open(archive) as bundle:
            bundle.extractall(source, filter='data')
        command = ['cargo', 'build', '--release', '--locked', '-p', 'suz']
        # 呼び出し元のターゲットディレクトリを使い回さず、両版を同じ条件で作る。
        build_env = {k: v for k, v in env.items() if k != 'CARGO_TARGET_DIR'}
        result = run(command, cwd=source, env=build_env, timeout=600)
        if result['status'] != 'ok':
            raise RuntimeError(f'Compiler build failed: {result}')
        shutil.copy2(source / 'target/release/suz', binary)
    saved = dict(identity=identity, binary_sha256=digest(binary), command=command,
                 version=checked([binary, '--version'], env=env))
    metadata.write_text(json.dumps(saved, indent=2) + '\n')
    return binary, dict(saved, cache_hit=False)


def inputs(sizes, directory, selected):
    cases = [('empty', 'empty', 0, 'fn main() -> u8 { return 0 }\n')]
    for path in sorted((ROOT / 'benches/compile').glob('*.suz')):
        cases.append((path.stem, 'corpus', None, path.read_text()))
    for axis in generator.AXES:
        for n in sizes:
            cases.append((f'{axis}-{n}', axis, n, generator.generate(axis, n)))
    if selected:
        unknown = set(selected) - {case[0] for case in cases}
        if unknown:
            raise ValueError(f'Unknown cases: {sorted(unknown)}')
        cases = [case for case in cases if case[0] in selected]
    directory.mkdir()
    result = []
    for name, axis, size, source in cases:
        path = directory / f'{name}.suz'
        path.write_text(source)
        result.append(dict(id=name, axis=axis, n=size, path=str(path),
                           bytes=path.stat().st_size, lines=len(source.splitlines()),
                           sha256=digest(path), metrics={}))
    return result


def command_for(binary, metric, source, output, cc, emitted=None):
    if metric == 'check':
        return [binary, 'check', source], []
    if metric == 'emit-c':
        return [binary, 'emit-c', source, '-o', output], [output / 'program.c', output / 'scripts/build-c.sh']
    if metric == 'build-c-O0':
        return ['bash', emitted / 'scripts/build-c.sh', emitted / 'program.c', '-o', output, '-O0'], [output]
    return [binary, 'build', source, '-o', output, '-' + metric.split('-')[1], '--cc', cc], [output]


def attempt(binary, metric, source, cc, env, timeout, emitted=None):
    # ディレクトリの作成・削除はrunの計測区間の外。outputそのものは未作成。
    with tempfile.TemporaryDirectory(prefix='suz-bench-sample-') as temporary:
        output = Path(temporary) / 'output'
        command, expected = command_for(binary, metric, source, output, cc, emitted)
        result = run(command, env=env, timeout=timeout)
        if result['status'] == 'ok':
            missing = [str(p) for p in expected if not p.is_file() or not p.stat().st_size]
            if metric.startswith('build') and output.is_file() and not os.access(output, os.X_OK):
                missing.append(str(output) + ' (not executable)')
            if missing:
                result.update(status='missing_output', missing=missing)
        return result


def measure(case, binaries, enabled, args, env):
    accepted = {}
    for side, binary in binaries.items():
        check = run([binary, 'check', case['path']], env=env, timeout=args.timeout)
        accepted[side] = check
    case['acceptance'] = accepted
    for metric in METRICS:
        row = dict(status='not_run', warmups=[], samples=[], summary={})
        case['metrics'][metric] = row
        if metric not in enabled:
            continue
        failed = accepted['head']['status'] != 'ok'
        incompatible = accepted['base']['status'] == 'failed' and accepted['base']['returncode'] == 1
        failed |= accepted['base']['status'] != 'ok' and not incompatible
        with tempfile.TemporaryDirectory(prefix='suz-bench-emitted-') as temporary:
            emissions = {}
            row['preparation'] = {}
            sides = [side for side in ('base', 'head') if accepted[side]['status'] == 'ok']
            if metric == 'build-c-O0':
                for side in sides.copy():
                    directory = Path(temporary) / side
                    preparation = run([binaries[side], 'emit-c', case['path'], '-o', directory],
                                      env=env, timeout=args.timeout)
                    if preparation['status'] == 'ok' and not all(
                        (directory / p).is_file() for p in ('program.c', 'scripts/build-c.sh')
                    ):
                        preparation['status'] = 'missing_output'
                    row['preparation'][side] = preparation
                    if preparation['status'] != 'ok':
                        failed = True
                        sides.remove(side)
                    else:
                        emissions[side] = directory
            for phase, count in [('warmups', args.warmups), ('samples', args.repeats)]:
                for repetition in range(count):
                    order = ('base', 'head') if repetition % 2 == 0 else ('head', 'base')
                    for side in order:
                        if side not in sides:
                            continue
                        result = attempt(binaries[side], metric, case['path'], args.cc,
                                         env, args.timeout, emissions.get(side))
                        result.update(side=side, repetition=repetition)
                        row[phase].append(result)
                        if result['status'] != 'ok':
                            failed = True
                            sides.remove(side)
            for side in ('base', 'head'):
                samples = [s for s in row['samples'] if s['side'] == side]
                row['summary'][side] = aggregate(samples) if len(samples) == args.repeats and side in sides else None
            row['status'] = 'failed' if failed else 'incomparable' if incompatible else 'ok'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--base-ref', required=True)
    parser.add_argument('--head-ref', default='HEAD')
    parser.add_argument('--head-kind', choices=['head', 'merge', 'commit'], default='commit')
    parser.add_argument('--cc', required=True, type=Path)
    parser.add_argument('--output', required=True, type=Path)
    parser.add_argument('--base-cache', type=Path)
    parser.add_argument('--sizes', default='1,32,128')
    parser.add_argument('--case', action='append')
    parser.add_argument('--repeats', type=int, default=3)
    parser.add_argument('--warmups', type=int, default=1)
    parser.add_argument('--timeout', type=float, default=120)
    parser.add_argument('--o2', action='store_true')
    parser.add_argument('--build-c', action='store_true')
    args = parser.parse_args()
    if args.repeats < 2 or args.warmups < 1 or args.timeout <= 0:
        parser.error('Use repeats >= 2, warmups >= 1 and timeout > 0')
    if not args.cc.is_absolute() or not args.cc.is_file():
        parser.error('--cc must be an absolute compiler file path')
    if args.output.exists():
        parser.error('--output must be a new directory')
    args.output = args.output.resolve()
    args.output.mkdir(parents=True)
    report = dict(schema_version=1, kind='compile', status='failed', cases=[], increments=[])
    try:
        sizes = sorted(set(int(n) for n in args.sizes.split(',')))
        if not sizes or sizes[0] != 1:
            raise ValueError('Sizes must be positive and include the minimum size 1')
        env = os.environ.copy()
        toolchain = tomllib.loads((ROOT / 'rust-toolchain.toml').read_text())['toolchain']['channel']
        env.update(RUSTUP_TOOLCHAIN=toolchain, CC=str(args.cc), SUZ_CC=str(args.cc))
        shas = dict(base=revision(args.base_ref), head=revision(args.head_ref))
        report.update(revisions=shas, head_kind=args.head_kind,
                      suite=dict(commit=revision('HEAD'),
                                 dirty=bool(checked(['git', 'status', '--porcelain'], cwd=ROOT)),
                                 scripts={str(p.relative_to(ROOT)): digest(p) for p in [
                                     Path(__file__), ROOT / 'scripts/bench_common.py',
                                     ROOT / 'benches/compile/generate.py']}),
                      environment=dict(os=platform.platform(), arch=platform.machine(),
                                       python=platform.python_version(), cpu_count=os.cpu_count(),
                                       clang_path=str(args.cc), clang_version=checked([args.cc, '--version']),
                                       settings={k: env.get(k) for k in ['SUZ_CFLAGS', 'SUZ_JOBS', 'DEVELOPER_DIR', 'SDKROOT']}),
                      procedure=dict(warmups=args.warmups, repeats=args.repeats, sizes=sizes,
                                     timeout_seconds=args.timeout, order='alternating base/head then head/base',
                                     compiler_profile='release', generated_optimization=['O0', 'O2'] if args.o2 else ['O0']))
        if platform.system() == 'Darwin':
            report['environment']['sdk_path'] = checked(['xcrun', '--sdk', 'macosx', '--show-sdk-path'])
            report['environment']['sdk_version'] = checked(['xcrun', '--sdk', 'macosx', '--show-sdk-version'])
            # 制限環境で任意の機種情報を読めなくても計測は可能。取得状態も残す。
            report['environment']['hardware'] = {
                'cpu_model': run(['sysctl', '-n', 'machdep.cpu.brand_string']),
                'memory_bytes': run(['sysctl', '-n', 'hw.memsize']),
            }
        enabled = ['check', 'emit-c', 'build-O0']
        if args.o2:
            enabled.append('build-O2')
        if args.build_c:
            enabled.append('build-c-O0')
        report['cases'] = inputs(sizes, args.output / 'inputs', args.case)
        with tempfile.TemporaryDirectory(prefix='suz-bench-cache-') as temporary:
            binaries, builds = {}, {}
            for side in ('base', 'head'):
                cache = args.base_cache.resolve() if side == 'base' and args.base_cache else Path(temporary) / side
                binaries[side], builds[side] = compiler(shas[side], cache, toolchain, env)
            report['compilers'] = builds
            for case in report['cases']:
                print(f"Measuring {case['id']}", file=sys.stderr)
                measure(case, binaries, enabled, args, env)
                write_report(args.output, report)
            for axis in generator.AXES:
                for metric in enabled:
                    for side in ('base', 'head'):
                        points = [(c['n'], c['metrics'][metric]['summary'].get(side))
                                  for c in report['cases'] if c['axis'] == axis]
                        report['increments'].extend(dict(axis=axis, metric=metric, side=side, **r)
                                                    for r in increments(points))
        report['status'] = 'failed' if any(m['status'] == 'failed' for c in report['cases']
                                          for m in c['metrics'].values()) else 'complete'
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError, tarfile.TarError) as error:
        report['error'] = str(error)
    finally:
        write_report(args.output, report)
    print(args.output / 'results.json')
    return 1 if report['status'] == 'failed' else 0


if __name__ == '__main__':
    sys.exit(main())
