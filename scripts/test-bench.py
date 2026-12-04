#!/usr/bin/env python3
"""交互計測・失敗の分類・新規出力・集計と、任意の実コンパイラで入力を検証する。"""

import argparse
import importlib.util
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import unittest

sys.dont_write_bytecode = True
from bench_common import aggregate, increments, run, write_report

spec = importlib.util.spec_from_file_location('bench', Path(__file__).with_name('bench-compile.py'))
bench = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bench)
ci_spec = importlib.util.spec_from_file_location('bench_ci', Path(__file__).with_name('bench-ci.py'))
bench_ci = importlib.util.module_from_spec(ci_spec)
ci_spec.loader.exec_module(bench_ci)

FAKE = '''#!/usr/bin/env python3
import json, os, pathlib, signal, sys
mode = pathlib.Path(sys.argv[0]).name
verb = sys.argv[1]
with open(os.environ['TEST_LOG'], 'a') as log:
    log.write(json.dumps([mode, *sys.argv[1:]]) + '\\n')
if 'crash' in mode:
    os.kill(os.getpid(), signal.SIGKILL)
if 'reject' in mode and verb == 'check':
    sys.exit(1)
if 'fail' in mode and verb == 'build':
    sys.exit(4)
if '-o' in sys.argv:
    path = pathlib.Path(sys.argv[sys.argv.index('-o') + 1])
    if path.exists():
        sys.exit(2)
    if 'missing' not in mode:
        if verb == 'emit-c':
            (path / 'scripts').mkdir(parents=True)
            (path / 'program.c').write_text('int main(void) { return 0; }')
            (path / 'scripts/build-c.sh').write_text('# generated')
        else:
            path.write_text('#!/bin/sh\\nexit 0\\n')
            path.chmod(0o755)
'''


