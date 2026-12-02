"""The drowned records trench. Built below the Vault using the chamber baker's primitives."""


# The longitudinal wall runs away from the player; its battered left cheek opens
# into loading ledges. These are bed elevations, not the tops of the cargo.
_LEVELS = ((2.14, 2.52, -4.54), (1.58, 3.51, -4.67), (.61, 5.89, -5.75),
           (-.46, 8.41, -6.82), (-1.46, 10.82, -7.90), (-1.99, 12.54, -8.62))
_YAW = math.radians(25)
_C, _S = math.cos(_YAW), math.sin(_YAW)


def _at(level, across, back, up):
    x, y, z = level
    return x + _C * across - _S * back, y + _S * across + _C * back, z + up


def _bank(rnd, earth, crust, shale, far_earth, far_crust):
    # Keep one continuous scarp on the outside of the cut. Between levels only
    # the wall spine survives: the exposed water in these bites is the trench.
    bm = bmesh.new()
    rings = []

    def section(level, back, inner, crest, distant):
        lift = rnd.uniform(-.035, .035)
        lip = rnd.uniform(-.06, .06) + inner
        outline = ((lip - .04, -.16), (lip + .14, -.018), (.94, -.012),
                   (1.10, crest - .11), (1.35, crest + lift), (1.56, crest - .12),
                   (1.63, -.38), (1.36, -.65), (lip + .22, -.58 + lift),
                   (lip - .10, -.35 + lift))
        ring = [bm.verts.new(_at(level, u, back, h)) for u, h in outline]
        if rings:
            prev = rings[-1]
            for j, near_index in enumerate((1, 0, 2, 0, 1, 2, 2, 2, 2, 0)):
                k = (j + 1) % len(ring)
                f = bm.faces.new((prev[j], prev[k], ring[k], ring[j]))
                f.material_index = (3 if near_index != 1 else 4) if distant else near_index
        rings.append(ring)

    for i, level in enumerate(_LEVELS):
        width = (-1.46, -1.56, -1.27, -1.02, -.86, -.62)[i]
        section(level, -.43, width + .14, .33, i >= 3)
        section(level, .11, width - .07, .43, i >= 3)
        section(level, .44, width + .20, .38, i >= 3)
        if i + 1 < len(_LEVELS):
            following = _LEVELS[i + 1]
            neck = tuple((a + b) * .5 for a, b in zip(level, following))
            section(neck, 0, .66, .27, i >= 2)
    bm.faces.new(rings[0][::-1]).material_index = 2
    bm.faces.new(rings[-1]).material_index = 3
    bank = new_obj(bm, "cut archive trench and alluvial benches", (0, 0, 0), (0, 0, 0), earth)
    for m in (crust, shale, far_earth, far_crust):
        bank.data.materials.append(m)


def _case(level, u, iron, rim, tape, marked):
    # Former dispatch strongboxes, still closed. The pressed lid overhangs the
    # blue-black tub; a single binder folds over it and traps the waybill.
    def part(du, v, h, size, m, name, bevel):
        box(_at(level, u + du, v, h), size, m, rot=(0, 0, _YAW), bev=bevel, name=name)

    part(0, 0, .206, (.65, .56, .48), iron, "submerged dispatch case", .046)
    part(0, 0, .448, (.69, .59, .105), rim, "pressed case lid", .038)
    part(-.204, 0, .484, (.082, .576, .057), tape, "transit binder crown", .009)
    part(-.204, -.278, .294, (.082, .048, .36), tape, "transit binder tongue", .010)
    if marked:
        # Two surfaces of one crimped envelope plate rather than small writing.
        bm = bmesh.new()
        verts = [bm.verts.new((x, y, z)) for x, y, z in
                 ((-.13, 0, -.085), (.13, 0, -.085), (.13, 0, .085),
                  (-.13, 0, .085), (.012, -.021, -.019))]
        bm.faces.new((verts[0], verts[1], verts[4]))
        bm.faces.new((verts[1], verts[2], verts[4]))
        bm.faces.new((verts[3], verts[0], verts[4]))
        bm.faces.new((verts[2], verts[3], verts[4])).material_index = 1
        plate = new_obj(bm, "pressed postal cartouche", _at(level, u + .064, -.284, .285),
                        (0, 0, _YAW), tape)
        plate.data.materials.append(rim)


