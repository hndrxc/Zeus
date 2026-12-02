"""The Postmaster's private dispatch slip and its submerged relay line."""


# The slip runs slightly across the camera, with its back towards the open water.
YAW = math.radians(38)
DX, DY = math.cos(YAW), math.sin(YAW)
TURN = (0, 0, YAW)
BOW = YAW + math.pi
SUB_TURN = (0, 0, BOW)


def slip(u, v, z):
    return (-4.94 + DX * u - DY * v, -3.31 + DY * u + DX * v, z)


def aboard(u, z):
    # Moored bow out: the forward shoulder clears the pile, which screens the screw.
    return slip(-u, 0, z)


def pressure_case(enamel, keel):
    # Transverse frames: a fine afterbody but a full, blunt pressure bow. The
    # darker bottom plating follows the hull curvature, not a decal plane.
    sections = ((-.85, .068, .08), (-.69, .135, .14), (-.43, .245, .219),
                (-.16, .289, .237), (.42, .292, .239), (.69, .254, .209),
                (.85, .181, .165), (.94, .097, .106), (.969, .033, .045))
    bm = bmesh.new()
    prev = None
    for u, breadth, depth in sections:
        ring = []
        for i in range(20):
            a = math.tau * i / 20
            ring.append(bm.verts.new((u, breadth * math.cos(a), depth * math.sin(a))))
        if prev is None:
            bm.faces.new(tuple(reversed(ring)))
        else:
            for i in range(20):
                face = bm.faces.new((prev[i-1], prev[i], ring[i], ring[i-1]))
                face.smooth = True
                face.material_index = int(i in range(12, 20))
        prev = ring
    bm.faces.new(prev)
    hull = new_obj(bm, 'Dispatch pressure hull', aboard(0, -3.70), SUB_TURN, enamel)
    hull.data.materials.append(keel)


def fin(profile, width, material, name):
    # Closed fore/aft elevation (u,z), counterclockwise as seen from the berth face.
    bm = bmesh.new()
    near, far = [[bm.verts.new((u, side * width / 2, z)) for u, z in profile]
                 for side in (-1, 1)]
    bm.faces.new(near)
    bm.faces.new(tuple(reversed(far)))
    for i in range(len(near)):
        bm.faces.new((near[i], near[i-1], far[i-1], far[i]))
    return new_obj(bm, name, aboard(0, -3.70), SUB_TURN, material)


def dispatch_sub(enamel, keel, fitting, livery):
    pressure_case(enamel, keel)
    # A stepped pilothouse with a continuous dark sight band rather than a row
    # of lit portholes. The little cap overhang remains visible in silhouette.
    fin(((.03, .183), (.53, .183), (.456, .369), (.143, .369)), .289,
        enamel, 'Dispatch pilot fairing')
    fin(((.143, .369), (.456, .369), (.422, .455), (.179, .455)), .243,
        keel, 'Wraparound pilot glass')
    box(aboard(.30, -3.227), (.307, .280, .04), enamel, rot=SUB_TURN,
        bev=.012, name='Pilot roof')
    fin(((-.882, .01), (-.62, .014), (-.617, .119), (-.788, .282), (-.871, .28)),
        .077, enamel, 'Dispatch rudder')
    box(aboard(-.704, -3.711), (.215, .633, .044), keel, rot=SUB_TURN,
        bev=.019, name='Stern dive planes')
    # A patent shroud surrounds the screw; the bore is open from either end.
    duct = torus(aboard(-.867, -3.70), .130, .029, keel,
                 rot=(0, math.pi / 2, BOW), maj=20, mnr=8)
    duct.name = 'Dispatch pump shroud'
    box(aboard(-.867, -3.70), (.043, .227, .045), fitting,
        rot=(.48, 0, BOW), bev=.013, name='Oblique pump vane')
    cyl(aboard(-.905, -3.70), .052, .096, keel, rot=(0, math.pi / 2, BOW),
        r2=.043, seg=12, name='Dispatch screw boss')
    # A raised bag-transfer hatch abaft the cabin opens directly onto the slip.
    box(aboard(-.205, -3.474), (.477, .328, .067), keel, rot=SUB_TURN,
        bev=.023, name='Dispatch hatch coaming')
    # The hatch itself is a pressed envelope: two sloping shoulders and a
    # folded celadon flap. No fine lettering or bright fittings at this scale.
    bm = bmesh.new()
    lid = ((-.219, -.146), (.219, -.146), (.219, .146), (-.219, .146))
    bottom = [bm.verts.new((u, v, 0)) for u, v in lid]
    top = [bm.verts.new((u, v, .058 if v < 0 else .030)) for u, v in lid]
    tip = bm.verts.new((0, .092, .055))
    bm.faces.new(tuple(reversed(bottom)))
    for i in range(4):
        bm.faces.new((bottom[i-1], bottom[i], top[i], top[i-1]))
        bm.faces.new((top[i-1], top[i], tip)).material_index = int(i == 1)
    cover = new_obj(bm, 'Folded dispatch hatch', aboard(-.205, -3.443), SUB_TURN, fitting)
    cover.data.materials.append(livery)


