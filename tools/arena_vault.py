"""Dead Letter Vault landmarks and lights. bake_assets.py injects its globals (math,
bpy and the primitive helpers); the shared floor and key suns come from the arena baker."""


def _vault_door(M):
    # Toe the pressure hatch toward the camera so the handwheel has open spaces
    # between its spokes. Depth runs toward the player; across runs up the wall.
    yaw = math.radians(-12)
    c, s = math.cos(yaw), math.sin(yaw)
    axis = (0, math.pi / 2, yaw)

    def p(depth, across=0, up=0):
        return (-5.14 + c * depth - s * across,
                -1.42 + s * depth + c * across, 1.58 + up)

    def disk(depth, radius, thickness, material, name, segments=64):
        return cyl(p(depth), radius, thickness, M[material], rot=axis, seg=segments,
                   smooth=False, name=name)

    # Stepped casting: the dark rebate remains visible between the machined
    # shoulder and the door leaf. No rectangular wall behind the crown.
    disk(-0.09, 1.70, 0.36, "teal_d", "vault_casting")
    disk(0.10, 1.62, 0.16, "steel", "vault_shoulder")
    disk(0.185, 1.46, 0.07, "black", "vault_rebate")
    disk(0.22, 1.34, 0.10, "teal_m", "vault_leaf")
    torus(p(0.265), 1.31, 0.033, M["dim_b"], rot=axis, maj=64, mnr=8)

    # Eight shot bolts visibly bridge the leaf and its seat. Leave wide gaps
    # between them: a crowded perimeter reads like a gear at gameplay scale.
    for i in range(8):
        a = (i + 0.5) * math.tau / 8
        dy, dz = math.cos(a), math.sin(a)
        box(p(0.285, 1.39 * dy, 1.39 * dz), (0.15, 0.42, 0.19), M["steel"],
            rot=(a, 0, yaw), bev=0.038, name="vault_shot_bolt")
        cyl(p(0.37, 1.51 * dy, 1.51 * dz), 0.079, 0.05, M["brass_d"],
            rot=axis, seg=6, smooth=False, name="vault_bolt_head")

    # Separate hinge straps on the near edge break the circular outline.
    for up in (-0.52, 0.52):
        box(p(0.26, -1.35, up), (0.18, 0.56, 0.19), M["steel"],
            rot=(0, 0, yaw), bev=0.035, name="vault_hinge_strap")
        cyl(p(0.26, -1.61, up), 0.14, 0.36, M["brass_d"], seg=20, name="vault_knuckle")
        cyl(p(0.26, -1.61, up + 0.195), 0.15, 0.055, M["steel"], seg=20,
            name="vault_hinge_cap")

    # A dished five-spoke wheel stands off the door on a separate spindle.
    # Bronze grips sit against a dark uninterrupted face, not another dial.
    disk(0.33, 0.30, 0.14, "black", "vault_gland", 32)
    disk(0.425, 0.16, 0.18, "steel", "vault_spindle", 24)
    for i in range(5):
        a = i * math.tau / 5 + math.radians(12)
        dy, dz = math.cos(a), math.sin(a)
        beam(p(0.48, 0.12 * dy, 0.12 * dz), p(0.59, 0.72 * dy, 0.72 * dz),
             0.06, M["brass_d"], seg=10, name="vault_wheel_spoke")
    torus(p(0.59), 0.72, 0.084, M["brass_d"], rot=axis, maj=48, mnr=10)
    disk(0.515, 0.19, 0.12, "steel", "vault_hub_nut", 6)
    # Visible to the camera but not to glossy rays: its mirror image in the
    # clear-coated floor would read as a stationary friendly bolt.
    disk(0.58, 0.095, 0.035, "cyan_l", "vault_sealed_indicator", 20).visible_glossy = False


def _bound_letters(x, y, z, width, depth, swell, yaw, paper, flap, binding):
    """A sheaf crushed at the cloth tie and splayed at both ends.

    The triangular envelope flap and the wrap share the warped surface; neither
    needs a stack of coincident sheets or a painted-on highlight.
    """
    bm = bmesh.new()
    rings = []
    for v, crown in ((-0.5, 0.81), (-0.28, 1.0), (-0.075, 0.69),
                     (0.075, 0.69), (0.28, 0.97), (0.5, 0.83)):
        top = crown * swell
        crease = (0.34 - 1.6 * abs(v)) * depth
        section = ((-0.48 * depth, 0), (0.48 * depth, 0),
                   (0.52 * depth, top * 0.72), (0.48 * depth, top),
                   (crease, top), (-0.48 * depth, top), (-0.52 * depth, top * 0.76))
        rings.append([bm.verts.new((u, v * width, h)) for u, h in section])
    bm.faces.new(rings[0])
    bm.faces.new(rings[-1][::-1])
    for i, (a, b) in enumerate(zip(rings, rings[1:])):
        for j in range(len(a)):
            k = (j + 1) % len(a)
            face = bm.faces.new((a[j], b[j], b[k], a[k]))
            face.material_index = 2 if i == 2 else (1 if j == 4 else 0)
    packet = new_obj(bm, "bound_dead_letters", (x, y, z), (0, 0, yaw), paper)
    packet.data.materials.append(flap)
    packet.data.materials.append(binding)


