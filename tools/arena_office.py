"""Postmaster's Office landmarks. The arena baker supplies primitives and lighting."""


def banker_lamp(M, x, y, z):
    """Arched enamel hood on a brass yoke; the lit opening faces the blotter."""
    cyl((x, y, z + 0.035), 0.15, 0.07, M["brass_d"], r2=0.12, seg=16, name="lamp_foot")
    beam((x, y, z + 0.07), (x, y, z + 0.38), 0.034, M["brass"], name="lamp_standard")
    for side in (-1, 1):
        beam((x, y, z + 0.37), (x + side * 0.32, y - 0.06, z + 0.52),
             0.026, M["brass"], name="lamp_yoke")

    # A half-barrel rather than a globe: straight lower lip and arched ends.
    bm = bmesh.new()
    ends = []
    for side in (-1, 1):
        end = []
        for i in range(13):
            angle = math.pi * i / 12
            end.append(bm.verts.new((side * 0.33, 0.16 * math.cos(angle), 0.17 * math.sin(angle))))
        ends.append(end)
    left, right = ends
    bm.faces.new(tuple(reversed(left)))
    bm.faces.new(right)
    for i in range(12):
        bm.faces.new((left[i], left[i + 1], right[i + 1], right[i])).smooth = True
    bm.faces.new((left[-1], left[0], right[0], right[-1]))
    hood = new_obj(bm, "banker_hood", (x, y - 0.07, z + 0.50), (0, 0, 0), M["glass"])
    hood.visible_glossy = False
    # The lit diffuser and the point light stay visible to the camera but not to
    # glossy rays: their mirror images in the clear-coated floor would read as a
    # hostile bolt in the boss chamber.
    box((x, y - 0.07, z + 0.493), (0.60, 0.27, 0.028), M["lamp"], bev=0.01, name="lamp_diffuser").visible_glossy = False
    light("POINT", (x, y - 0.16, z + 0.43), 12, (1.0, 0.71, 0.37), 0.15).visible_glossy = False


# The desk is a squat 0.8x so the crest sits low enough, and left of centre, to
# stay clear of the HUD cards that cover the top of the window (boss bar top
# centre, location and telemetry cards top right).
K = 0.8
TOP = 1.21 * K


