# Rasterise a Tuivir prototype cell dump the way a GPU terminal would:
# block elements, braille and box drawing are drawn geometrically; text uses DejaVu Sans Mono.
import os, sys
from PIL import Image, ImageDraw, ImageFont
FONTS = os.environ.get('TERMSHOT_FONTS', '/usr/share/fonts/truetype/dejavu')
CW, CH = 10, 21
F = ImageFont.truetype(os.path.join(FONTS, 'DejaVuSansMono.ttf'), 17)
FB = ImageFont.truetype(os.path.join(FONTS, 'DejaVuSansMono-Bold.ttf'), 17)
def hx(s): return tuple(int(s[i:i+2],16) for i in (1,3,5))
def render(src, dst, scale=1):
    lines = open(src, encoding='utf-8').read().split('\n')
    w, h = map(int, lines[0].split())
    img = Image.new('RGB', (w*CW, h*CH)); d = ImageDraw.Draw(img)
    for y in range(h):
        cells = lines[1+y].split('\x1f')[:w]
        for x, c in enumerate(cells):
            sym, fg, bg, b = c.split('\x1e'); fg, bg = hx(fg), hx(bg)
            X, Y = x*CW, y*CH
            d.rectangle([X, Y, X+CW-1, Y+CH-1], fill=bg)
            o = ord(sym[0]) if sym else 32
            R = lambda x0,y0,x1,y1: d.rectangle([X+x0, Y+y0, X+x1-1, Y+y1-1], fill=fg)
            if 0x2581 <= o <= 0x2588:  # lower eighths
                k = o-0x2580; R(0, CH-round(CH*k/8), CW, CH)
            elif 0x2589 <= o <= 0x258F:  # left eighths
                k = 0x2590-o; R(0, 0, round(CW*k/8), CH)
            elif o == 0x2580: R(0,0,CW,CH//2)
            elif o == 0x2590: R(CW//2,0,CW,CH)
            elif o == 0x2594: R(0,0,CW,max(1,CH//8))
            elif 0x2800 <= o <= 0x28FF:
                bits = o-0x2800
                dots = [(0,0,0x01),(0,1,0x02),(0,2,0x04),(1,0,0x08),(1,1,0x10),(1,2,0x20),(0,3,0x40),(1,3,0x80)]
                for cx, cy, bit in dots:
                    if bits & bit:
                        px = X + 2 + cx*5; py = Y + 2 + cy*5
                        d.rectangle([px, py, px+2, py+2], fill=fg)
            elif sym in '─┈┄':
                m = Y+CH//2
                if sym == '─': d.line([X, m, X+CW, m], fill=fg)
                else:
                    n = 4 if sym=='┈' else 3
                    for i in range(n):
                        a = X + i*CW/n; d.line([a+1, m, a+CW/n-1.5, m], fill=fg)
            elif sym in '│╭╮╰╯┴':
                mx, my = X+CW//2, Y+CH//2
                if sym == '│': d.line([mx, Y, mx, Y+CH], fill=fg)
                elif sym == '┴': d.line([X, my, X+CW, my], fill=fg); d.line([mx, Y, mx, my], fill=fg)
                else:
                    r = CW//2
                    # arc corner: quarter circle joining edge midpoints
                    if sym=='╭': d.arc([mx, my, mx+2*r, my+2*r], 180, 270, fill=fg); d.line([mx+r,my,X+CW,my],fill=fg); d.line([mx,my+r,mx,Y+CH],fill=fg)
                    if sym=='╮': d.arc([mx-2*r, my, mx, my+2*r], 270, 360, fill=fg); d.line([X,my,mx-r,my],fill=fg); d.line([mx,my+r,mx,Y+CH],fill=fg)
                    if sym=='╰': d.arc([mx, my-2*r, mx+2*r, my], 90, 180, fill=fg); d.line([mx+r,my,X+CW,my],fill=fg); d.line([mx,Y,mx,my-r],fill=fg)
                    if sym=='╯': d.arc([mx-2*r, my-2*r, mx, my], 0, 90, fill=fg); d.line([X,my,mx-r,my],fill=fg); d.line([mx,Y,mx,my-r],fill=fg)
            elif sym == '▬':
                d.rectangle([X, Y+CH//2-3, X+CW-1, Y+CH//2+2], fill=fg)
            elif sym in '━╸╺':
                m = Y+CH//2
                x0 = X + (CW//2 if sym=='╺' else 0); x1 = X + (CW//2 if sym=='╸' else CW)
                d.rectangle([x0, m-1, x1-1, m+1], fill=fg)
            elif sym.strip():
                d.text((X, Y+1), sym, font=FB if b=='1' else F, fill=fg)
    if scale != 1: img = img.resize((int(img.width*scale), int(img.height*scale)), Image.LANCZOS)
    img.save(dst)
for a in sys.argv[1:]:
    render(a, a.replace('.cells', '.png'))