def bank(origin, reach, breadth, drop, silt, seam, toe, rnd):
    # A cut through bedded mudstone, rooted beyond the left edge. An eroded
    # lower toe flares into the trench; breaks reveal the water between benches.
    outline = ((-3.9, -.53), (-.61, -.68), (.16, -.84), (.66, -.54),
               (1.05, -.41), (1.28, .02), (.87, .44), (.21, .63), (-3.9, .69))
    bm = bmesh.new()
    rings = []
    ledge = [(u * reach, v * breadth, rnd.uniform(-.036, .036) * breadth)
             for u, v in outline]
    for scale, h in ((.99, 0), (1.035, -.16), (.98, -.39), (1.14, -1)):
        ring = [bm.verts.new((u * scale, v * scale, h * drop + ripple))
                for u, v, ripple in ledge]
        if rings:
            for i in range(len(ring)):
                side = bm.faces.new((ring[i-1], ring[i], rings[-1][i], rings[-1][i-1]))
                side.material_index = (0, 1, 2)[len(rings)-1]
        rings.append(ring)
    # Fan from an interior high point so a non-planar ridge has explicit facets.
    crest = bm.verts.new((0, 0, .035 * breadth))
    for i in range(len(ledge)):
        bm.faces.new((crest, rings[0][i-1], rings[0][i]))
    bm.faces.new(tuple(reversed(rings[-1])))
    bench = new_obj(bm, 'Scoured relay bank', origin, TURN, silt)
    bench.data.materials.append(seam)
    bench.data.materials.append(toe)


def quay(enamel, iron, fitting, opal):
    def casting(u, v, z, size, material, name, bevel=.018):
        return box(slip(u, v, z), size, material, rot=TURN, bev=bevel, name=name)

    # A short return at the head of the slip passes *behind* the existing
    # (-3.5,-3.5) support. The longitudinal deck runs right out of frame.
    casting(-.57, .83, -3.983, (3.77, .64, .178), iron, 'Quay spine', .03)
    casting(-.57, .83, -3.864, (3.83, .71, .082), enamel, 'Dispatch quay coping')
    casting(1.154, .233, -4.035, (.36, .57, .261), iron, 'Berth head return')
    casting(1.154, .233, -3.859, (.378, .57, .091), enamel, 'Return coping')
    for u in (-1.85, -.95, .25, 1.12):
        casting(u, .86, -4.37, (.235, .39, .70), iron, 'Embedded quay stool', .026)
    # Broad rubber buffers and mooring horns communicate the water side of the
    # dock. Lines fall slack; they are not long glowing targeting traces.
    for u, belay in ((-.53, -.49), (.66, .46)):
        casting(u, .463, -3.996, (.19, .106, .282), iron, 'Slip fender', .041)
        casting(u, .609, -3.751, (.102, .087, .165), fitting, 'Mooring neck')
        casting(u, .609, -3.657, (.208, .105, .055), iron, 'Mooring horn')
        hose((slip(u, .61, -3.69), slip(u-.073, .418, -3.737),
              slip(belay, .157, -3.567)), .014, iron, 'Dispatch mooring line')
    # The short brow shadows the frame, not the face. The diffuser stands off
    # the backing plate and faces the water rather than the pilot roof.
    casting(.10, .87, -3.652, (.764, .188, .36), iron, 'Berth lantern back', .025)
    casting(.10, .816, -3.463, (.810, .270, .061), enamel, 'Lantern weather brow')
    casting(.10, .756, -3.594, (.602, .053, .174), opal,
            'Recessed parchment panel', .012).visible_glossy = False
    for u in (-.230, .430):
        casting(u, .753, -3.590, (.068, .107, .195), fitting, 'Lantern cheeks')
    casting(.10, .755, -3.702, (.731, .126, .047), iron, 'Lantern sill', .012)


