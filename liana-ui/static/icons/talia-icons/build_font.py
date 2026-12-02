#!/usr/bin/env python3
"""Builds talia-icons.ttf, the one icon font of Talia Desktop (decided 2026-11-14).

The icons are the Talia iPhone app's: the Tabler outline set (MIT, stroke 2 on
a 24 grid; see LICENSE-tabler-icons.txt), cut down to the glyphs icon.rs uses,
plus the app's own drawn marks (the key, the vault, the refresh arrow with its
head at the top left, the recovery mark: three arrows chasing round a circle,
and the Rescue parachute) and three solid Tabler glyphs.

    python3 build_font.py <unpacked @tabler/icons-webfont package> [out.ttf]

The parachute is Tabler's "parachute", the iPhone app's Rescue icon (its
ParachuteIcon), drawn here from the icon's own four paths so that it can be
added without the Tabler package (decided 2026-11-30):

    python3 build_font.py --add-parachute [talia-icons.ttf]

The crown, the iPhone app's Elite Services icon, is added the same way
(decided 2026-11-30):

    python3 build_font.py --add-crown [talia-icons.ttf]

The address book, the contacts mark in Send's address field, is added the
same way (decided 2026-11-30):

    python3 build_font.py --add-address-book [talia-icons.ttf]

The iPhone app's account and Elite Services icons (users-group, star,
diamond, headset, phone, logout and its limit gauge) and Send's ⇅ between
money and BTC (arrows-sort) are drawn from the app's own SVG paths and added
the same way (decided 2026-11-30):

    python3 build_font.py --add-phone-icons [talia-icons.ttf]

Needs fontTools. Every glyph is enlarged by SCALE about the middle of the icon
box, so an icon takes about the room the Bootstrap glyph before it took and no
layout moves.
"""
import math
import re
import sys
from pathlib import Path

from fontTools import subset
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables import ttProgram

FAMILY = "talia-icons"
EM = 1000
ASCENT = 900  # Tabler's icon box runs from -100 to 900.
MID = (500.0, 400.0)
SCALE = 1.1

# Tabler outline glyphs, kept at Tabler's own codepoints.
OUTLINE = """
x arrow-down arrow-up arrow-right corner-down-right chevron-right chevron-left
chevron-down chevron-up plug download wallet currency-bitcoin box user
info-circle plus minus alert-triangle shield lock cpu trash network check
file-export file-import tool link clipboard usb device-usb server login-2
list-details building coins settings clock pencil qrcode copy repeat history
circle-check circle-x scale scan
""".split()

# Solid Tabler glyphs, moved to codepoints of our own.
FILLED = {"clock": 0xE010, "alert-triangle": 0xE011}

# Our own marks.
KEY, VAULT, REFRESH, DOT, RECOVERY, PARACHUTE = 0xE000, 0xE001, 0xE002, 0xE003, 0xE004, 0xE005
CROWN = 0xE006
ADDRESS_BOOK = 0xE007
# The iPhone app's account and Elite Services icons (decided 2026-11-30).
USERS_GROUP, STAR, HEADSET, LOGOUT, LIMIT_GAUGE = 0xE008, 0xE009, 0xE00A, 0xE00B, 0xE00C
DIAMOND, PHONE = 0xE00D, 0xE00E
# Send's ⇅ between money and BTC (decided 2026-11-30).
ARROWS_SORT = 0xE00F


def codepoints(css):
    pairs = re.findall(r'\.ti-([a-z0-9-]+):before\s*\{\s*content:\s*"\\([0-9a-f]+)"', css)
    return {name: int(code, 16) for name, code in pairs}