def desk(M):
    # Twin stepped pedestals, separated by a real knee opening under the apron.
    for x in (-1.64, 2.28):
        box((x, 4.84, 0.055 * K), (1.28, 1.24, 0.23 * K), M["walnut"], bev=0.045, name="desk_plinth")
        box((x, 4.86, 0.55 * K), (1.14, 1.14, 0.78 * K), M["lacquer"], bev=0.045, name="desk_pedestal")
        for z in (0.36, 0.70):
            box((x, 4.275, z * K), (0.94, 0.065, 0.30 * K), M["veneer"], bev=0.035, name="drawer_front")
            box((x, 4.237, (z + 0.025) * K), (0.33, 0.05, 0.065), M["brass_d"], bev=0.024, name="drawer_pull")
    box((0.32, 5.20, 0.72 * K), (3.06, 0.17, 0.57 * K), M["lacquer"], bev=0.04, name="modesty_panel")
    box((0.32, 4.91, 0.96 * K), (5.14, 1.16, 0.19 * K), M["walnut"], bev=0.035, name="desk_apron")
    box((0.32, 4.88, 1.055 * K), (5.28, 1.25, 0.05 * K), M["brass_d"], bev=0.013, name="desk_stringing")
    box((0.32, 4.88, 1.14 * K), (5.34, 1.30, 0.14 * K), M["veneer"], bev=0.047, name="writing_top")
    box((0.16, 4.73, TOP + 0.008), (2.36, 0.78, 0.024), M["leather"], bev=0.01, name="writing_blotter")

    # Low shoulders leave the lamps free to break the skyline. The high bay sits
    # left of centre and carries the seal instead of repeating a wall of cubbies.
    for x0, x1, rise in ((-1.88, -1.40, 0.30), (-1.40, -0.25, 0.81),
                         (-0.25, 0.20, 0.50), (0.20, 0.62, 0.30)):
        top = TOP + rise
        box(((x0 + x1) / 2, 5.35, (TOP + top) / 2),
            (x1 - x0, 0.24, rise), M["lacquer"], name="stepped_escutcheon")
        box(((x0 + x1) / 2, 5.35, top + 0.035), (x1 - x0 + 0.05, 0.29, 0.07),
            M["veneer"], bev=0.02, name="escutcheon_coping")
    bay_top = TOP + 0.81 + 0.07
    ex = -0.825
    box((ex, 5.35, bay_top + 0.065), (0.95, 0.24, 0.13), M["walnut"], bev=0.035, name="crest_crown")
    box((ex, 5.35, bay_top + 0.165), (0.62, 0.21, 0.07), M["brass_d"], bev=0.02, name="crest_cap")

    # Brass letter with a dark chased fold, two ribbon ends and a red wax boss.
    y, ez = 5.17, 1.41
    box((ex, y + 0.035, ez), (1.0, 0.08, 0.58), M["brass_d"], bev=0.03, name="letter_reveal")
    box((ex, y - 0.012, ez), (0.92, 0.04, 0.49), M["brass"], bev=0.016, name="brass_envelope")
    for side in (-1, 1):
        beam((ex + side * 0.44, y - 0.04, ez + 0.225), (ex, y - 0.04, ez - 0.045),
             0.024, M["walnut"], seg=8, name="engraved_fold")
        box((ex + side * 0.055, y - 0.059, ez - 0.16), (0.08, 0.026, 0.21),
            M["wax_d"], rot=(0, -side * 0.30, 0), name="seal_ribbon")
    sph((ex, y - 0.081, ez - 0.045), 0.12, M["wax"], scale=(1.0, 0.40, 0.94), seg=16, name="wax_seal")

    for x in (-1.76, 2.52):
        banker_lamp(M, x, 4.78, TOP)
    # Bound dispatch ledger: just one bright fore-edge against the dark blotter.
    ledger_turn = (0, 0, -0.15)
    for dz, width, depth, height, material in ((0.039, 0.73, 0.50, 0.04, "lacquer"),
                                                (0.093, 0.69, 0.46, 0.07, "paper"),
                                                (0.149, 0.73, 0.50, 0.045, "lacquer")):
        box((-0.47, 4.70, TOP + dz), (width, depth, height), M[material], rot=ledger_turn, bev=0.012, name="ledger")


def visitors_chair(M):
    # A lone club chair across from the desk, facing in over the left rim.
    x, y = -4.86, -0.70
    for side in (-1, 1):
        box((x, y + side * 0.49, 0.105), (1.24, 0.15, 0.30), M["walnut"], bev=0.045, name="chair_sled")
    box((x, y, 0.33), (1.16, 1.29, 0.27), M["veneer"], bev=0.06, name="chair_frame")
    box((x + 0.07, y, 0.54), (0.94, 1.01, 0.24), M["leather"], bev=0.10, name="seat_cushion")
    rake = (0, -0.17, 0)
    box((x - 0.49, y, 1.01), (0.19, 1.27, 1.37), M["walnut"], rot=rake, bev=0.078, name="raked_chair_back")
    box((x - 0.37, y, 1.04), (0.23, 1.12, 1.14), M["leather"], rot=rake, bev=0.10, name="upholstered_back")
    for side in (-1, 1):
        ay = y + side * 0.55
        # Keep the walnut sides just inside the back's outer side planes.
        box((x, ay, 0.62), (1.02, 0.168, 0.42), M["walnut"], bev=0.055, name="arm_side")
        # The bevel inset also clears the walnut arm's vertical panels.
        box((x + 0.02, ay, 0.81), (1.07, 0.25, 0.22), M["leather"], bev=0.097, name="rolled_arm")


