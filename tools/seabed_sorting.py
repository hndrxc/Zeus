"""Sorting Floor's lower loading slips. The arena baker supplies the mesh primitives."""


def _frame(origin, yaw):
    c, s = math.cos(yaw), math.sin(yaw)
    x, y, z = origin

    def point(u, v, h):
        return (x + c*u - s*v, y + s*u + c*v, z + h)

    return point


def _bank(point, stations, rnd, silt, shale):
    """Irregular cut through the bank: talus, broken lip, crown and back slope."""
    bm = bmesh.new()
    sections = []
    for u, near, far, h in stations:
        slip = rnd.uniform(.05, .18)
        section = ((near - slip, h - .86), (near - .07, h - .24),
                   (near, h), ((near + far)*.5, h + rnd.uniform(.04, .10)),
                   (far, h - .10), (far + slip, h - .69))
        sections.append([bm.verts.new(point(u, v, z)) for v, z in section])
    for a, b in zip(sections, sections[1:]):
        for j in range(6):
            k = (j + 1) % 6
            # Explicit facets keep the broken lip planar without a noise texture.
            for tri in ((a[j], b[j], b[k]), (a[j], b[k], a[k])):
                bm.faces.new(tri).material_index = 0 if j in (2, 3) else 1
    bm.faces.new(sections[0])
    bm.faces.new(sections[-1][::-1])
    bank = new_obj(bm, "Dredged silt and shale", (0, 0, 0), (0, 0, 0), silt)
    bank.data.materials.append(shale)


def _mail_panel(bm, a, b):
    """Two colours of enamel on the curved barrel itself, not a hanging sign."""
    upper = (a[9], a[9], b[9], b[9])
    for i, inset in ((10, 1/6), (11, 1/3), (12, .5)):
        left = bm.verts.new(a[i].co.lerp(b[i].co, inset))
        right = left if i == 12 else bm.verts.new(b[i].co.lerp(a[i].co, inset))
        lower = (a[i], left, right, b[i])
        for j in range(3):
            corners = (upper[j], lower[j], lower[j+1], upper[j+1])
            face = bm.faces.new(tuple(dict.fromkeys(corners)))
            face.material_index = 3 if j == 1 else 2
            face.smooth = True
        upper = lower
    pocket = bm.faces.new((a[12], a[13], b[13], b[12], left))
    pocket.material_index = 2
    pocket.smooth = True


def _pressure_hull(point, shell, keel, size=1., mark=None):
    # A pinched screw end and full postal hold taper to a short, blunt bow.
    rings = ((-1.32, .084, .088), (-1.13, .171, .186), (-.90, .323, .285),
             (-.66, .394, .333), (-.38, .412, .35), (.54, .412, .35),
             (.84, .388, .323), (1.06, .305, .265), (1.22, .179, .166),
             (1.28, .062, .071))
    bm = bmesh.new()
    hoops = []
    for u, width, depth in rings:
        hoop = []
        for i in range(24):
            theta = math.tau*i/24
            hoop.append(bm.verts.new(point(size*u, size*width*math.cos(theta),
                                           size*depth*math.sin(theta))))
        hoops.append(hoop)
    for n, (a, b) in enumerate(zip(hoops, hoops[1:])):
        postal_barrel = mark is not None and n == 4
        if postal_barrel:
            _mail_panel(bm, a, b)
        for i in range(24):
            if postal_barrel and 9 <= i <= 12:
                continue
            j = (i + 1) % 24
            face = bm.faces.new((a[i], a[j], b[j], b[i]))
            face.smooth = True
            face.material_index = int(14 <= i <= 21)
    bm.faces.new(hoops[0][::-1])
    bm.faces.new(hoops[-1])
    hull = new_obj(bm, "Freight pressure hull", (0, 0, 0), (0, 0, 0), shell)
    hull.data.materials.append(keel)
    if mark is not None:
        for pigment in mark:
            hull.data.materials.append(pigment)


