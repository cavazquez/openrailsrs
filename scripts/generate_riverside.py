"""Original low-poly meshes for the 1 km electric practice. No external assets."""
from math import cos, pi, sin
from pathlib import Path
from random import Random
import struct

from generate_equipment_fixtures import shape

ROOT = Path(__file__).resolve().parents[1] / "examples/electric_supply"
# One shared palette keeps each static model to a single draw material.
COLORS = {
    "ivory": "eee9d9", "white": "fffcec", "steel": "89959c", "silver": "bdc6c7",
    "night": "10293a", "sea": "087c85", "gold": "ffb436", "glass": "28516b",
    "shine": "51809b", "ruby": "e54734", "black": "192025", "bogie": "394848",
    "slate": "4c6064", "tie": "624a39", "gravel": "716e66", "platform": "b9af95",
    "wood": "9a5331", "cream": "ebd39a", "tiles": "b34e2f", "red": "8d3825",
    "pine": "264e3b", "leaf": "518144", "sun": "879949", "hill": "6e8e54",
    "grey": "97a594", "silt": "88845e", "green": "37654c", "lime": "789747",
    "bark": "674c36", "deep": "2c4c43", "blue": "477790", "sand": "d0bd85",
}


def texture(path, size, color):
    data = bytearray(struct.pack("<4sIII4B", b"@ACE", size, size, 0, 1, 4, 0, 0))
    for y in range(size):
        for x in range(size):
            data.extend((*color(x, y), 255))
    path.write_bytes(data)