def _tide_casting():
    """One world-space waterline across the shoes, not a stripe on each part."""
    m = mat("of_tidal_iron", (0.030, 0.059, 0.061), metal=0.32, rough=0.66)
    nt = m.node_tree
    position = nt.nodes.new("ShaderNodeNewGeometry").outputs["Position"]
    xyz = nt.nodes.new("ShaderNodeSeparateXYZ")
    nt.links.new(position, xyz.inputs[0])
    erosion = nt.nodes.new("ShaderNodeTexNoise")
    nt.links.new(position, erosion.inputs["Vector"])
    erosion.inputs["Scale"].default_value = 3.8
    erosion.inputs["Detail"].default_value = 1.5
    datum = nt.nodes.new("ShaderNodeMath")
    datum.operation = "MULTIPLY_ADD"
    nt.links.new(erosion.outputs["Fac"], datum.inputs[0])
    datum.inputs[1].default_value = 0.32
    datum.inputs[2].default_value = 1.0
    level = nt.nodes.new("ShaderNodeMath")
    level.operation = "ADD"
    nt.links.new(datum.outputs[0], level.inputs[0])
    nt.links.new(xyz.outputs["Z"], level.inputs[1])
    patina = nt.nodes.new("ShaderNodeValToRGB")
    ramp = patina.color_ramp
    ramp.elements[0].color = (0.016, 0.034, 0.036, 1)
    ramp.elements[1].color = (0.026, 0.054, 0.057, 1)
    for height, rgb in ((0.26, (0.055, 0.047, 0.033)), (0.32, (0.10, 0.090, 0.065)),
                        (0.39, (0.080, 0.108, 0.101)), (0.42, (0.026, 0.054, 0.057))):
        ramp.elements.new(height).color = (*rgb, 1)
    nt.links.new(level.outputs[0], patina.inputs[0])
    nt.links.new(patina.outputs[0], nt.nodes.get("Principled BSDF").inputs["Base Color"])
    return m


def _casting(x, y, z, width, profile, material, name):
    """Extrude a CCW side elevation (depth, height) across the machine."""
    bm = bmesh.new()
    ends = [[bm.verts.new((side * width / 2, depth, height)) for depth, height in profile]
            for side in (-1, 1)]
    left, right = ends
    bm.faces.new(tuple(reversed(left)))
    bm.faces.new(right)
    for i in range(len(profile)):
        bm.faces.new((left[i - 1], left[i], right[i], right[i - 1]))
    return new_obj(bm, name, (x, y, z), (0, 0, 0), material)


def _transfer_lock(M, x, y, z):
    # A projecting sill, deep throat and shutter behind two cast cheeks. The
    # uninterrupted black slit under the shutter is the size cue, not a light.
    box((x, y, z - 0.12), (1.94, 1.37, 0.24), M["iron"], bev=0.04, name="lock_bed")
    box((x, y + 0.17, z - 0.78), (1.39, 0.84, 1.18), M["tide"], bev=0.055, name="lock_shoe")
    cheek = ((-0.54, 0.00), (0.60, 0.00), (0.60, 1.20), (0.10, 1.20),
             (-0.33, 1.04), (-0.33, 0.68), (-0.54, 0.48))
    for side in (-1, 1):
        _casting(x + side * 0.81, y, z, 0.19, cheek, M["enamel"], "lock_cheek")
    _casting(x, y, z, 1.44, ((-0.30, 0.90), (0.58, 0.90), (0.58, 1.18),
                             (0.11, 1.18), (-0.30, 1.025)), M["enamel"], "lock_hood")
    box((x, y + 0.47, z + 0.46), (1.45, 0.17, 0.93), M["iron"], name="mail_throat")
    box((x, y + 0.16, z + 0.88), (1.40, 0.10, 0.37), M["bronze"],
        bev=0.025, name="shutter_blade")
    _casting(x, y, z, 1.65, ((-0.63, 0.39), (0.32, 0.51), (0.32, 0.58),
                             (-0.63, 0.47)), M["bronze"], "receiving_sill")
    box((x, y - 0.03, z + 0.22), (1.43, 0.84, 0.45), M["enamel"],
        bev=0.032, name="lock_chest")
    cyl((x + 0.91, y + 0.06, z + 0.83), 0.154, 0.068, M["iron"],
        rot=(0, math.pi / 2, 0), seg=12, smooth=False, name="shutter_trunnion")