class Draw:
    """Closed shapes on an SVG view box (y down), written as TrueType contours."""

    def __init__(self, view):
        self.pen = TTGlyphPen(None)
        self.unit = EM / view

    def _pt(self, x, y):
        return (round(x * self.unit), round(ASCENT - y * self.unit))

    def _path(self, points, hole):
        # points: ("L", x, y) or ("Q", cx, cy, x, y), clockwise on screen.
        if hole:
            rev, n = [], len(points)
            ends = [p[-2:] for p in points]
            for i in range(n - 1, -1, -1):
                prev = ends[i - 1]
                if points[i][0] == "Q":
                    rev.append(("Q", points[i][1], points[i][2], *prev))
                else:
                    rev.append(("L", *prev))
            start, points = ends[-1], rev
        else:
            start = points[-1][-2:]
        self.pen.moveTo(self._pt(*start))
        for p in points:
            if p[0] == "L":
                self.pen.lineTo(self._pt(p[1], p[2]))
            else:
                self.pen.qCurveTo(self._pt(p[1], p[2]), self._pt(p[3], p[4]))
        self.pen.closePath()

    @staticmethod
    def _arc(cx, cy, r, a0, a1, steps):
        out, step = [], (a1 - a0) / steps
        for i in range(steps):
            m, e = a0 + step * (i + 0.5), a0 + step * (i + 1)
            k = r / math.cos(step / 2)
            out.append(("Q", cx + k * math.cos(m), cy + k * math.sin(m),
                        cx + r * math.cos(e), cy + r * math.sin(e)))
        return out

    def disc(self, cx, cy, r, hole=False):
        self._path(self._arc(cx, cy, r, 0, 2 * math.pi, 8), hole)

    def ring(self, cx, cy, r, width):
        self.disc(cx, cy, r + width / 2)
        self.disc(cx, cy, r - width / 2, hole=True)

    def round_rect(self, x, y, w, h, r, hole=False):
        q = math.pi / 2
        pts = [("L", x + w - r, y)] + self._arc(x + w - r, y + r, r, -q, 0, 2)
        pts += [("L", x + w, y + h - r)] + self._arc(x + w - r, y + h - r, r, 0, q, 2)
        pts += [("L", x + r, y + h)] + self._arc(x + r, y + h - r, r, q, 2 * q, 2)
        pts += [("L", x, y + r)] + self._arc(x + r, y + r, r, 2 * q, 3 * q, 2)
        self._path(pts, hole)

    def rect(self, x, y, w, h):
        self._path([("L", x + w, y), ("L", x + w, y + h), ("L", x, y + h), ("L", x, y)], False)

    def line(self, x1, y1, x2, y2, width, round_caps=False):
        """A horizontal or vertical stroke."""
        half = width / 2
        x, y = min(x1, x2) - half, min(y1, y2) - half
        w, h = abs(x2 - x1) + width, abs(y2 - y1) + width
        if round_caps:
            self.round_rect(x, y, w, h, half)
        elif x1 == x2:
            self.rect(x, y + half, w, h - width)
        else:
            self.rect(x + half, y, w - width, h)

    def polygon(self, pts):
        """A straight-edged shape, turned clockwise on screen whatever its order."""
        area = sum(x1 * y2 - x2 * y1 for (x1, y1), (x2, y2) in zip(pts, pts[1:] + pts[:1]))
        if area < 0:
            pts = pts[::-1]
        self._path([("L", x, y) for x, y in pts], False)

    def stroke(self, x1, y1, x2, y2, width):
        """A straight stroke in any direction, with round caps."""
        length = math.hypot(x2 - x1, y2 - y1)
        nx, ny = -(y2 - y1) / length * width / 2, (x2 - x1) / length * width / 2
        self.polygon([(x1 + nx, y1 + ny), (x2 + nx, y2 + ny), (x2 - nx, y2 - ny), (x1 - nx, y1 - ny)])
        self.disc(x1, y1, width / 2)
        self.disc(x2, y2, width / 2)

    def arc_stroke(self, cx, cy, r, width, a0, a1):
        """A stroke along a circle from angle a0 to a1 (radians, clockwise on
        screen), with a round cap at its start."""
        ro, ri = r + width / 2, r - width / 2
        pts = [("L", cx + ro * math.cos(a0), cy + ro * math.sin(a0))]
        pts += self._arc(cx, cy, ro, a0, a1, 4)
        pts += [("L", cx + ri * math.cos(a1), cy + ri * math.sin(a1))]
        pts += self._arc(cx, cy, ri, a1, a0, 4)
        self._path(pts, False)
        self.disc(cx + r * math.cos(a0), cy + r * math.sin(a0), width / 2)

    def glyph(self):
        g = self.pen.glyph()
        g.program = ttProgram.Program()
        g.program.fromBytecode(b"")
        # The strokes overlap: tell the rasterizer (OVERLAP_SIMPLE).
        g.flags[0] |= 0x40
        return g