def _tide_mark(x, y, z, deposit, damp):
    # A continuous mineral lip above an uneven wick line. This is on the
    # drawer *below* the jam, not a puddle on the warning border.
    bm = bmesh.new()
    last = None
    for across, high, low in ((-0.71, 0.04, 0.035), (-0.59, 0.09, -0.06),
                              (-0.44, 0.065, -0.19), (-0.32, 0.10, -0.07),
                              (-0.11, 0.11, -0.13), (0.14, 0.085, -0.04),
                              (0.28, 0.10, -0.16), (0.41, 0.07, -0.03),
                              (0.58, 0.035, 0.03)):
        rim = max(low + 0.002, high - 0.026)
        strip = [bm.verts.new((0, across, h)) for h in (low, rim, high)]
        if last is not None:
            bm.faces.new((last[0], strip[0], strip[1], last[1]))
            bm.faces.new((last[1], strip[1], strip[2], last[2])).material_index = 1
        last = strip
    mark = new_obj(bm, "archive_high_water_mark", (x, y, z), (0, 0, 0), damp)
    mark.data.materials.append(deposit)


def _archive_rank(M, face, y0, numbers, depth, shadow, jam=False):
    # y0 is the near jamb; face is the closed drawer plane. Ranks seat on a
    # continuous sill and share a register beam, not independent cabinet lids.
    pitch = 1.94
    span = pitch * len(numbers)
    mid = y0 + span / 2
    cx = face - depth / 2
    ink = M["archive_ink"] if shadow else M["archive_ochre"]
    trim = M["gunmetal"] if shadow else M["brass_d"]
    box((cx, mid, -0.12), (depth + 0.16, span + 0.09, 0.60), M["gunmetal"],
        bev=0.045, name="archive_cast_sill")
    box((face - depth + 0.08, mid, 0.81), (0.15, span, 1.44), M["black"],
        name="archive_pocket_back")
    box((cx, mid, 1.575), (depth + 0.06, span + 0.06, 0.46), M["teal_d"],
        bev=0.030, name="archive_register_band")
    box((face + 0.026, mid, 1.79), (0.05, span + 0.04, 0.055), trim,
        bev=0.01, name="archive_cornice_fold")
    for j in range(len(numbers) + 1):
        box((cx, y0 + j * pitch, 0.77), (depth, 0.13, 1.28), M["teal_d"],
            bev=0.024, name="archive_jamb")
    for i, number in enumerate(numbers):
        cy = y0 + (i + 0.5) * pitch
        distant = shadow or (jam and i > 0)
        pull = M["gunmetal"] if distant else trim
        stamp = text((face + 0.033, cy, 1.58), f"R {number}", 0.46,
                     M["archive_ink"] if distant else ink, extrude=0.001,
                     name="archive_bank_number")
        stamp.rotation_euler = (math.pi / 2, 0, math.pi / 2)
        for row, cz in enumerate((0.475, 1.055)):
            gaped = jam and i == 0 and row == 1
            nose = face + (0.74 if gaped else 0)
            if gaped:
                box((face + 0.10, cy, 0.85), (1.28, 1.64, 0.095), M["gunmetal"],
                    bev=0.025, name="archive_drawer_tray")
                for side in (-1, 1):
                    box((face + 0.10, cy + side * 0.82, 1.00),
                        (1.25, 0.065, 0.32), M["teal_d"], bev=0.020,
                        name="archive_drawer_cheek")
                # The waterlogged bundle bridges the lip; the other still sits
                # back in the tray. Both ties are dull cloth, not wax beacons.
                for dy, dx, w, h, angle in ((-0.37, 0.44, 0.77, 0.40, -0.08),
                                            (0.39, 0.32, 0.66, 0.32, 0.06)):
                    _bound_letters(face + dx, cy + dy, 0.90, w, 0.61, h, angle,
                                   M["archive_stock"], M["archive_fold"], M["rust"])
            box((nose - 0.05, cy, cz - (0.05 if gaped else 0)),
                (0.10, pitch - 0.19, 0.37 if gaped else 0.51),
                M["teal_d"] if distant else M["teal_m"], bev=0.028,
                name="archive_drawer_front")
            # A single folded pull, mounted high. Leave the enamel beneath
            # uninterrupted except for the one water-damaged face.
            box((nose + 0.035, cy, cz + (0.04 if gaped else 0.16)),
                (0.095, 0.69, 0.085), pull, bev=0.016, name="archive_folded_pull")
        if jam and i == 0:
            _tide_mark(face + 0.002, cy, 0.46, M["archive_ochre"], M["archive_damp"])


def build(M):
    floor_seal(M, "Dead Letter Vault", "HELD IN TRUST", "REGISTER  ·  II")
    _vault_door(M)
    M = dict(M,
             archive_ink=mat("shadowed register ink", (0.115, 0.14, 0.12), rough=0.86),
             archive_ochre=mat("faded ochre marking", (0.49, 0.36, 0.19), rough=0.88),
             archive_damp=mat("brackish enamel stain", (0.056, 0.053, 0.032), rough=0.63),
             archive_stock=mat("saturated rag paper", (0.37, 0.27, 0.155), rough=0.92),
             archive_fold=mat("envelope flaps", (0.54, 0.415, 0.27), rough=0.87))

    # Common footing behind the hatch ties both wings back to the slab, below
    # its warning lip. Keep the door crown and handwheel free in silhouette.
    box((-4.96, 0.38, -0.34), (1.63, 12.64, 0.36), M["gunmetal"],
        bev=0.05, name="archive_threshold_spine")
    _archive_rank(M, -5.19, -6.94, (14, 15), 0.84, shadow=True)
    _archive_rank(M, -5.25, 0.48, (17, 18, 19), 0.84, shadow=False, jam=True)

    # Opposite aisle, clipped by the right frame rather than by the playable
    # diamond. Its deepest upper corner projects outside the near wall cap.
    _archive_rank(M, 7.72, 1.98, (27,), 0.85, shadow=True)