def build(M, rnd):
    first_object = len(OBJS)
    tar = mat("slip tarred timber", (.026, .034, .032), rough=.88)
    iron = mat("slip wet mill iron", (.047, .070, .069), metal=.31, rough=.66)
    rub = mat("slip rubbed bronze", (.112, .083, .052), metal=.46, rough=.65)
    silt = mat("sorting tidal clay", (.049, .076, .070), rough=.95)
    shale = mat("sorting shale fracture", (.023, .048, .049), rough=.93)
    murk = mat("sorting drowned iron", (.040, .066, .069), metal=.10, rough=.88)
    # Low, broad shadow values retain the paint masses under the sorting hall;
    # the lower hull, framing, webbing and window recesses still fall dark.
    girder = mat("slip crane casting", (.107, .138, .119), metal=.16, rough=.79,
                 emit=(.086, .107, .092), strength=.20)
    enamel = mat("freighter bottle enamel", (.064, .155, .151), metal=.16, rough=.73,
                 emit=(.075, .167, .159), strength=.23)
    glass = mat("freighter smoked glass", (.032, .095, .106), metal=.19, rough=.60)
    canvas = mat("freight oiled canvas", (.168, .135, .086), rough=.93,
                 emit=(.141, .113, .075), strength=.24)
    ivory = mat("freight parchment insignia", (.223, .200, .147), rough=.82,
                emit=(.215, .185, .130), strength=.28)
    fold = mat("freight envelope flap", (.121, .123, .093), rough=.82,
               emit=(.111, .111, .083), strength=.22)
    slate = mat("lower slip courier slate", (.068, .097, .098), metal=.12, rough=.84,
                emit=(.063, .092, .094), strength=.17)

    # Westward rail alignment. +v faces inland; the boats lie off its cut edge.
    quay_yaw = math.atan2(.72, 2.87)
    qr = (0, 0, quay_yaw)
    quay = _frame((-4.81, -2.19, -4.30), quay_yaw)
    _bank(quay, ((-4, -.21, .94, -.55), (-2.6, -.36, 1.06, -.45),
                 (-1.7, -.21, .91, -.51), (-.38, -.38, 1.0, -.46),
                 (.54, -.24, 1.05, -.46), (1.89, -.33, .96, -.49),
                 (2.57, -.14, .86, -.53), (2.96, .27, .71, -.66)), rnd, silt, shale)
    box(quay(-.64, .34, -.19), (6.91, .98, .23), iron, qr, bev=.040, name="Quay cap")
    box(quay(-.64, -.14, -.245), (6.94, .095, .165), tar, qr, bev=.025, name="Quay fender")
    for i in range(11):
        u = -3.87 + i*.639
        box(quay(u, .24, -.062), (.20, .68, .09), tar, qr, bev=.013, name="Rail sleeper")
        if i % 2 == 0:
            box(quay(u, .16, -.43), (.26, .62, .39), iron, qr, bev=.03, name="Quay footing")
    for v in (0, .48):
        box(quay(-.64, v, .010), (6.96, .080, .073), rub, qr, bev=.015, name="Freight tram rail")

    # Keep the tram line behind the first pile. Its crane shoes stand on the
    # inland shoulder; the jibs reach out across the water to a suspended trolley.
    for u in (1.15, 2.62):
        box(quay(u, .72, .02), (.38, .32, .19), iron, qr, bev=.021, name="Crane base shoe")
        box(quay(u, .72, .71), (.20, .22, 1.23), girder, qr, bev=.018, name="Crane upright")
        box(quay(u, -.18, 1.32), (.24, 2.01, .18), girder, qr, bev=.023, name="Overwater cantilever")
        beam(quay(u, .72, .42), quay(u, -.83, 1.26), .078, iron, seg=6, name="Crane raking knee")
    box(quay(1.885, -1.10, 1.41), (1.91, .27, .235), girder, qr, bev=.023, name="Lifting runway")
    box(quay(1.885, -1.10, 1.28), (1.96, .32, .072), iron, qr, bev=.012, name="Hoist runner flange")
    box(quay(1.55, -1.10, 1.22), (.43, .36, .20), girder, qr, bev=.037, name="Hoist motor carriage")
    for u in (1.43, 1.67):
        beam(quay(u, -1.10, 1.14), quay(u, -1.10, 1.00), .025, tar, seg=8, name="Hoist fall")
    box(quay(1.55, -1.10, .97), (.45, .14, .095), rub, qr, bev=.018, name="Loading spreader")

    # A shallow angle to the rail puts the freight barrel, pilot and bow in
    # the same side window, with the stern tucked just behind the first pile.
    yaw = math.radians(8)
    rot = (0, 0, yaw)
    ship = _frame((-2.615, -2.545, -3.99), yaw)
    _pressure_hull(ship, enamel, iron, mark=(ivory, fold))
    box(ship(-1.105, 0, .087), (.33, .096, .49), iron, rot, bev=.042, name="Stern rudder")
    box(ship(-1.07, 0, -.043), (.32, .76, .063), enamel, rot, bev=.024, name="Diving plane")
    beam(ship(-1.45, 0, 0), ship(-1.26, 0, 0), .081, rub, seg=16, name="Tail bearing")
    box(ship(-.30, 0, .294), (1.15, .54, .17), iron, rot, bev=.046, name="Mail load saddle")
    for u in (-.584, -.027):
        box(ship(u, 0, .472), (.503, .445, .264), canvas, rot, bev=.061, name="Canvas mail hamper")
        box(ship(u - .04, 0, .467), (.094, .456, .296), tar, rot, bev=.026, name="Hamper webbing")
    box(ship(.59, 0, .414), (.65, .49, .40), enamel, rot, bev=.10, name="Pilot hood coaming")
    box(ship(.61, 0, .623), (.55, .45, .23), glass, rot, bev=.072, name="Wraparound pilot glazing")
    box(ship(.60, 0, .738), (.62, .50, .088), enamel, rot, bev=.036, name="Pilot brow")
    beam(ship(.49, .12, .76), ship(.49, .12, .91), .046, iron, name="Periscope neck")
    box(ship(.535, .12, .915), (.174, .105, .092), iron, rot, bev=.026, name="Periscope head")

    # Two spring lines land on the timber fender, clear of both tram rails.
    for u, end in ((.88, -.94), (2.65, 1.0)):
        cyl(quay(u, -.10, .042), .082, .25, tar, seg=12, name="Mooring bitt")
        cyl(quay(u, -.10, .16), .107, .061, iron, seg=12, name="Bitt cap")
        beam(ship(end, .15, .16), quay(u, -.10, .12), .030, tar, seg=8, name="Freighter spring line")

    # The next slip is a separate, lower excavation. Only the forward end of
    # its moored courier and its loading nose enter the left side of the cut.
    lower_yaw = math.radians(23)
    lower_rot = (0, 0, lower_yaw)
    other = _frame((-6.60, -3.07, -5.70), lower_yaw)
    _bank(other, ((-2.1, .31, 1.12, -.70), (-.7, .18, 1.28, -.66),
                  (.52, .22, 1.14, -.69), (1.39, .31, 1.01, -.74),
                  (1.66, .54, .79, -.88)), rnd, shale, murk)
    box(other(-.26, .77, -.424), (3.38, .70, .25), murk, lower_rot, bev=.036, name="Lower slip headwall")
    box(other(-.29, .43, -.393), (3.44, .12, .16), tar, lower_rot, bev=.025, name="Lower slip wale")
    _pressure_hull(other, slate, murk, size=.76)
    box(other(.28, 0, .289), (.50, .35, .28), slate, lower_rot, bev=.084, name="Second courier hood")
    box(other(.31, 0, .411), (.402, .313, .112), glass, lower_rot, bev=.038, name="Second hood glazing")
    box(other(.30, 0, .469), (.45, .35, .063), slate, lower_rot, bev=.022, name="Second hood visor")
    cyl(other(1.26, .53, -.18), .10, .30, murk, seg=12, name="Lower slip bollard")
    beam(other(.71, .12, .12), other(1.26, .53, -.13), .030, tar, seg=8, name="Bowline")

    # Hooded rectangular sector lights on the descending outfall. The last
    # station continues through the crop; each light has a mast and a footing.
    route_yaw = math.radians(41)
    route_rot = (0, 0, route_yaw)
    tilt = math.radians(-24)
    lantern_rot = (tilt, 0, route_yaw)
    ct, st = math.cos(tilt), math.sin(tilt)
    for i, (origin, width, post, power) in enumerate((
            ((-8.86, .59, -6.23), .54, .71, .43),
            ((-10.69, 1.44, -7.16), .42, .56, .30),
            ((-12.47, 1.97, -8.00), .32, .43, .19))):
        lightpost = _frame(origin, route_yaw)
        _bank(lightpost, ((-.91, .07, .37, -post-.19), (-.54, -.20, .42, -post-.05),
                          (.30, -.25, .37, -post-.04), (.75, .04, .25, -post-.15)),
              rnd, murk, shale)
        box(lightpost(0, 0, -post+.015), (.36, .30, .15), murk, route_rot, bev=.023, name="Route plinth")
        box(lightpost(0, 0, -post*.51), (.16, .17, post), murk, route_rot, bev=.016, name="Sector mast")
        # Cant the shutter face toward approaching traffic. The shelter still
        # overhangs the pane without swallowing its entire projected aperture.
        box(lightpost(0, 0, 0), (width, .24, .26), girder, lantern_rot, bev=.034, name="Sector lantern housing")
        box(lightpost(0, -.016*ct-.139*st, -.016*st+.139*ct),
            (width+.067, .31, .065), murk, lantern_rot, bev=.016, name="Lantern storm hood")
        lens = mat(f"sorting route amber {i}", (.129, .091, .055), rough=.88,
                   emit=(.29, .168, .083), strength=power)
        box(lightpost(0, -.124*ct, -.124*st), (width*.73, .021, .133), lens, lantern_rot,
            bev=.008, name="Shuttered amber pane")

    # The cutaway is read directly, never as a second set of shapes reflected
    # in the floor or in the upper sorting machinery.
    for i in range(first_object, len(OBJS)):
        OBJS[i].visible_glossy = False
