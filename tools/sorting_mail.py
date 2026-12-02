"""Sorting line insert. Loaded by bake_assets with the live, registered Sorting scene."""
import numpy as np
import OpenImageIO as oiio


SIZE = 48
ANCHOR = (24, 34)  # Bottom of the load, on the .28-high roller crowns.


def dispatch_bundle():
    """A soft rectangular bale squeezed by a woven belly band, not a rigid crate."""
    cloth = mat("Ochre oilcloth", (.366, .204, .078), rough=.86)
    underside = mat("Oilcloth folded hem", (.225, .119, .050), rough=.89)
    web = mat("Tarred dispatch web", (.040, .061, .056), rough=.78)
    selvage = mat("Worn web selvage", (.180, .149, .089), rough=.84)
    stock = mat("Salt grey tally card", (.585, .695, .669), rough=.82)
    ink = mat("Cancelled tally", (.099, .179, .173), rough=.87)

    # Each station is (x, half beam, bottom, crown, fabric to the next station).
    # Splay the ends, lift the tucked corners off the belt and neck in under
    # the web. The web/selvages share the actual skin, with no hidden box inside.
    stations = (
        (-.142, .055, .033, .109, 0), (-.110, .092, .007, .145, 0),
        (-.067, .103, .000, .146, 0), (-.022, .099, .000, .144, 0),
        (-.011, .092, .002, .136, 3), (-.005, .092, .002, .136, 2),
        ( .031, .092, .002, .136, 3), ( .037, .092, .002, .136, 0),
        ( .050, .099, .000, .149, 0), ( .091, .101, .002, .154, 0),
        ( .119, .084, .013, .145, 0), ( .142, .052, .040, .108, 0),
    )
    bm = bmesh.new()
    previous = None
    for x, w, foot, crown, next_material in stations:
        section = ((-.68*w, foot), (.68*w, foot), (w, foot+.028),
                   (.97*w, crown-.034), (.72*w, crown), (-.66*w, crown),
                   (-w, crown-.027), (-.98*w, foot+.034))
        ring = [bm.verts.new((x, y, z)) for y, z in section]
        if previous is None:
            bm.faces.new(ring).material_index = 1
        else:
            for i in range(len(ring)):
                face = bm.faces.new((previous[i-1], previous[i], ring[i], ring[i-1]))
                face.material_index = 1 if fabric == 0 and i in (0, 1, 2) else fabric
        previous, fabric = ring, next_material
    bm.faces.new(ring).material_index = 1
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    bale = new_obj(bm, "Bound dispatch bale", (0, 0, 0), (0, 0, 0), cloth)
    for finish in (underside, web, selvage):
        bale.data.materials.append(finish)

    # A clipped-shoulder card. Its narrow tongue slips into the band; one broad
    # blue cancellation mark survives minification better than miniature type.
    bm = bmesh.new()
    outline = ((-.110, -.028), (-.022, -.038), (.002, -.024),
               (.005, -.004), (-.014, .023), (-.102, .034))
    def face_z(x):
        return .140 - .072*x
    rings = [[bm.verts.new((x, y, face_z(x)+dz)) for x, y in outline]
             for dz in (0, .005)]
    for ring in rings:
        bm.faces.new(ring)
    for i in range(len(outline)):
        bm.faces.new((rings[0][i-1], rings[0][i], rings[1][i], rings[1][i-1]))
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces[:])
    new_obj(bm, "Clipped dispatch tally", (0, 0, 0), (0, 0, 0), stock)
    box((-.080, .002, face_z(-.080)+.005), (.013, .048, .002), ink,
        rot=(0, .072, -.12), name="Tally cancellation")
    return group_rotate(0)


def _flat_matte(name, value):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nodes = m.node_tree.nodes
    nodes.clear()
    emission = nodes.new("ShaderNodeEmission")
    emission.inputs["Color"].default_value = (value, value, value, 1)
    m.node_tree.links.new(emission.outputs[0], nodes.new("ShaderNodeOutputMaterial").inputs["Surface"])
    return m


