#!/usr/bin/env python3
"""Actionsの比較対象SHA・環境と、計測結果のジョブ要約を設定する。"""

import json
import os
from pathlib import Path
import subprocess
import sys
import tomllib


def select_revisions(name, event, github_sha):
    """PRは合成mergeではなくhead、pushは更新前、手動は指定基準または親と比較する。"""
    if name == 'pull_request':
        base = event['pull_request']['base']['sha']
        head = event['pull_request']['head']['sha']
        kind = 'head'
    else:
        head = github_sha
        base = event.get('inputs', {}).get('base_ref') or event.get('before', '')
        if not base or not base.strip('0'):
            base = f'{head}^'
        kind = 'commit'
    return base, head, kind


def prepare():
    event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text())
    base, head, kind = select_revisions(os.environ['GITHUB_EVENT_NAME'], event, os.environ['GITHUB_SHA'])
    def resolve(ref):
        if ref.startswith('-'):
            raise ValueError('Invalid revision')
        return subprocess.check_output(['git', 'rev-parse', '--verify', ref + '^{commit}'], text=True).strip()
    rust = tomllib.loads(Path('rust-toolchain.toml').read_text())['toolchain']['channel']
    with open(os.environ['GITHUB_OUTPUT'], 'a') as output:
        output.write(f'base={resolve(base)}\nhead={resolve(head)}\nkind={kind}\nrust={rust}\n')
    prefix = subprocess.check_output(['brew', '--prefix', 'llvm@23'], text=True).strip()
    with open(os.environ['GITHUB_ENV'], 'a') as output:
        output.write(f'SUZ_BENCH_CC={prefix}/bin/clang\n')


if __name__ == '__main__':
    if sys.argv[1:] == ['prepare']:
        prepare()
    elif len(sys.argv) == 3 and sys.argv[1] == 'summary':
        path = Path(sys.argv[2])
        with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as output:
            output.write(path.read_text() if path.exists() else 'Benchmark did not produce a report.\n')
    else:
        raise SystemExit('Usage: bench-ci.py prepare | summary FILE')