class MeasurementTests(unittest.TestCase):
    def test_ci_compares_pr_head_and_distinguishes_manual_base(self):
        event = dict(pull_request=dict(base=dict(sha='base-sha'), head=dict(sha='head-sha')))
        self.assertEqual(bench_ci.select_revisions('pull_request', event, 'merge-sha'),
                         ('base-sha', 'head-sha', 'head'))
        self.assertEqual(bench_ci.select_revisions('push', dict(before='before-sha'), 'after-sha'),
                         ('before-sha', 'after-sha', 'commit'))
        self.assertEqual(bench_ci.select_revisions('workflow_dispatch', dict(inputs=dict(base_ref='v0.3.10')), 'head-sha'),
                         ('v0.3.10', 'head-sha', 'commit'))
        self.assertEqual(bench_ci.select_revisions('workflow_dispatch', {}, 'head-sha'),
                         ('head-sha^', 'head-sha', 'commit'))

    def scenario(self, base='base', head='head'):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        directory = Path(temporary.name)
        binaries = {}
        for side, name in [('base', base), ('head', head)]:
            path = directory / name
            path.write_text(FAKE)
            path.chmod(0o755)
            binaries[side] = path
        source = directory / 'input.suz'
        source.write_text('fn main() -> u8 { return 0 }\n')
        log = directory / 'calls.jsonl'
        env = dict(os.environ, TEST_LOG=str(log))
        args = argparse.Namespace(cc=Path('/explicit/clang'), timeout=10, warmups=1, repeats=2)
        case = dict(id='case', path=str(source), metrics={})
        bench.measure(case, binaries, ['check', 'emit-c', 'build-O0'], args, env)
        return case, [json.loads(line) for line in log.read_text().splitlines()]

    def test_alternation_fresh_outputs_and_explicit_compiler(self):
        case, calls = self.scenario()
        outputs = []
        for call in calls:
            if '-o' in call:
                outputs.append(call[call.index('-o') + 1])
            self.assertEqual('--cc' in call, call[1] == 'build')
            self.assertEqual(call[2], case['path'])
        self.assertEqual(len(outputs), len(set(outputs)))
        for metric in ['check', 'emit-c', 'build-O0']:
            row = case['metrics'][metric]
            self.assertEqual(row['status'], 'ok')
            self.assertEqual([s['side'] for s in row['samples']], ['base', 'head', 'head', 'base'])
            self.assertEqual(len(row['warmups']), 2)
            self.assertIsNotNone(row['summary']['head'])
        self.assertEqual(case['metrics']['build-O2']['status'], 'not_run')

    def test_baseline_rejection_is_incomparable_but_head_is_still_built(self):
        case, calls = self.scenario(base='base-reject')
        for row in list(case['metrics'].values())[:3]:
            self.assertEqual(row['status'], 'incomparable')
            self.assertIsNone(row['summary']['base'])
            self.assertIsNotNone(row['summary']['head'])
        self.assertTrue(any(c[0] == 'head' and c[1] == 'build' for c in calls))
        self.assertFalse(any(c[0] == 'base-reject' and c[1] != 'check' for c in calls))

    def test_rejection_crash_compile_failure_and_missing_output_are_failures(self):
        for base, head in [('base', 'head-reject'), ('base-crash', 'head'),
                           ('base', 'head-fail'), ('base', 'head-missing')]:
            with self.subTest(base=base, head=head):
                case, _ = self.scenario(base, head)
                self.assertEqual(case['metrics']['build-O0']['status'], 'failed')

    def test_unstable_differences_do_not_claim_growth(self):
        def summary(values):
            return aggregate([dict(status='ok', seconds=v) for v in values])
        for values in [([1, 1], [1, 1], [2, 2]), ([2, 2], [1, 1], [3, 3]),
                       ([1, 3], [2, 4], [3, 5])]:
            row = increments([(n, summary(v)) for n, v in zip([1, 2, 3], values)])[0]
            self.assertIsNone(row['ratio'])
            self.assertFalse(row['investigate'])
        row = increments([(1, summary([1, 1])), (2, summary([2, 2])), (4, summary([6, 6]))])[0]
        self.assertEqual(row['ratio'], 2)
        self.assertTrue(row['investigate'])
        self.assertIsNone(aggregate([dict(status='failed', seconds=0.001)]))

    def test_timeout_is_incomplete_and_report_keeps_states(self):
        result = run([sys.executable, '-c', 'import time; time.sleep(10)'], timeout=0.05)
        self.assertEqual(result['status'], 'timeout')
        case, _ = self.scenario(base='base-reject')
        with tempfile.TemporaryDirectory() as temporary:
            write_report(temporary, dict(status='complete', cases=[case]))
            report = json.loads(Path(temporary, 'results.json').read_text())
            self.assertEqual(report['cases'][0]['metrics']['check']['status'], 'incomparable')
            self.assertIn('not_run', Path(temporary, 'summary.md').read_text())


class CorpusTests(unittest.TestCase):
    @unittest.skipUnless(os.environ.get('SUZ_BENCH_TEST_BINARY'), 'Set SUZ_BENCH_TEST_BINARY for real CLI checks')
    def test_corpus_and_generator_check_emit_compile_and_link(self):
        binary = Path(os.environ['SUZ_BENCH_TEST_BINARY']).resolve()
        cc = shutil.which(os.environ.get('SUZ_CC') or os.environ.get('CC') or 'clang')
        self.assertIsNotNone(cc)
        env = os.environ.copy()
        for key in ['CFLAGS', 'CPPFLAGS', 'LDFLAGS', 'SUZ_CFLAGS']:
            env.pop(key, None)
        with tempfile.TemporaryDirectory() as temporary:
            cases = bench.inputs([1, 32, 128], Path(temporary) / 'inputs', None)
            for case in cases:
                with self.subTest(case=case['id']):
                    for metric in ('check', 'emit-c', 'build-O0'):
                        result = bench.attempt(binary, metric, case['path'], Path(cc), env, 60)
                        self.assertEqual(result['status'], 'ok', result)


if __name__ == '__main__':
    unittest.main()