def key_glyph():
    """KeyIcon.tsx, "THE key icon" of the app: a bow, a shaft and two teeth."""
    d = Draw(24)
    d.ring(8, 12, 4.5, 2.4)
    d.line(12.5, 12, 20.5, 12, 2.4, round_caps=True)
    d.line(17, 12, 17, 16, 2.4, round_caps=True)
    d.line(20.5, 12, 20.5, 15, 2.4, round_caps=True)
    return d.glyph()


def vault_glyph():
    """VaultIcon.tsx (assets/tabs/vault.svg), the app's Vault tab: a safe."""
    d = Draw(48)
    d.round_rect(4.5, 4.5, 39, 35, 5.5)
    d.round_rect(7.5, 7.5, 33, 29, 2.5, hole=True)
    d.ring(22, 22, 9, 3)
    d.disc(22, 22, 2)
    d.line(22, 13, 22, 17, 2.5)
    d.line(22, 27, 22, 31, 2.5)
    d.line(13, 22, 17, 22, 2.5)
    d.line(27, 22, 31, 22, 2.5)
    d.line(37, 17, 37, 27, 3, round_caps=True)
    d.rect(10, 38, 7, 4)
    d.rect(31, 38, 7, 4)
    return d.glyph()


def recovery_glyph():
    """Recovery: three arrows chasing round a circle (RK 2026-11-14: arrows
    like the "process" mark, without the gear in the middle)."""
    d = Draw(24)
    cx = cy = 12
    r, width, arm = 8.4, 2.0, 3.6
    for start in (190, 310, 70):
        a0, a1 = math.radians(start), math.radians(start + 92)
        d.arc_stroke(cx, cy, r, width, a0, a1)
        tip = (cx + r * math.cos(a1), cy + r * math.sin(a1))
        back = (math.sin(a1), -math.cos(a1))  # against the clockwise motion
        for turn in (math.radians(45), math.radians(-45)):
            bx = back[0] * math.cos(turn) - back[1] * math.sin(turn)
            by = back[0] * math.sin(turn) + back[1] * math.cos(turn)
            d.stroke(tip[0], tip[1], tip[0] + arm * bx, tip[1] + arm * by, width)
    return d.glyph()


def parachute_glyph():
    """Tabler "parachute" (ParachuteIcon in the iPhone app), stroke 2 on the
    24 grid: the canopy's half circle, its three scallops, and the lines down
    to the point they meet at."""
    d = Draw(24)
    width = 2.0
    # 'M22 12a10 10 0 1 0 -20 0': the canopy, from the left over the top.
    d.arc_stroke(12, 12, 10, width, math.pi, 2 * math.pi)
    # The scallops: three half ellipses along the canopy's base, 3 high.
    for x0, x1 in ((2, 8.5), (8.5, 15.5), (15.5, 22)):
        cx, rx, ry, steps = (x0 + x1) / 2, (x1 - x0) / 2, 3.0, 12
        pts = [(cx - rx * math.cos(math.pi * i / steps), 12 - ry * math.sin(math.pi * i / steps))
               for i in range(steps + 1)]
        for (ax, ay), (bx, by) in zip(pts, pts[1:]):
            d.stroke(ax, ay, bx, by, width)
    # 'M2 12l10 10l-3.5 -10' and 'M15.5 12l-3.5 10l10 -10': the lines.
    for x in (2, 8.5, 15.5, 22):
        d.stroke(x, 12, 12, 22, width)
    return d.glyph()