def foreground(plate, output):
    """Keep the beauty untouched. Sample coverage, never RGB, from the matte."""
    w, h = PLATE_W * PLATE_SS, PLATE_H * PLATE_SS
    beauty = oiio.ImageBuf(str(plate))
    spec = beauty.spec()
    if (spec.width, spec.height, spec.nchannels) != (w, h, 3):
        raise ValueError(f"{plate}: expected registered {w}x{h} RGB Sorting plate")
    scene = bpy.context.scene
    black, white = _flat_matte("Set holdout", 0), _flat_matte("Mail cover", 1)
    # Keep every camera-visible surface at its original depth, including the
    # untagged far stays and chute. Use object slots so instancing is harmless.
    for obj in scene.objects:
        if obj.type in {"MESH", "CURVE", "FONT"}:
            shade = white if obj.get("mail_occluder") else black
            for slot in obj.material_slots:
                slot.link = "OBJECT"
                slot.material = shade
    # This scene is discarded after the matte. Linear, unlit EXR gives true
    # subpixel edge coverage in either engine without filtering the interiors.
    if scene.render.engine == "CYCLES":
        scene.cycles.use_denoising = False
        scene.cycles.samples = 16
    scene.render.image_settings.file_format = "OPEN_EXR"
    scene.render.image_settings.color_depth = "16"
    matte_path = Path(PREVIEW) / "sorting_mail_matte.exr"
    matte_path.parent.mkdir(parents=True, exist_ok=True)
    render(str(matte_path))
    mask = oiio.ImageBuf(str(matte_path)).get_pixels("uint8", oiio.ROI(0, w, 0, h, 0, 1, 0, 1))[..., 0]
    ys, xs = np.flatnonzero(mask.any(axis=1)), np.flatnonzero(mask.any(axis=0))
    if not ys.size:
        raise ValueError("Sorting foreground has no visible mail covers")
    # Two *input* pixels of safety on each side; whole plate-design-pixel placement.
    left, top = max(0, (xs[0] - 2) // PLATE_SS), max(0, (ys[0] - 2) // PLATE_SS)
    right, bottom = (min(w // PLATE_SS, (xs[-1] + 3 + PLATE_SS - 1) // PLATE_SS),
                     min(h // PLATE_SS, (ys[-1] + 3 + PLATE_SS - 1) // PLATE_SS))
    x0, x1, y0, y1 = left * PLATE_SS, right * PLATE_SS, top * PLATE_SS, bottom * PLATE_SS
    rgba = np.empty((y1 - y0, x1 - x0, 4), dtype=np.uint8)
    rgba[..., :3] = beauty.get_pixels("uint8", oiio.ROI(x0, x1, y0, y1, 0, 1, 0, 3))
    rgba[..., 3] = mask[y0:y1, x0:x1]
    png = str(output / "foreground.png")
    spec = oiio.ImageSpec(int(x1 - x0), int(y1 - y0), 4, "uint8")
    # RGB is already the straight, encoded plate even at alpha zero. Do not
    # let the PNG writer divide it by alpha on the way out.
    spec.attribute("oiio:UnassociatedAlpha", 1)
    spec.attribute("oiio:ColorSpace", "sRGB")
    writer = oiio.ImageOutput.create(png)
    if not writer.open(png, spec) or not writer.write_image(rgba) or not writer.close():
        raise OSError(f"{png}: {writer.geterror()}")
    # Old-board-relative design rect: subtract the centred plate lead-in.
    rect = f"{left - BOARD_L} {top - BOARD_T} {right - left} {bottom - top}"
    (output / "foreground.rect").write_text(rect + "\n", encoding="ascii")
    print(f"WROTE {png} registered rect {rect}")
    return mask


def _check_footprint(mask, frame, pos):
    """True when the whole sprite footprint at world `pos` is behind solid cover."""
    alpha = oiio.ImageBuf(str(frame)).get_pixels("uint8")[..., 3]
    rows, cols = np.nonzero(alpha)
    if not rows.size:
        raise ValueError(f"{frame}: empty dispatch bundle")
    x, y, z = pos
    u, v = _design_xy(x, y, z, 450, 308)
    # Old board rect -> plate pixels (2x): add the centred plate lead-in.
    bx = (u + BOARD_L) * PLATE_SS
    by = (v + BOARD_T) * PLATE_SS
    # Frame pixels are authored at 3x; map them onto the 2x plate grid.
    step = PLATE_SS / SS
    off = np.round((cols - ANCHOR[0] * SS) * step).astype(int)
    ofy = np.round((rows - ANCHOR[1] * SS) * step).astype(int)
    # Include both taps of the fractional placement at the hidden loop seam.
    for iy in {math.floor(by), math.ceil(by)}:
        for ix in {math.floor(bx), math.ceil(bx)}:
            X, Y = ix + off, iy + ofy
            inb = (X >= 0) & (Y >= 0) & (X < mask.shape[1]) & (Y < mask.shape[0])
            if inb.all() and np.all(mask[Y, X] == 255):
                return True
    return False


def _check_reset(mask, output):
    """The hidden wrap must sit fully behind solid cover at both ends of the
    lane: the intake start pose and the dispatch exit pose, which the larger
    plate now shows where it used to be offscreen."""
    if not _check_footprint(mask, output / "0.png", (-.85, 4.70, .28)):
        raise ValueError("Mail reset at (-.85, 4.70, .28) shows through the intake")
    if not _check_footprint(mask, output / "4.png", (-4.70, -6.00, .28)):
        raise ValueError("Mail reset at (-4.70, -6.00, .28) shows through the outlet")
    print("Sorting reset: intake and outlet footprints sit behind solid covers")


def bake(engine, plate):
    output = Path(OUT) / "sorting_mail"
    output.mkdir(parents=True, exist_ok=True)
    mask = foreground(plate, output)
    fresh()
    setup(SIZE*SS, SIZE*SS, SIZE/PX, (ANCHOR[1]-SIZE/2)*SS, True, engine)
    _check_registration("sorting_mail", ((0, 0, 0), (.14, .10, .16)), SIZE, SIZE, *ANCHOR)
    arena_daylight()
    bundle = dispatch_bundle()
    for i in range(5):
        bundle.rotation_euler.z = math.pi + i*math.pi/8
        frame = output / f"{i}.png"
        render(str(frame))
    _check_reset(mask, output)
