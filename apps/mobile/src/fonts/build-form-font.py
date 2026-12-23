# PDF 양식 글자용 글꼴(NotoSansKR/JP/SC/TC-Form.woff)을 만든다. 빌드 때 돌지 않고, 글꼴을 바꿀 때만 손으로 돌린다.
# 원본: @fontsource/noto-sans-{kr,jp,sc,tc} 의 Regular(400) WOFF 덩어리들. Noto는 예약 글꼴 이름이 없어
# 부분 집합을 같은 이름으로 실어도 된다(SIL OFL 1.1).
# 실행: python3 src/fonts/build-form-font.py   (fonttools 필요, apps/mobile 에서)
import glob, os, tempfile
from fontTools.ttLib import TTFont
from fontTools import subset
from fontTools.merge import Merger

LAT = 'latin'
KR_CHUNKS = ('latin', 'korean', 'latin-ext', 'vietnamese')


def sub(src, out, unicodes=None):
    f = TTFont(src)
    o = subset.Options()
    o.layout_features = []  # 양식 글자에는 조판 기능이 필요 없다
    o.drop_tables += ['vhea', 'vmtx', 'BASE', 'STAT', 'GPOS', 'GSUB', 'GDEF', 'gasp', 'prep']
    o.name_IDs = ['*']
    o.notdef_outline = True
    o.hinting = False
    s = subset.Subsetter(o)
    s.populate(unicodes=list(f.getBestCmap()) if unicodes is None else unicodes)
    s.subset(f)
    f.save(out)


def merge_subset(srcs, unicodes, out):
    # 필요한 글자가 든 덩어리만 cmap으로 골라 merge한 뒤 wanted 부분 집합으로 줄인다.
    # 이름 덩어리(언어·latin)는 번호 덩어리와 겹치지만, 마지막 subset이 겹친 글리프를 떨군다.
    wanted = set(unicodes)
    with tempfile.TemporaryDirectory() as d:
        parts = []
        for i, s in enumerate(srcs):
            f = TTFont(s)
            if not any(cp in f.getBestCmap() for cp in wanted):
                continue
            p = os.path.join(d, '%d.ttf' % i)
            sub(s, p)
            parts.append(p)
        if not parts:
            raise SystemExit('no chunk covers wanted unicodes for ' + out)
        m = Merger().merge(parts)
    o = subset.Options()
    o.layout_features = []
    o.drop_tables += ['vhea', 'vmtx', 'BASE', 'STAT', 'GPOS', 'GSUB', 'GDEF', 'gasp', 'prep']
    o.name_IDs = ['*']
    o.notdef_outline = True
    o.hinting = False
    s = subset.Subsetter(o)
    s.populate(unicodes=sorted(wanted & set(m.getBestCmap())))
    s.subset(m)
    # fontkit(pdf-lib)의 부분 집합은 짧은 loca(오프셋/2)를 쓰므로 글리프 길이가 홀수면 글리프가 깨진다. 4바이트로 맞춘다.
    m['glyf'].padding = 4
    m.flavor = 'woff'
    m.save(out)
    # merge 뒤에도 unicodes 전부가 들어있는지 확인한다(빠진 글자는 보고용으로 돌려준다).
    got = TTFont(out).getBestCmap()
    missing = sorted(cp for cp in unicodes if cp not in got)
    print(out, os.path.getsize(out), 'missing=%d' % len(missing))
    return missing


def decode_range(enc, hi_lo, hi_hi, lo_vals, bound=None):
    out = set()
    for hi in range(hi_lo, hi_hi + 1):
        for lo in lo_vals:
            if bound is not None and (hi, lo) > bound:
                continue
            try:
                ch = bytes([hi, lo]).decode(enc)
            except Exception:
                continue
            out.update(map(ord, ch))
    return out


LO_BIG5 = list(range(0x40, 0x7F)) + list(range(0xA1, 0xFF))
LO_EUC = list(range(0xA1, 0xFF))

JP_KANJI_LV12 = decode_range('euc_jp', 0xB0, 0xF4, LO_EUC, bound=(0xF4, 0xA6))

