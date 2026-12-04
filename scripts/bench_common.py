"""コンパイル時間と実行時間の計測で共有する記録・集計・プロセス管理。"""

import hashlib
import json
import os
from pathlib import Path
import signal
import statistics
import subprocess
import time


def digest(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def run(command, *, cwd=None, env=None, timeout=120):
    """タイムアウトでは子孫も終了する。失敗の時間を成功の測定列へ混ぜない。"""
    command = [str(arg) for arg in command]
    start = time.perf_counter_ns()
    try:
        process = subprocess.Popen(command, cwd=cwd, env=env, stdout=subprocess.PIPE,
                                   stderr=subprocess.PIPE, start_new_session=True)
    except OSError as error:
        return dict(command=command, cwd=str(Path(cwd or Path.cwd()).resolve()), status='start_failed', returncode=None,
                    seconds=None, stdout='', stderr=str(error))
    status = 'ok'
    try:
        stdout, stderr = process.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        stdout, stderr = process.communicate()
        status = 'timeout'
    seconds = (time.perf_counter_ns() - start) / 1e9
    if status == 'ok' and process.returncode:
        status = 'crashed' if process.returncode < 0 else 'failed'
    return dict(command=command, cwd=str(Path(cwd or Path.cwd()).resolve()), status=status, returncode=process.returncode,
                seconds=seconds, stdout=stdout.decode('utf-8', errors='replace'),
                stderr=stderr.decode('utf-8', errors='replace'))


def checked(command, **kwargs):
    result = run(command, **kwargs)
    if result['status'] != 'ok':
        raise RuntimeError(f"Command failed: {result}")
    return result['stdout'].strip()


def aggregate(samples):
    if not samples or any(s['status'] != 'ok' for s in samples):
        return None
    values = [s['seconds'] for s in samples]
    median = statistics.median(values)
    return dict(median_seconds=median, min_seconds=min(values), max_seconds=max(values),
                mad_seconds=statistics.median(abs(v - median) for v in values))


def increments(points):
    """等間隔でなくてもN当たりの増分を比較する。測定範囲が重なる差は判定しない。"""
    result = []
    for left, middle, right in zip(points, points[1:], points[2:]):
        row = dict(sizes=[left[0], middle[0], right[0]], ratio=None,
                   status='indeterminate', investigate=False)
        a, b, c = left[1], middle[1], right[1]
        if a and b and c:
            first = b['median_seconds'] - a['median_seconds']
            second = c['median_seconds'] - b['median_seconds']
            if (first > 0 and second > 0 and b['min_seconds'] > a['max_seconds']
                    and c['min_seconds'] > b['max_seconds']):
                ratio = (second / (right[0] - middle[0])) / (first / (middle[0] - left[0]))
                row.update(ratio=ratio, status='computed', investigate=ratio >= 2)
        result.append(row)
    return result


def write_report(directory, report):
    """生データをJSONへ、比較できる中央値だけをMarkdownへ出力する。"""
    directory = Path(directory)
    directory.mkdir(parents=True, exist_ok=True)
    (directory / 'results.json').write_text(json.dumps(report, indent=2) + '\n')
    lines = [f"# {report.get('kind', 'compile').capitalize()} benchmark", '', f"Status: {report['status']}", '',
             'Times are warm process wall times; they do not determine CI success.', '',
             '| Input | Metric | Base (ms) | Head (ms) | Head/base | Status |',
             '|---|---|---:|---:|---:|---|']
    for case in report.get('cases', []):
        for metric, measurement in case['metrics'].items():
            summaries = measurement.get('summary', {})
            a, b = summaries.get('base'), summaries.get('head')
            ratio = f"{b['median_seconds'] / a['median_seconds']:.3f}" if a and b and a['median_seconds'] > 0 else '—'
            fmt = lambda v: f"{v['median_seconds'] * 1000:.3f}" if v else '—'
            lines.append(f"| {case['id']} | {metric} | {fmt(a)} | {fmt(b)} | {ratio} | {measurement['status']} |")
    lines.extend(['', '## Increment ratios', '',
                  'Ratios compare time increases per unit N, not complexity classes.', ''])
    for row in report.get('increments', []):
        lines.append(f"- {row['axis']} / {row['metric']} / {row['side']} / {row['sizes']}: "
                     f"{row['ratio'] if row['ratio'] is not None else row['status']}"
                     + (' (investigate)' if row['investigate'] else ''))
    if report.get('error'):
        lines.extend(['', '## Measurement error', '', str(report['error'])])
    (directory / 'summary.md').write_text('\n'.join(lines) + '\n')
