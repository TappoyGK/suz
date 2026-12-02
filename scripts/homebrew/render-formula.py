#!/usr/bin/env python3
"""レビュー済みのFormulaに配布アーカイブの版・URL・ハッシュを設定する。"""

import argparse
import json
from pathlib import Path
import re
from urllib.parse import urlsplit


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--version', required=True)
    parser.add_argument('--sha256', required=True)
    parser.add_argument('--url', help='既定はGitHub Release。CIの配布検査ではfile URLを使う。')
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    if not re.fullmatch(r'[0-9]+\.[0-9]+\.[0-9]+', args.version):
        parser.error('version must have the form MAJOR.MINOR.PATCH')
    if not re.fullmatch(r'[0-9a-f]{64}', args.sha256):
        parser.error('sha256 must be 64 lowercase hexadecimal digits')
    url = args.url or (
        f'https://github.com/TappoyGK/suz/releases/download/v{args.version}/'
        'suz-macos-arm64.tar.gz'
    )
    if urlsplit(url).scheme not in {'https', 'file'} or any(c in url for c in '#\r\n'):
        parser.error('url must be an https or file URL without fragments or newlines')
    if f'/v{args.version}/' not in urlsplit(url).path:
        parser.error('url path must contain /vVERSION/ so Homebrew can detect the version')
    source = Path(__file__).with_name('suz.rb.in').read_text()
    values = {'URL': url, 'SHA256': args.sha256}
    source = re.sub(r'@(URL|SHA256)@', lambda m: json.dumps(values[m[1]]), source)
    args.output.write_text(source)


if __name__ == '__main__':
    main()
