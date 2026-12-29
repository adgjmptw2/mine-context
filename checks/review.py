"""The program as one text for a reviewer that cannot open files: python checks/review.py <out> <file with what to look at>"""
import pathlib, re, sys
here = pathlib.Path(__file__).parent.parent
out = [pathlib.Path(sys.argv[2]).read_text('utf-8')]
for f in ['main', 'homes', 'claude', 'follow', 'watch', 'counts', 'bases', 'sql', 'rules', 'pc', 'top', 'look', 'keep', 'dock', 'sys', 'start_up', 'win', 'win/draw']:
    s = (here / 'src' / f'{f}.rs').read_text('utf-8')
    s = re.split(r'\n#\[cfg\(test\)\]\nmod tests', s)[0]
    out.append(f'\n===== src/{f}.rs =====\n' + '\n'.join(f'{i}: {l}' for i, l in enumerate(s.splitlines(), 1)))
pathlib.Path(sys.argv[1]).write_text('\n'.join(out), 'utf-8')