def _dispatch_works(M):
    # Low service castings, not an extension of the walkable tile. A covered
    # trunk turns behind the visitor's seat and runs under the counter to the
    # outgoing lock. Leave the elbow open to the water under the trunk.
    box((0.32, 5.06, -0.12), (5.63, 1.64, 0.24), M["enamel"],
        bev=0.048, name="counter_sill")
    box((-4.98, -0.70, -0.12), (1.48, 1.89, 0.24), M["enamel"],
        bev=0.045, name="visitor_landing")
    box((-5.66, 1.91, -0.44), (0.52, 7.72, 0.58), M["enamel"],
        bev=0.055, name="dispatch_trunk_return")
    box((-0.075, 5.76, -0.44), (11.69, 0.56, 0.60), M["enamel"],
        bev=0.055, name="dispatch_trunk")
    for y in (-1.74, 1.08, 3.89):
        box((-5.66, y, -0.44), (0.60, 0.15, 0.65), M["bronze"],
            bev=0.028, name="return_socket")
    for x in (-3.54, -0.76, 2.02, 4.80):
        box((x, 5.76, -0.44), (0.15, 0.64, 0.67), M["bronze"],
            bev=0.028, name="main_socket")
    # Maintain the veneer above the service level. The wall of each shoe
    # below it retains the same ragged salt and oxide deposit.
    _casting(-5.66, 5.76, -0.48, 0.80, ((-0.26, -1.26), (0.33, -1.26),
                                         (0.42, -0.30), (0.42, 0), (-0.46, 0),
                                         (-0.46, -0.22), (-0.26, -0.44)),
             M["tide"], "elbow_thrust_block")
    for x, y in ((-5.25, -0.70), (-1.64, 5.10), (2.28, 5.10)):
        _casting(x, y, -0.21, 0.87, ((-0.32, -1.17), (0.36, -1.17), (0.47, -0.29),
                                     (0.64, -0.13), (0.64, 0), (-0.56, 0),
                                     (-0.56, -0.15), (-0.32, -0.40)), M["tide"], "sill_bracket")
    _transfer_lock(M, 4.12, 5.16, 0.0)

    # Only the inboard cheek and part of the mouth enter from the near right
    # cut. The bed overlaps its own feed duct, not a corner of the combat slab.
    _transfer_lock(M, 8.42, 1.60, -0.20)
    box((8.83, 2.13, -0.66), (2.45, 0.53, 0.60), M["enamel"],
        bev=0.052, name="near_feed")


def build(M):
    floor_seal(M, "Postmaster", "OFFICE OF FINAL DISPATCH", "REGISTER  ·  III")
    office = dict(M,
                  walnut=mat("of_walnut", (0.082, 0.032, 0.018), rough=0.44, coat=0.38),
                  veneer=mat("of_veneer", (0.24, 0.108, 0.048), rough=0.39, coat=0.48),
                  lacquer=mat("of_lacquer", (0.21, 0.045, 0.031), rough=0.33, coat=0.68),
                  leather=mat("of_leather", (0.036, 0.073, 0.053), rough=0.53, coat=0.18),
                  enamel=mat("of_service_enamel", (0.026, 0.066, 0.069), metal=0.28, rough=0.56),
                  iron=mat("of_cast_iron", (0.022, 0.029, 0.030), metal=0.47, rough=0.60),
                  bronze=mat("of_service_bronze", (0.151, 0.110, 0.066), metal=0.63, rough=0.57),
                  tide=_tide_casting(),
                  lamp=mat("of_opal", (0.79, 0.62, 0.36), rough=0.35, emit=(1.0, 0.72, 0.34), strength=1.4))
    _dispatch_works(office)
    desk(office)
    visitors_chair(office)