def _wreck(level, shell, chine, fracture_metal, lining, seal):
    # A long aft pressure shell, heeled onto the torn saddle. The nose is gone.
    # Model the mouth, thickness and recessed bulkhead, not a dark painted disk.
    loc = _at(level, .30, -.03, .31)
    rot = (math.radians(-19), math.radians(-17), math.radians(-15))
    bm = bmesh.new()
    contour = ((0, .45), (-.34, .37), (-.54, .16), (-.53, -.13), (-.31, -.31),
               (0, -.34), (.31, -.31), (.53, -.13), (.54, .16), (.34, .37))
    fracture = (.27, .04, -.15, .12, .14, .19, -.07, .02, -.12, .20)

    def ring(x, scale, broken=False):
        return [bm.verts.new((x + (fracture[j] if broken else 0), y * scale, z * scale))
                for j, (y, z) in enumerate(contour)]

    tail = ring(-1.52, .22)
    bm.faces.new(tail[::-1]).material_index = 1
    prev = tail
    for x, scale, broken, material in ((-1.24, .54, False, 0), (-.73, .94, False, 0),
                                        (-.18, 1.05, False, 0), (.67, 1, True, 0),
                                        (.62, .73, True, 3), (.17, .71, False, 2)):
        nxt = ring(x, scale, broken)
        for j in range(len(nxt)):
            k = (j + 1) % len(nxt)
            face = bm.faces.new((prev[j], prev[k], nxt[k], nxt[j]))
            face.material_index = 1 if material == 0 and j in (3, 4, 5, 6) else material
        prev = nxt
    bm.faces.new(prev).material_index = 2
    hull = new_obj(bm, "heeled carrier with sheared pressure skin", loc, rot, shell)
    hull.data.materials.append(chine)
    hull.data.materials.append(lining)
    hull.data.materials.append(fracture_metal)
    hull.visible_glossy = False

    # Local transforms keep the hoist shoe, broken fairwater and recessed seal
    # attached to the rolled shell. Lower stern and rudder disappear into silt.
    for pos, size, angle, m, name in (
            ((-.56, .015, .417), (.67, .37, .29), -.15, shell, "crumpled pilot blister"),
            ((-.57, -.174, .457), (.34, .025, .072), -.15, lining, "blind bridge slit"),
            ((-1.26, .02, .20), (.36, .088, .49), -.52, chine, "bent stern skeg"),
            ((-1.05, -.24, .055), (.34, .37, .080), -.20, chine, "port trim plane"),
            ((.18, 0, .012), (.046, .41, .27), 0, chine, "bulkhead cargo shutter"),
            ((.216, -.008, .014), (.028, .24, .090), 0, seal, "unbroken cargo seal")):
        ob = box(pos, size, m, rot=(0, angle, 0), bev=.018, name=name)
        ob.parent = hull
        if m == shell:
            ob.visible_glossy = False