def crown_glyph():
    """Tabler "crown", the iPhone app's Elite Services icon (decided
    2026-11-30), stroke 2 on the 24 grid: 'M12 6l4 6l5 -4l-2 10h-14l-2 -10l5
    4z', each side a stroke with round ends, so the corners are round as
    Tabler's joins are."""
    d = Draw(24)
    width = 2.0
    pts = [(12, 6), (16, 12), (21, 8), (19, 18), (5, 18), (3, 8), (8, 12)]
    for (ax, ay), (bx, by) in zip(pts, pts[1:] + pts[:1]):
        d.stroke(ax, ay, bx, by, width)
    return d.glyph()


def address_book_glyph():
    """Tabler "address-book", the contacts mark in Send's address field
    (decided 2026-11-30), stroke 2 on the 24 grid: the book 'M20 6v12a2 2 0 0
    1 -2 2h-10a2 2 0 0 1 -2 -2v-12a2 2 0 0 1 2 -2h10a2 2 0 0 1 2 2z', the
    person's head (a circle of 2 at 13,11) and shoulders 'M10 16h6', and the
    three tabs 'M4 8h3', 'M4 12h3', 'M4 16h3'."""
    d = Draw(24)
    width = 2.0
    d.round_rect(5, 3, 16, 18, 3)
    d.round_rect(7, 5, 12, 14, 1, hole=True)
    d.ring(13, 11, 2, width)
    d.line(10, 16, 16, 16, width, round_caps=True)
    for y in (8, 12, 16):
        d.line(4, y, 7, y, width, round_caps=True)
    return d.glyph()


def dot_glyph():
    """A solid dot that fills the em, as Bootstrap's circle-fill did."""
    d = Draw(24)
    d.disc(12, 12, 10.9)
    return d.glyph()


def add(font, name, glyph, code):
    font.setGlyphOrder(font.getGlyphOrder() + [name])
    font["glyf"][name] = glyph
    font["hmtx"][name] = (EM, 0)
    for table in font["cmap"].tables:
        if table.isUnicode():
            table.cmap[code] = name


def main():
    package = Path(sys.argv[1])
    out = Path(sys.argv[2]) if len(sys.argv) > 2 else Path(__file__).with_name("talia-icons.ttf")
    dist = package / "dist"
    names = codepoints((dist / "tabler-icons.css").read_text())
    filled_names = codepoints((dist / "tabler-icons-filled.css").read_text())

    font = TTFont(dist / "fonts" / "tabler-icons.ttf")
    options = subset.Options()
    options.layout_features = []
    options.glyph_names = True
    options.notdef_outline = False
    options.name_IDs = [1, 2, 3, 4, 5, 6]
    options.drop_tables += ["GSUB"]
    cut = subset.Subsetter(options)
    cut.populate(unicodes=[names[n] for n in OUTLINE])
    cut.subset(font)

    solid = TTFont(dist / "fonts" / "tabler-icons-filled.ttf")
    solid_cmap, solid_glyf = solid.getBestCmap(), solid["glyf"]
    for name, code in FILLED.items():
        glyph = solid_glyf[solid_cmap[filled_names[name]]]
        glyph.expand(solid_glyf)
        assert glyph.numberOfContours > 0, name
        add(font, name + "-filled", glyph, code)

    glyf = font["glyf"]
    # The app's RefreshIcon is Tabler's rotate-clockwise upside down.
    whole = TTFont(dist / "fonts" / "tabler-icons.ttf")
    refresh = TTGlyphPen(None)
    whole.getGlyphSet()[whole.getBestCmap()[names["rotate-clockwise"]]].draw(refresh)
    refresh = refresh.glyph()
    refresh.coordinates.scale((1, -1))
    refresh.coordinates.translate((0, 2 * MID[1]))
    add(font, "talia-refresh", refresh, REFRESH)

    for name in font.getGlyphOrder():
        glyph = glyf[name]
        if glyph.numberOfContours == 0:
            continue
        assert glyph.numberOfContours > 0, f"composite glyph {name}"
        glyph.expand(glyf)
        glyph.coordinates.translate((-MID[0], -MID[1]))
        glyph.coordinates.scale((SCALE, SCALE))
        glyph.coordinates.translate(MID)
        glyph.coordinates.toInt()

    add(font, "talia-key", key_glyph(), KEY)
    add(font, "talia-vault", vault_glyph(), VAULT)
    add(font, "talia-recovery", recovery_glyph(), RECOVERY)
    add(font, "talia-parachute", parachute_glyph(), PARACHUTE)
    add(font, "talia-crown", crown_glyph(), CROWN)
    for name in ("talia-key", "talia-vault", "talia-recovery", "talia-parachute", "talia-crown"):
        glyph = glyf[name]
        glyph.coordinates.translate((-MID[0], -MID[1]))
        glyph.coordinates.scale((SCALE, SCALE))
        glyph.coordinates.translate(MID)
        glyph.coordinates.toInt()
    add(font, "talia-dot", dot_glyph(), DOT)

    for name in font.getGlyphOrder():
        glyph = glyf[name]
        glyph.recalcBounds(glyf)
        font["hmtx"][name] = (EM, getattr(glyph, "xMin", 0) if glyph.numberOfContours else 0)

    for record in font["name"].names:
        if record.nameID in (1, 4):
            record.string = FAMILY
        elif record.nameID == 6:
            record.string = FAMILY
        elif record.nameID == 3:
            record.string = FAMILY + " (Tabler Icons subset, MIT)"
    font["maxp"].numGlyphs = len(font.getGlyphOrder())
    font.save(out)
    print(out, out.stat().st_size, "bytes,", len(font.getGlyphOrder()), "glyphs")


