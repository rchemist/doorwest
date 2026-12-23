# 도장용 글꼴 3종을 만든다. 빌드 때 돌지 않고, 글꼴을 바꿀 때만 손으로 돌린다.
# 원본: @fontsource 의 나눔명조 Bold(명조)·나눔 붓글씨(붓)·송명(손글씨). 모두 SIL OFL 1.1, 예약 글꼴 이름 없음.
# 한글은 KS X 1001 음절 2,350자만 담는다(없는 글자는 NotoSansKR-Form 으로 대신 그린다). 라틴·기호는 뺀다.
# 실행: PYTHONPATH=<brotli 가 있는 폴더> python3 src/fonts/build-stamp-fonts.py   (apps/mobile 에서, fonttools·brotli 필요)
import glob, os, tempfile
from fontTools.ttLib import TTFont
from fontTools import subset
from fontTools.merge import Merger

FONTS = [('nanum-myeongjo', '700', 'Stamp-Myeongjo'), ('nanum-brush-script', '400', 'Stamp-Brush'), ('song-myung', '400', 'Stamp-SongMyung')]
KS = set()
for a in range(0xB0, 0xC9):
    for b in range(0xA1, 0xFF):
        try: KS.add(ord(bytes([a, b]).decode('euc-kr')))
        except UnicodeDecodeError: pass

for pkg, wt, out in FONTS:
    parts = []
    with tempfile.TemporaryDirectory() as d:
        for i, f in enumerate(sorted(glob.glob(f'node_modules/@fontsource/{pkg}/files/{pkg}-*-{wt}-normal.woff'))):
            t = TTFont(f)
            keep = [c for c in t.getBestCmap() if c in KS]
            if not keep: continue
            o = subset.Options(); o.layout_features = []; o.notdef_outline = True; o.hinting = False
            o.drop_tables += ['vhea', 'vmtx', 'BASE', 'STAT', 'GPOS', 'GSUB', 'GDEF', 'gasp', 'prep']
            s = subset.Subsetter(o); s.populate(unicodes=keep); s.subset(t)
            t.flavor = None
            p = os.path.join(d, f'{i}.ttf'); t.save(p); parts.append(p)
        m = Merger().merge(parts)
    m['glyf'].padding = 4
    m.flavor = 'woff2'
    dst = f'src/fonts/{out}.woff2'
    m.save(dst)
    print(dst, os.path.getsize(dst))