def _hood(level, u, back, height, width, casing, pane):
    # The route turns past the camera. Cast the visor, cheeks and inset diffuser
    # as one open-faced housing: no solid box between the glass and the lens.
    yaw = math.pi / 4
    shoulder = height - .18 * width
    box(_at(level, u, back, (shoulder - .04) / 2),
        (width * .52, width * .36, shoulder + .04), casing,
        rot=(0, 0, yaw), bev=.026, name="archive lamp pedestal")
    bm = bmesh.new()

    def frame(depth, half_width, bottom, top):
        return [bm.verts.new((x * width, depth * width, z * width)) for x, z in
                ((-half_width, bottom), (half_width, bottom),
                 (half_width, top), (-half_width, top))]

    rear = frame(.26, .43, -.21, .21)
    brow = frame(-.20, .50, -.24, .24)
    opening = frame(-.20, .385, -.135, .125)
    glass = frame(-.13, .365, -.12, .11)
    bm.faces.new(rear[::-1])
    for a, b in ((rear, brow), (brow, opening), (opening, glass)):
        for i in range(4):
            j = (i + 1) % 4
            bm.faces.new((a[i], a[j], b[j], b[i]))
    bm.faces.new(glass).material_index = 1
    lamp = new_obj(bm, "recessed archive reading lamp", _at(level, u, back, height),
                   (math.radians(-25), 0, yaw), casing)
    lamp.data.materials.append(pane)
    lamp.visible_glossy = False


def build(M, rnd):
    clay = mat("trench olive clay", (.092, .115, .102), rough=.96)
    crust = mat("trench exposed silt", (.14, .158, .132), rough=.94)
    shale = mat("trench compacted shale", (.041, .058, .059), rough=.94)
    distant = mat("trench drowned slate", (.025, .046, .046), rough=.96)
    far_lip = mat("trench drowned lip", (.037, .063, .059), rough=.95)
    steel = mat("trench black iron", (.023, .043, .051), .15, .82)
    hem = mat("trench zinc shoulder", (.135, .166, .154), .15, .81)
    bond = mat("trench oxidised seals", (.174, .141, .088), .20, .81)
    shell = mat("trench carrier livery", (.172, .226, .219), .11, .86,
                emit=(.14, .19, .18), strength=.091)
    torn = mat("trench exposed nickel bronze", (.32, .274, .190), .17, .89,
               emit=(.235, .208, .147), strength=.12)
    dark = mat("trench pressure lining", (.013, .022, .024), .09, .88)
    _bank(rnd, clay, crust, shale, distant, far_lip)
    # A haul guide survives on the outside scarp. It crosses behind the
    # foreground pile between the wreck and the next bench, not across the mouth.
    beam(_at(_LEVELS[1], 1.25, .08, .47), _at(_LEVELS[2], 1.25, .08, .47),
         .064, steel, seg=6, name="recessed haul guide")
    for level in _LEVELS[1:3]:
        box(_at(level, 1.25, .08, .35), (.23, .20, .25), steel,
            rot=(0, 0, _YAW), bev=.025, name="haul guide chair")
    for i, row in enumerate(((), (-1.36, -.62, .10), (-.80, -.05), (-.70,),
                             (.63,), (.62,))):
        level = _LEVELS[i]
        near = i < 3
        for u in row:
            _case(level, u, steel if near else distant, hem if near else far_lip,
                  bond if near else shale, marked=i == 1)
        if i == 0:
            # The carrier has collapsed across the foremost row; the intact
            # boxes now sit a full bench behind the fracture instead of masking it.
            box(_at(level, -.50, .26, .072), (.72, .21, .24), hem,
                rot=(.19, .13, _YAW - .16), bev=.024, name="sheared bed shoe")
            box(_at(level, .74, -.22, .06), (.57, .24, .19), steel,
                rot=(0, 0, _YAW), bev=.018, name="remaining bed shoe")
            _wreck(level, shell, hem, torn, dark, bond)
        if 1 <= i <= 3:
            # One lamp before the pile, two in the narrowing lane between it
            # and the foreground cabinet. The darker benches continue past it.
            u, back, height, width, strength = (
                (.74, -.22, .70, .61, .23),
                (1.08, -.20, .76, .48, .17),
                (.43, -.16, .49, .37, .115),
            )[i - 1]
            pane = mat(f"trench ground glass {i}", (.095, .13, .114), rough=.89,
                       emit=(.26, .335, .284), strength=strength)
            _hood(level, u, back, height, width, hem if i == 1 else far_lip, pane)