class Mesh:
    def __init__(self):
        self.faces = []
        self.uv = []

    def face(self, color, vertices, part="MAIN"):
        i = list(COLORS).index(color)
        self.uv.append(((i % 8 + .5) / 8, (i // 8 + .5) / 4))
        vertices = [[round(c, 4) for c in v] for v in vertices]
        self.faces.append((part, vertices))

    def block(self, color, x, y, z, width, height, length, *, top=1, part="MAIN"):
        """Centre X/Z, bottom Y, and optionally taper the top about the centre."""
        x0, x1 = x - width / 2, x + width / 2
        z0, z1 = z - length / 2, z + length / 2
        floor = [(x0, y, z0), (x0, y, z1), (x1, y, z1), (x1, y, z0)]
        roof = [(x + (u - x) * top, y + height, z + (v - z) * top) for u, _, v in floor]
        self.face(color, roof, part)
        if y > 0:
            self.face(color, floor[::-1], part)
        for i in range(4):
            self.face(color, [floor[i-1], floor[i], roof[i], roof[i-1]], part)

    def save(self, path, animation=None):
        shape(path, self.faces, animation or {}, "ribera.ace", face_uvs=self.uv)


def railcar(folder):
    m = Mesh()
    b = m.block
    b("bogie", 0, .46, 0, 2.54, .35, 18)
    b("sea", 0, .75, 0, 2.98, 2.44, 19.84)
    b("ivory", 0, .92, 0, 3, 2.28, 19.86)
    b("night", 0, 1.7, 0, 3.01, 1.21, 19.87)
    b("silver", 0, 3.2, 0, 3, .23, 19.84, top=.96)
    b("steel", 0, 3.43, 0, 1.62, .17, 8)
    for z in (-4.8, 4.8):
        b("slate", 0, 3.43, z, 1.9, .24, 1.35)
    for sign in (-1, 1):
        b("sea", sign * 1.505, 1.03, 0, .03, .41, 19.84)
        b("gold", sign * 1.505, 1.47, 0, .03, .07, 19.84)
        for z in (-8.8, -5.6, -3.75, -1.87, 0, 1.87, 3.75, 5.6, 8.8):
            b("glass", sign * 1.51, 1.78, z, .024, 1.04, 1.55)
            b("shine", sign * 1.526, 2.58, z, .012, .2, 1.55)
        for z in (-7.19, 7.19):
            b("sea", sign * 1.527, .86, z, .05, 2.15, 1.42)
            for side in (-1, 1):
                b("night", sign * 1.56, 1.71, z + side * .32, .02, .97, .51)
            b("night", sign * 1.56, .85, z, .026, 2.15, .026)
        # Contrasting end panels, front lights, windscreen and coupler on both cabs.
        b("gold", 0, .68, sign * 9.94, 2.94, 2.55, .12)
        b("night", 0, 1.66, sign * 10, 2.66, 1.43, .07)
        b("sea", 0, .69, sign * 10, 2.95, .34, .08)
        b("black", 0, .45, sign * 9.79, 2.8, .25, .45)
        b("bogie", 0, .55, sign * 10, .56, .38, .53)
        for s in (-1, 1):
            b("glass", s * .632, 1.78, sign * 10.04, 1.16, .99, .034)
            b("shine", s * .632, 2.57, sign * 10.06, 1.16, .19, .02)
            b("night", s * 1.09, 1.12, sign * 10, .52, .31, .12)
            b("white", s * 1.01, 1.17, sign * 10.07, .23, .19, .032)
            b("ruby", s * 1.24, 1.17, sign * 10.07, .13, .19, .032)
        b("white", 0, 2.89, sign * 10.04, .43, .09, .03)
        b("bogie", 0, .25, sign * 7, 2.52, .38, 3.25)
        for z in (sign * 7 - 1.12, sign * 7 + 1.12):
            for x in (-.72, .72):
                # Axis across the car, tread tangent to the rail top at y=0.
                for i in range(12):
                    a, c = i * pi / 6, (i + 1) * pi / 6
                    m.face("black", [(x + d, .37 + .37 * cos(t), z + .37 * sin(t))
                                     for d, t in [(-.09, a), (-.09, c), (.09, c), (.09, a)]])
    for i, z in enumerate((8, -8), 1):
        b("slate", 0, 3.42, z, 1.6, .08, 1.24)
        b("black", 0, 3.54, z, 1.91, .06, .25, part=f"PANTOGRAPH{i}")
        # The two telescopic posts follow the contact strip in four stages.
        for stage in range(1, 5):
            for side in (-1, 1):
                b("slate", side * .53, 3.01, z, .14 - stage * .016, .53, .14 - stage * .016,
                  part=f"PANTOGRAPH{i}S{stage}")
    motion = {f"PANTOGRAPH{i}": [0, 1.7, 0] for i in (1, 2)}
    for i in (1, 2):
        for stage in range(1, 5):
            motion[f"PANTOGRAPH{i}S{stage}"] = [0, stage * .425, 0]
    m.save(folder / "two_pantographs.s", motion)


def railway(folder):
    m = Mesh()
    b = m.block
    b("gravel", 0, 0, 0, 25, .12, 4.1)
    for i in range(40):
        b("tie", (i - 19.5) * .625, .12, 0, .23, .087, 2.56)
    for z in (-.753, .753):
        b("bogie", 0, .207, z, 25, .058, .105)
        b("silver", 0, .265, z, 25, .035, .071)
    m.save(folder / "via.s")
    m = Mesh()
    for z in (-.75, .75):
        m.block("black", 0, .3, z, .92, .83, .19, top=.36)
    m.block("red", 0, .95, 0, .4, .45, 2.68)
    for z in (-1, 0, 1):
        m.block("ivory", 0, .95, z, .42, .45, .32)
    m.save(folder / "tope.s")
    m = Mesh()
    b = m.block
    b("slate", 0, 0, 0, .2, 6.77, .21)
    b("silver", 0, .05, 0, .4, .8, .44)
    b("steel", 0, 5.99, 1.97, .12, .15, 4.32)
    b("slate", 0, 5.6, 3.6, .09, .41, .1)
    b("night", 0, 5.585, 3.6, 50, .03, .03)
    b("slate", 0, 6.4, 3.6, 50, .02, .02)
    for x in range(-20, 21, 10):
        b("slate", x, 5.6, 3.6, .02, .8, .02)
    m.save(folder / "catenaria.s")
    m = Mesh()
    b = m.block
    b("platform", 0, .01, 0, 54, 1.07, 5.5)
    b("gold", 0, 1.08, 2.43, 54, .015, .24)
    b("white", 0, 1.08, 2.7, 54, .015, .1)
    for i in (-1, 1):
        b("steel", i * 15.5, 1.79, -2.68, 22.6, .065, .08)
        for j in range(5):
            b("steel", i * (4.32 + 5.55 * j), 1.08, -2.68, .07, .75, .08)
    for x in (-12, -4, 4, 12):
        b("sea", x, 1.08, .9, .22, 3.37, .22)
        b("sea", x, 4.07, .25, .22, .24, 4.44)
        b("wood", x, 1.08, .39, 3.3, .46, .52)
    b("ivory", 0, 4.4, .23, 30, .17, 4.98)
    b("sea", 0, 4.56, .23, 30, .22, 4.98)
    m.save(folder / "anden.s")
    m = Mesh()
    m.block("slate", 0, .1, 0, .13, 4.58, .13)
    m.block("ivory", 0, 4.6, 0, .67, .29, .49)
    m.block("night", 0, 4.86, 0, .79, .11, .59)
    m.save(folder / "platform_lamp.s")


def landscape(folder):
    # Reed beds and narrow banks at the edge of the river. No opaque plane
    # covers the water shader, which still receives the route's true height.
    m = Mesh()
    m.block("silt", 0, .02, 0, 25, .16, 1.03, top=.9)
    for x in (-8, -7.3, -5, 3, 3.5, 3.9, 9):
        m.block("lime", x, .13, -.24, .63, .77 + .19 * sin(x), .6, top=.21)
    m.save(folder / "orilla.s")
    for n, hue in enumerate(("pine", "leaf", "sun", "green")):
        m = Mesh()
        h = (8, 5, 3.5, 6.3)[n]
        m.block("bark", 0, 0, 0, .36, h * .43, .36)
        m.block(hue, 0, h * .24, 0, h * .61, h * .54, h * .57, top=.65)
        m.block(hue, 0, h * .77, 0, h * .43, h * .26, h * .4, top=.09)
        m.save(folder / f"arbol{n}.s")
    for n, wall in enumerate(("cream", "ivory", "wood")):
        m = Mesh()
        b = m.block
        b(wall, 0, 0, 0, 12, 4.3, 7)
        b(("red", "slate", "tiles")[n], 0, 4.3, 0, 13, 1.9, 8, top=.63)
        b("wood", 3, 4.4, 1, .7, 2.7, .76)
        for s in (-1, 1):
            b("sea", 0, 0, 3.5 * s, 1.3, 2.82, .09)
            for x in (-4.46, -2.3, 2.3, 4.46):
                b("white", x, 1.11, s * 3.51, 1.42, 1.77, .08)
                b("glass", x, 1.22, s * 3.56, 1.23, 1.56, .04)
                b("ivory", x, 1.23, s * 3.6, .1, 1.54, .04)
            for z in (-1.65, 1.65):
                b("ivory", s * 6, 1.1, z, .08, 1.84, 1.62)
                b("glass", s * 6.06, 1.21, z, .056, 1.62, 1.4)
                b("ivory", s * 6.09, 1.21, z, .05, 1.62, .11)
        m.save(folder / f"casa{n}.s")


def generate(root=ROOT):
    route = root / "route"
    shapes = route / "SHAPES"
    vehicles = root / "vehicles"
    for folder in (shapes, vehicles, route / "TERRTEX", route / "TEXTURES", route / "WORLD"):
        folder.mkdir(exist_ok=True, parents=True)
    (route / "equipment.trk").write_text(
        'SIMISA@@@@@@@@@@JINX0r0t______\nTr_RouteFile ( RouteID ( "equipment_electric_supply" ) '
        'Name ( "Paseo de la Ribera" ) Electrified ( On ) MaxLineVoltage ( 25000 ) '
        'OverheadWireHeight ( 5.3 ) )\n')
    rng = Random(905)
    palette = [bytes.fromhex(c) for c in COLORS.values()]
    for folder in (vehicles, route / "TEXTURES"):
        texture(folder / "ribera.ace", 128, lambda x, y: palette[(y // 32) * 8 + x // 16])
    for file, rgb, noise in [("grass", (121, 155, 86), 13), ("microtex", (180, 180, 180), 9)]:
        def sample(x, y):
            delta = rng.randint(-noise, noise)
            return tuple(channel + delta for channel in rgb)
        texture(route / "TERRTEX" / f"{file}.ace", 128, sample)
    texture(route / "TEXTURES/agua.ace", 32, lambda x, y: (66, 124, 142))
    railcar(vehicles)
    railway(shapes)
    landscape(shapes)
    terrain = route / "TERRAIN"
    terrain.mkdir(exist_ok=True)
    # Use the original tutorial patch layout. Map U and V onto
    # independent axes so the grass does not smear into diagonal stripes.
    template = ROOT.parent / "player_lab/route/TERRAIN/+000000+000000.y"
    patch = "( 0.06225586 )\n            ( 0.06225586 )\n            ( 0.0 )\n            ( 0.0 )"
    if template.read_text().count(patch) != 256:
        raise ValueError("Unexpected terrain UV layout")
    source = template.read_text().replace(
        patch, "( 0.0625 )\n            ( 0.0 )\n            ( 0.0 )\n            ( 0.0625 )")
    # Keep all station approaches flat. Beyond the poplars a rolling horizon
    # also hides the edge of the synthetic tile from a driver's eye.
    for tile in (0, 1):
        prefix = f"+{tile:06d}+000000"
        (terrain / f"{prefix}.y").write_text(source.replace("+000000+000000", prefix))
        heights = []
        for z in range(-1024, 1024, 8):
            for local in range(-1024, 1024, 8):
                x = local + 2048 * tile
                edge = max(abs(z) - 90, -x - 142, x - 1110, 0)
                ridge = 28 + 11 * sin(x / 69) + 8 * cos(z / 43 + x / 28) + 6 * cos(z / 77)
                heights.append(round(4 * min(1, edge / 110) * ridge))
        (terrain / f"{prefix}_y.raw").write_bytes(struct.pack("<65536H", *heights))
        (terrain / f"{prefix}_f.raw").write_bytes(bytes(65536))
    items = ([], [])

    def place(model, x, z, *, water=False):
        tile = int(x >= 1024)
        local_x = x - 2048 * tile
        kind, ext = ("HWater", "ace") if water else ("Static", "s")
        y = .12 if water else 0.
        config = "Size 100.0 38.0" if water else "QDirection 0.0 0.0 0.0 1.0"
        items[tile].append(f' ( {kind} ( UiD {len(items[tile])+1} ) ( FileName "{model}.{ext}" ) '
                           f'( Position {local_x:.2f} {y:.2f} {z:.2f} ) ( {config} ) )')

    # The route has a straight logical graph, without a native TDB. Lay visual
    # meshes over its X axis, including the 20 m behind the departure marker.
    for x in range(-25, 1001, 25):
        place("via", x + 12.5, 0)
    for x in range(-30, 1021, 50):
        place("catenaria", x, -3.6)
    for stop in (0, 500, 1000):
        place("anden", stop - 10, -4.8)
        place("casa0", stop - 10, -13)
        for side in (-1, 1):
            place("platform_lamp", stop - 10 + side * 21, -4.2)
    for x in (-24, 1010):
        place("tope", x, 0)
    for x in (-52, -69, 1035, 1052):
        place("casa1", x, 0)
        place("casa2", x + 3, -15)
    for x in range(-132, 1096, 12):
        clearance = min(abs(x - (stop - 10)) for stop in (0, 500, 1000))
        for side in (-1, 1):
            place(f"arbol{rng.randrange(4)}", x + rng.uniform(-3, 3), side * rng.uniform(54, 86))
        if clearance > 40 and -42 < x < 1030:
            place(f"arbol{rng.randrange(4)}", x, -rng.uniform(7, 16))
            if x % 36 == 0:
                place(f"casa{rng.randrange(3)}", x, -rng.uniform(24, 37))
        if x % 24 == 0 and clearance > 65 and -42 < x < 1030:
            place(f"arbol{rng.randrange(4)}", x + rng.uniform(-7, 7), rng.uniform(8.8, 10.4))
    for x in range(-125, 1101, 25):
        for z in (12.1, 49.9):
            place("orilla", x, z)
    for x in range(-100, 1101, 100):
        place("agua", x, 31, water=True)
    for tile, entries in enumerate(items):
        sign = "+" if tile else "-"
        (route / f"WORLD/w{sign}{tile:06d}-000000.w").write_text(
            "SIMISA@@@@@@@@@@JINX0w0t______\n( Tr_Worldfile\n" + "\n".join(entries) + "\n)\n")


if __name__ == "__main__":
    generate()