def relay(x, y, z, size, casting, head, socket):
    def point(u, h):
        return (x + DX * u * size, y + DY * u * size, z + h * size)

    box(point(0, .047), (.56*size, .41*size, .14*size), casting, rot=TURN,
        bev=.022*size, name='Relay foundation')
    cyl(point(0, .194), .153*size, .226*size, casting, r2=.115*size, seg=8,
        smooth=False, name='Cable head shoe')
    cyl(point(0, .489), .101*size, .611*size, casting, r2=.052*size, seg=8,
        smooth=False, name='Tapered relay mast')
    box(point(0, .724), (.55*size, .158*size, .112*size), head, rot=TURN,
        bev=.012*size, name='Relay crosshead')
    for side in (-1, 1):
        beam(point(0, .45), point(side*.215, .694), .035*size, casting,
             seg=7, name='Crosshead stay')
        cyl(point(side*.215, .838), .063*size, .165*size, socket,
            r2=.048*size, seg=8, name='Relay insulator')
    return point(.215, .885), point(-.215, .885)


def build(M, rnd):
    enamel = mat('Dispatch eel green', (.058, .123, .102), metal=.13, rough=.65)
    keel = mat('Dispatch boot top', (.018, .035, .037), metal=.28, rough=.54)
    iron = mat('Relay wet graphite', (.026, .045, .048), metal=.30, rough=.57)
    fitting = mat('Relay aged nickel bronze', (.105, .090, .061), metal=.44, rough=.59)
    livery = mat('Relay celadon ware', (.145, .194, .166), metal=.06, rough=.71)
    jacket = mat('Relay cable jacket', (.009, .017, .018), rough=.83)
    opal = mat('Berth paper opal', (.132, .119, .087), rough=.79,
               emit=(.181, .146, .089), strength=.52)
    silt = mat('Relay bank silt', (.025, .046, .044), rough=.70)
    seam = mat('Relay bedded slate', (.032, .052, .053), metal=.14, rough=.57)
    toe = mat('Relay deep mud', (.012, .024, .028), rough=.79)
    distant = mat('Relay graphite in water', (.016, .034, .037), metal=.09, rough=.74)

    bank(slip(-.19, .83, -4.62), 1.43, 1.23, .80, silt, seam, toe, rnd)
    dispatch_sub(enamel, keel, fitting, livery)
    quay(enamel, iron, fitting, opal)
    # The cable leaves a sealed feeder at the quay, sags into each pair of
    # insulators and carries on to the final relay beyond the camera crop.
    for z, size, material, name in ((-3.62, (.184, .17, .455), iron, 'Quay feeder'),
                                    (-3.363, (.127, .138, .081), fitting, 'Feeder cap')):
        box(slip(.44, 1.004, z), size, material, rot=TURN, bev=.018, name=name)
    previous = slip(.44, 1.004, -3.365)
    for origin, scale, reach, depth, body, head, cap, cable, bank_top in (
        ((-7.83, -1.17, -5.50), 1., .53, .51, iron, livery, fitting, jacket, silt),
        ((-10.37, .57, -6.82), .63, .37, .36, distant, enamel, iron, distant, distant),
        ((-12.18, 1.59, -7.70), .44, .30, .27, distant, distant, distant, distant, toe),
    ):
        bank(origin, reach, depth, .39*scale, bank_top, distant, toe, rnd)
        arrival, departure = relay(*origin, scale, body, head, cap)
        cx, cy, cz = ((a+b)/2 for a, b in zip(previous, arrival))
        hose((previous, (cx, cy, cz - .32*scale), arrival), .028*scale,
             cable, 'Slung relay cable')
        previous = departure
