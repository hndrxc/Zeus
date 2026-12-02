"""Chamber-specific finishes and fittings for the baker's shared cutaway wall."""


def _cast_iron():
    return mat("wall cast iron", (.056, .077, .077), metal=.48, rough=.64)


def _pressure_steel():
    return mat("wall pressure steel", (.144, .172, .178), metal=.61, rough=.58)


def _satin_bronze():
    return mat("wall satin bronze", (.185, .129, .077), metal=.59, rough=.55)


def style(M, chamber):
    """Material roles only; the cap, folded corner and sill share one section."""
    iron = _cast_iron()
    finishes = dict(cap=iron, reveal=mat("wall packing", (.014, .023, .025), rough=.82),
                    sill=iron, rib=iron, corner=iron, saddle=M["gunmetal"])
    if chamber == "sorting":
        finishes["plate"] = mat("dock scoured enamel", (.047, .122, .124), metal=.24, rough=.64)
    elif chamber == "vault":
        steel = _pressure_steel()
        finishes.update(plate=mat("vault pressure enamel", (.038, .076, .091), metal=.32, rough=.57),
                        rib=steel, corner=steel)
    elif chamber == "office":
        finishes.update(plate=mat("dispatch green", (.039, .094, .079), metal=.23, rough=.52),
                        sill=_satin_bronze())
    else:
        raise ValueError(f"Unknown chamber: {chamber}")
    return finishes


def _impact_shoe(face_box, face, t):
    # The sacrificial rubbing block bottoms on the exposed bolting flange.
    # Square heads sit on its ears, not proud of the surface that takes a hit.
    iron = _cast_iron()
    sole = mat("dock impact pad", (.162, .102, .061), metal=.29, rough=.69)
    face_box(face, t, .115, -.496, 1.16, .062, .292, iron,
             name="Dock shoe flange", bev=.025)
    face_box(face, t, .067, -.496, .82, .089, .236, sole,
             name="Replaceable rubbing block", bev=.039)
    for offset in (-.496, .496):
        face_box(face, t + offset, .078, -.496, .083, .029, .083, iron,
                 name="Dock shoe square head", bev=.007)


def _service_leaf(face_box, face, t):
    green = mat("dispatch access enamel", (.064, .135, .108), metal=.24, rough=.49)
    face_box(face, t, .122, -.482, 1.16, .056, .326, green,
             name="Closed dispatch access door", bev=.018)
    # A bridge pull with a real open underside. Only the short feet enter the
    # leaf; the bar stands clear between them and below the wall's outer lip.
    latch = t + .31
    bronze = _satin_bronze()
    for offset in (-.116, .116):
        face_box(face, latch + offset, .075, -.453, .063, .070, .062, bronze,
                 name="Dispatch pull foot", bev=.009)
    face_box(face, latch, .041, -.449, .331, .043, .077, bronze,
             name="Dispatch bridge pull", bev=.015)


def dress(M, chamber, face_box, t_values):
    """Add service fittings to the full panel bays on the cutaway east and south faces."""
    for t in t_values:
        if chamber == "sorting":
            # Rubbing shoes in the two bays on the minus side of centre, with
            # the outermost of those bays also taking one on the east face.
            # Leave the remaining enamel exposed.
            if t < 0:
                _impact_shoe(face_box, "south", t)
            if t < -1.75:
                _impact_shoe(face_box, "east", t)
        elif chamber == "vault":
            # Stepped steel keeper in each bay approaching the nose joint. Do
            # not run another strap over the shared folded corner or its rib.
            if abs(t) > 1.75:
                face = "south" if t > 0 else "east"
                toward_nose = 1 if t > 0 else -1
                seat = t + toward_nose * .29
                face_box(face, seat, .111, -.480, .51, .076, .354, _cast_iron(),
                         name="Vault keeper bed", bev=.022)
                face_box(face, seat + toward_nose * .056, .065, -.489, .32, .091, .285,
                         _pressure_steel(), name="Vault thrust key", bev=.035)
        elif chamber == "office" and t > 0:
            _service_leaf(face_box, "south", t)