def add_parachute():
    """Adds the parachute to a built font, sized as main() sizes our marks."""
    add_mark("talia-parachute", parachute_glyph(), PARACHUTE)


def add_crown():
    """Adds the crown to a built font, as the parachute is added."""
    add_mark("talia-crown", crown_glyph(), CROWN)


def add_address_book():
    """Adds the address book to a built font, as the parachute is added."""
    add_mark("talia-address-book", address_book_glyph(), ADDRESS_BOOK)


def svg_polylines(d, curve_steps=12):
    """The points an SVG path visits, one list per subpath: lines as they are,
    arcs and cubic curves cut into `curve_steps` straight pieces."""
    tokens = re.findall(r"[MmLlHhVvAaCcZz]|-?(?:\d+\.?\d*|\.\d+)(?:e-?\d+)?", d)
    out, cur, x, y, sx, sy, cmd, i = [], [], 0.0, 0.0, 0.0, 0.0, None, 0

    def num():
        nonlocal i
        v = float(tokens[i])
        i += 1
        return v

    while i < len(tokens):
        if re.match(r"[A-Za-z]", tokens[i]):
            cmd = tokens[i]
            i += 1
            if cmd in "Zz":
                cur.append((sx, sy))
                x, y = sx, sy
                continue
        rel = cmd.islower()
        c = cmd.upper()
        if c == "M":
            nx, ny = num(), num()
            if rel:
                nx, ny = x + nx, y + ny
            if len(cur) > 1:
                out.append(cur)
            cur, x, y, sx, sy = [(nx, ny)], nx, ny, nx, ny
            cmd = "l" if rel else "L"
        elif c == "L":
            nx, ny = num(), num()
            if rel:
                nx, ny = x + nx, y + ny
            x, y = nx, ny
            cur.append((x, y))
        elif c == "H":
            nx = num()
            x = x + nx if rel else nx
            cur.append((x, y))
        elif c == "V":
            ny = num()
            y = y + ny if rel else ny
            cur.append((x, y))
        elif c == "C":
            pts = [num() for _ in range(6)]
            if rel:
                pts = [p + (x if k % 2 == 0 else y) for k, p in enumerate(pts)]
            x1, y1, x2, y2, ex, ey = pts
            for k in range(1, curve_steps + 1):
                t = k / curve_steps
                u = 1 - t
                cur.append((u**3 * x + 3 * u * u * t * x1 + 3 * u * t * t * x2 + t**3 * ex,
                            u**3 * y + 3 * u * u * t * y1 + 3 * u * t * t * y2 + t**3 * ey))
            x, y = ex, ey
        elif c == "A":
            rx, ry, rot, large, sweep, ex, ey = (num() for _ in range(7))
            if rel:
                ex, ey = x + ex, y + ey
            cur.extend(_arc_points(x, y, rx, ry, rot, large, sweep, ex, ey, curve_steps))
            x, y = ex, ey
        else:
            raise ValueError(f"path command {cmd} is not read here")
    if len(cur) > 1:
        out.append(cur)
    return out