KANA = (set(range(0x3040, 0x3100)) | set(range(0x31F0, 0x3200)) | set(range(0xFF61, 0xFFA0)))
CJK_PUNCT = set(range(0x3000, 0x3040)) | set(range(0xFF01, 0xFF61))
SC_HANZI = decode_range('gb2312', 0xB0, 0xF7, LO_EUC)
TC_COMMON = decode_range('big5', 0xA4, 0xC6, LO_BIG5, bound=(0xC6, 0x7E))
TC_UNCOMMON = decode_range('big5', 0xC9, 0xF9, LO_BIG5, bound=(0xF9, 0xD5))


def latin_unicodes(pkg):
    f = TTFont('node_modules/@fontsource/%s/files/%s-%s-400-normal.woff' % (pkg, pkg, LAT))
    return set(f.getBestCmap())


def numbered(pkg):
    return sorted(glob.glob('node_modules/@fontsource/%s/files/%s-[0-9]*-400-normal.woff' % (pkg, pkg)))


LANG_CHUNK = {'noto-sans-jp': 'japanese', 'noto-sans-sc': 'chinese-simplified', 'noto-sans-tc': 'chinese-traditional'}


def all_chunks(pkg):
    # 번호 덩어리 + 언어·latin 이름 덩어리. 번호 덩어리에 없는 글자(일부 문장부호·latin)가 이름 덩어리에 있다.
    out = numbered(pkg)
    for name in (LANG_CHUNK[pkg], 'latin'):
        out += glob.glob('node_modules/@fontsource/%s/files/%s-%s-400-normal.woff' % (pkg, pkg, name))
    return sorted(out)


def build(kind, pkg, wanted, drop=None):
    if drop:
        wanted = set(wanted) - set(drop)
    out = 'src/fonts/NotoSans%s-Form.woff' % kind
    missing = merge_subset(all_chunks(pkg), sorted(wanted), out)
    return missing


LIMIT = 3 * 1024 * 1024

if __name__ == '__main__':
    # KR: 기존(latin+korean)에 latin-ext·vietnamese를 더한다.
    with tempfile.TemporaryDirectory() as d:
        parts = []
        for name in KR_CHUNKS:
            p = os.path.join(d, name + '.ttf')
            sub('node_modules/@fontsource/noto-sans-kr/files/noto-sans-kr-%s-400-normal.woff' % name, p)
            parts.append(p)
        m = Merger().merge(parts)
    m['glyf'].padding = 4
    m.flavor = 'woff'
    m.save('src/fonts/NotoSansKR-Form.woff')
    print('src/fonts/NotoSansKR-Form.woff', os.path.getsize('src/fonts/NotoSansKR-Form.woff'))

    jp_wanted = set(KANA) | set(CJK_PUNCT) | set(JP_KANJI_LV12) | latin_unicodes('noto-sans-jp')
    jp_missing = build('JP', 'noto-sans-jp', jp_wanted)
    if os.path.getsize('src/fonts/NotoSansJP-Form.woff') > LIMIT:  # 제2수준을 뺀다
        jp_missing = build('JP', 'noto-sans-jp', jp_wanted, drop=decode_range('euc_jp', 0xD0, 0xF4, LO_EUC))
        print('JP dropped level-2 kanji for size')
    print('JP kanji lv1+lv2=%d missing=%s' % (len(JP_KANJI_LV12), [hex(c) for c in jp_missing[:10]]))

    sc_wanted = set(SC_HANZI) | set(CJK_PUNCT) | latin_unicodes('noto-sans-sc')
    sc_missing = build('SC', 'noto-sans-sc', sc_wanted)
    print('SC hanzi=%d missing=%s' % (len(SC_HANZI), [hex(c) for c in sc_missing[:10]]))

    tc_wanted = set(TC_COMMON) | set(TC_UNCOMMON) | set(CJK_PUNCT) | latin_unicodes('noto-sans-tc')
    tc_missing = build('TC', 'noto-sans-tc', tc_wanted)
    if os.path.getsize('src/fonts/NotoSansTC-Form.woff') > LIMIT:  # 차상용자를 뺀다
        tc_missing = build('TC', 'noto-sans-tc', tc_wanted, drop=TC_UNCOMMON)
        print('TC dropped uncommon hanzi for size')
    print('TC common=%d uncommon=%d missing=%s' % (len(TC_COMMON), len(TC_UNCOMMON), [hex(c) for c in tc_missing[:10]]))