def _arc_points(x1, y1, rx, ry, rot, large, sweep, x2, y2, steps):
    """An SVG arc as points, by the spec's endpoint-to-centre conversion."""
    if rx == 0 or ry == 0 or (x1, y1) == (x2, y2):
        return [(x2, y2)]
    phi = math.radians(rot)
    cp, sp = math.cos(phi), math.sin(phi)
    dx, dy = (x1 - x2) / 2, (y1 - y2) / 2
    x1p, y1p = cp * dx + sp * dy, -sp * dx + cp * dy
    rx, ry = abs(rx), abs(ry)
    lam = (x1p / rx) ** 2 + (y1p / ry) ** 2
    if lam > 1:
        rx, ry = rx * math.sqrt(lam), ry * math.sqrt(lam)
    num_ = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p
    den = rx * rx * y1p * y1p + ry * ry * x1p * x1p
    co = math.sqrt(max(0.0, num_ / den)) * (-1 if large == sweep else 1)
    cxp, cyp = co * rx * y1p / ry, -co * ry * x1p / rx
    cx = cp * cxp - sp * cyp + (x1 + x2) / 2
    cy = sp * cxp + cp * cyp + (y1 + y2) / 2

    def ang(ux, uy, vx, vy):
        a = math.atan2(ux * vy - uy * vx, ux * vx + uy * vy)
        return a

    t1 = ang(1, 0, (x1p - cxp) / rx, (y1p - cyp) / ry)
    dt = ang((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry)
    if not sweep and dt > 0:
        dt -= 2 * math.pi
    elif sweep and dt < 0:
        dt += 2 * math.pi
    n = max(2, int(steps * abs(dt) / (math.pi / 2)))
    pts = []
    for k in range(1, n + 1):
        t = t1 + dt * k / n
        ex, ey = rx * math.cos(t), ry * math.sin(t)
        pts.append((cp * ex - sp * ey + cx, sp * ex + cp * ey + cy))
    return pts


def svg_glyph(paths, width=2.0):
    """A Tabler-style outline icon (stroke 2 on the 24 grid) from its SVG
    paths: each piece a stroke with round ends, so joins are round as
    Tabler's are."""
    d = Draw(24)
    for path in paths:
        for line in svg_polylines(path):
            for (ax, ay), (bx, by) in zip(line, line[1:]):
                if math.hypot(bx - ax, by - ay) > 1e-6:
                    d.stroke(ax, ay, bx, by, width)
    return d.glyph()


# The iPhone app's own paths (TablerIcons.tsx, walletIcons.tsx).
PHONE_ICONS = {
    "talia-users-group": (USERS_GROUP, [
        "M10 13a2 2 0 1 0 4 0a2 2 0 0 0 -4 0",
        "M8 21v-1a2 2 0 0 1 2 -2h4a2 2 0 0 1 2 2v1",
        "M15 5a2 2 0 1 0 4 0a2 2 0 0 0 -4 0",
        "M17 10h2a2 2 0 0 1 2 2v1",
        "M5 5a2 2 0 1 0 4 0a2 2 0 0 0 -4 0",
        "M3 13v-1a2 2 0 0 1 2 -2h2",
    ]),
    "talia-star": (STAR, [
        "M12 17.75l-6.172 3.245l1.179 -6.873l-5 -4.867l6.9 -1l3.086 -6.253l3.086 6.253l6.9 1l-5 4.867l1.179 6.873l-6.158 -3.245",
    ]),
    "talia-headset": (HEADSET, [
        "M4 14v-3a8 8 0 1 1 16 0v3",
        "M18 19c0 1.657 -2.686 3 -6 3",
        "M4 14a2 2 0 0 1 2 -2h1a2 2 0 0 1 2 2v3a2 2 0 0 1 -2 2h-1a2 2 0 0 1 -2 -2v-3",
        "M15 14a2 2 0 0 1 2 -2h1a2 2 0 0 1 2 2v3a2 2 0 0 1 -2 2h-1a2 2 0 0 1 -2 -2v-3",
    ]),
    "talia-logout": (LOGOUT, [
        "M14 8v-2a2 2 0 0 0 -2 -2h-7a2 2 0 0 0 -2 2v12a2 2 0 0 0 2 2h7a2 2 0 0 0 2 -2v-2",
        "M9 12h12l-3 -3",
        "M18 15l3 -3",
    ]),
    "talia-diamond": (DIAMOND, [
        "M6 5h12l3 5l-8.5 9.5a.7 .7 0 0 1 -1 0l-8.5 -9.5l3 -5",
        "M10 12l-2 -2.2l.6 -1",
    ]),
    "talia-phone": (PHONE, [
        "M5 4h4l2 5l-2.5 1.5a11 11 0 0 0 5 5l1.5 -2.5l5 2v4a2 2 0 0 1 -2 2a16 16 0 0 1 -15 -15a2 2 0 0 1 2 -2",
    ]),
    "talia-arrows-sort": (ARROWS_SORT, [
        "M3 9l4 -4l4 4m-4 -4v14",
        "M21 15l-4 4l-4 -4m4 4v-14",
    ]),
    "talia-limit-gauge": (LIMIT_GAUGE, [
        "M5.636 19.364a9 9 0 1 1 12.728 0",
        "M18.364 5.636l-2.12 2.12",
        "M11 12a1 1 0 1 0 2 0a1 1 0 1 0 -2 0",
        "M11.66 11.06l-1.54 -4.23",
    ]),
}


def add_phone_icons():
    """Adds the iPhone app's account and Elite Services icons the font does
    not hold yet."""
    path = Path(sys.argv[2]) if len(sys.argv) > 2 else Path(__file__).with_name("talia-icons.ttf")
    held = set(TTFont(path).getGlyphOrder())
    for name, (code, paths) in PHONE_ICONS.items():
        if name not in held:
            add_mark(name, svg_glyph(paths), code)


def add_mark(name, drawn, code):
    """Adds one of our marks to a built font, sized as main() sizes them."""
    path = Path(sys.argv[2]) if len(sys.argv) > 2 else Path(__file__).with_name("talia-icons.ttf")
    font = TTFont(path)
    assert name not in font.getGlyphOrder(), f"the font already holds {name}"
    add(font, name, drawn, code)
    glyph = font["glyf"][name]
    glyph.coordinates.translate((-MID[0], -MID[1]))
    glyph.coordinates.scale((SCALE, SCALE))
    glyph.coordinates.translate(MID)
    glyph.coordinates.toInt()
    glyph.recalcBounds(font["glyf"])
    font["hmtx"][name] = (EM, glyph.xMin)
    font["maxp"].numGlyphs = len(font.getGlyphOrder())
    font.save(path)
    print(path, path.stat().st_size, "bytes,", len(font.getGlyphOrder()), "glyphs")


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--add-parachute":
        add_parachute()
    elif len(sys.argv) > 1 and sys.argv[1] == "--add-crown":
        add_crown()
    elif len(sys.argv) > 1 and sys.argv[1] == "--add-address-book":
        add_address_book()
    elif len(sys.argv) > 1 and sys.argv[1] == "--add-phone-icons":
        add_phone_icons()
    else:
        main()
