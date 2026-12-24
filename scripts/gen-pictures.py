#!/usr/bin/env python3
"""Writes rust/powerup-core/src/picture/art.rs from assets/pictures/*.svg.

The device pictures (DESIGN v2.73) are original PowerUp illustrations kept
as SVG, one per built-in profile. This script reads them, checks that they
keep the art rules and writes them as Rust tables the core serves; the apps
draw the core's data and never read the SVGs. Python 3, standard library
only:

    python3 scripts/gen-pictures.py           # rewrite art.rs
    python3 scripts/gen-pictures.py --check   # fail if art.rs is stale

The rules it checks (it stops at the first one broken, naming the file):

- the root is <svg viewBox="0 0 W H">, holding <g id="body"> first and then
  one <g id="control:ID"> per control of the profile, every id exactly once
  (rust/powerup-core/src/profile.rs is read for the ids and their order);
  a group carries its id only (no transform, opacity or fill to drop);
- every attribute value is double-quoted, and a label's text uses only
  &amp; &lt; &gt; &quot; &apos; and numeric character references;
- shapes are <path>, <circle>, <ellipse> and <rect> only; a path's d uses
  absolute M, L, C, Q and Z only;
- every colour is one of the roles (ROLES below), or "none"; every shape
  says its fill, so nothing falls back to SVG's black;
- a control holds one class="hit" shape filled in keyFill and stroked in
  keyStroke, any class="detail" shapes and one <text class="label"> with
  text-anchor="middle" and dominant-baseline="central";
- body art may carry data-tag="lightbar" (the light bar's strips, which the
  apps recolour) or data-tag="deck" (a <rect> plate the macOS keyboard crop
  shortens), and data-control="ID" (drawn only with that control);
- every hit shape lies inside the canvas and no two hit areas overlap.

The SVGs and this script are hashed into art.rs, and a core test hashes
them again (picture::tests::the_art_is_generated_from_the_svgs), so an SVG
or generator change without a rerun, or a hand edit of art.rs, fails
`cargo test` with nothing but Rust.
"""

import hashlib
import math
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ASSETS = os.path.join(ROOT, "assets", "pictures")
PROFILE_RS = os.path.join(ROOT, "rust", "powerup-core", "src", "profile.rs")
OUTPUT = os.path.join(ROOT, "rust", "powerup-core", "src", "picture", "art.rs")
SCRIPT = os.path.join(ROOT, "scripts", "gen-pictures.py")

# Profile id, SVG file, the profile.rs table of its controls, the Rust const.
PICTURES = [
    ("dualsense", "dualsense.svg", "DUALSENSE_CONTROLS", "DUALSENSE"),
    ("xbox", "xbox.svg", "XBOX_CONTROLS", "XBOX"),
    ("generic-gamepad", "generic-gamepad.svg", "GENERIC_GAMEPAD_CONTROLS", "GENERIC_GAMEPAD"),
    ("keyboard", "keyboard.svg", "KEYBOARD_CONTROLS", "KEYBOARD"),
    ("media-keys", "media-keys.svg", "MEDIA_KEYS_CONTROLS", "MEDIA_KEYS"),
]

# The colour roles, with the colour each is drawn in (PictureRole).
ROLES = {
    "#23272E": "Shell",
    "#2B3038": "ShellLight",
    "#1A1D22": "ShellDark",
    "#15171B": "Well",
    "#4A505A": "Line",
    "#2E333B": "KeyFill",
    "#6B717A": "KeyStroke",
    "#E6E8EB": "Label",
    "#2F6FEB": "Accent",
}

SHAPE_ATTRIBUTES = {
    "path": ["d"],
    "circle": ["cx", "cy", "r"],
    "ellipse": ["cx", "cy", "rx", "ry"],
    "rect": ["x", "y", "width", "height"],
}
STYLE_ATTRIBUTES = {
    "fill", "stroke", "stroke-width", "opacity", "fill-opacity", "stroke-opacity",
    "stroke-dasharray", "stroke-linecap", "stroke-linejoin",
}
MARK_ATTRIBUTES = {"class", "id", "data-tag", "data-control"}
LABEL_ATTRIBUTES = {
    "class", "x", "y", "text-anchor", "dominant-baseline", "font-family", "font-weight",
    "font-size", "fill", "opacity",
}
TAGS = {"lightbar": "Lightbar", "deck": "Deck"}

TOKEN = re.compile(r"<!--.*?-->|<[^>]+>|[^<]+", re.S)
ATTRIBUTE = re.compile(r'([A-Za-z_:][-A-Za-z0-9_:.]*)\s*=\s*"([^"]*)"')
ENTITY = re.compile(r"&([^;\s&]*)(;?)")
NAMED_ENTITIES = {"amp": "&", "lt": "<", "gt": ">", "quot": '"', "apos": "'"}
NUMBER = re.compile(r"[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?")


class ArtError(Exception):
    pass


def fail(where, message):
    raise ArtError(f"{where}: {message}")


def entity(where, name, semicolon):
    """An XML character reference's character: the five named ones and
    numeric ones (`&#10005;`, `&#x2715;`); anything else is refused."""
    if not semicolon:
        fail(where, "the label has a bare & (write &amp;)")
    if name in NAMED_ENTITIES:
        return NAMED_ENTITIES[name]
    match = re.fullmatch(r"#(?:x([0-9A-Fa-f]+)|([0-9]+))", name)
    if match:
        code = int(match.group(1), 16) if match.group(1) else int(match.group(2))
        if 0 < code <= 0x10FFFF and not 0xD800 <= code <= 0xDFFF:
            return chr(code)
    fail(where, f"the label has &{name}; (only &amp; &lt; &gt; &quot; &apos; and numeric references)")


def number(where, text):
    try:
        value = float(text)
    except ValueError:
        fail(where, f"{text!r} is not a number")
    if not math.isfinite(value):
        fail(where, f"{text!r} is not finite")
    return value


def control_ids(table):
    """The control ids of one profile.rs table, in profile order."""
    with open(PROFILE_RS, encoding="utf-8") as f:
        source = f.read()
    match = re.search(rf"const {table}: \[\(&str, &str, &str\); \d+\] = \[(.*?)\n\];", source, re.S)
    if not match:
        raise ArtError(f"profile.rs: no table {table}")
    return re.findall(r'^\s*\("([^"]+)",', match.group(1), re.M)


# MARK: Path data


def parse_path(where, d):
    """Absolute M/L/C/Q/Z path data as segments: ("M", x, y), ("L", x, y),
    ("Q", x1, y1, x, y), ("C", x1, y1, x2, y2, x, y), ("Z",). A command's
    extra coordinates repeat it (after M, as L), as SVG reads them."""
    counts = {"M": 2, "L": 2, "Q": 4, "C": 6, "Z": 0}
    tokens = re.findall(r"[A-Za-z]|[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?", d)
    rest = re.sub(r"[A-Za-z]|[-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?|[\s,]", "", d)
    if rest:
        fail(where, f"path data has {rest!r}")
    segments = []
    command = None
    index = 0
    started = False
    while index < len(tokens):
        token = tokens[index]
        if token.isalpha():
            if token not in counts:
                fail(where, f"path command {token!r} (only absolute M, L, C, Q and Z)")
            command = token
            index += 1
            if command == "Z":
                if not started:
                    fail(where, "Z before M")
                segments.append(("Z",))
                continue
        elif command is None or command == "Z":
            fail(where, "path data starts without a command")
        if command != "M" and not started:
            fail(where, "path data must start with M")
        count = counts[command]
        values = tokens[index:index + count]
        if len(values) < count or any(value.isalpha() for value in values):
            fail(where, f"{command} needs {count} numbers")
        segments.append((command, *[number(where, value) for value in values]))
        index += count
        started = True
        if command == "M":
            command = "L"
    if not segments or segments[0][0] != "M":
        fail(where, "path data must start with M")
    return segments


def flatten(geometry, steps=24):
    """The shape's outline as polygons (one per subpath), for its bounds and
    the overlap check; curves become `steps` straight pieces."""
    kind = geometry[0]
    if kind == "circle":
        _, cx, cy, r = geometry
        return [[(cx + r * math.cos(2 * math.pi * i / 96), cy + r * math.sin(2 * math.pi * i / 96))
                 for i in range(96)]]
    if kind == "ellipse":
        _, cx, cy, rx, ry = geometry
        return [[(cx + rx * math.cos(2 * math.pi * i / 96), cy + ry * math.sin(2 * math.pi * i / 96))
                 for i in range(96)]]
    if kind == "rect":
        _, x, y, w, h, r = geometry
        r = min(r, w / 2, h / 2)
        if r <= 0:
            return [[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]]
        points = []
        for cx, cy, start in ((x + w - r, y + r, -90), (x + w - r, y + h - r, 0),
                              (x + r, y + h - r, 90), (x + r, y + r, 180)):
            for i in range(steps + 1):
                angle = math.radians(start + 90 * i / steps)
                points.append((cx + r * math.cos(angle), cy + r * math.sin(angle)))
        return [points]
    polygons = []
    current = []
    x = y = 0.0
    start = (0.0, 0.0)
    for segment in geometry[1]:
        op = segment[0]
        if op != "M" and not current:
            current = [(x, y)]
        if op == "M":
            if len(current) > 1:
                polygons.append(current)
            x, y = segment[1], segment[2]
            start = (x, y)
            current = [(x, y)]
        elif op == "L":
            x, y = segment[1], segment[2]
            current.append((x, y))
        elif op == "Q":
            x1, y1, x2, y2 = segment[1:]
            for i in range(1, steps + 1):
                t = i / steps
                current.append(((1 - t) ** 2 * x + 2 * (1 - t) * t * x1 + t * t * x2,
                                (1 - t) ** 2 * y + 2 * (1 - t) * t * y1 + t * t * y2))
            x, y = x2, y2
        elif op == "C":
            x1, y1, x2, y2, x3, y3 = segment[1:]
            for i in range(1, steps + 1):
                t = i / steps
                u = 1 - t
                current.append((u ** 3 * x + 3 * u * u * t * x1 + 3 * u * t * t * x2 + t ** 3 * x3,
                                u ** 3 * y + 3 * u * u * t * y1 + 3 * u * t * t * y2 + t ** 3 * y3))
            x, y = x3, y3
        elif op == "Z":
            if len(current) > 1:
                polygons.append(current)
            x, y = start
            current = []
    if len(current) > 1:
        polygons.append(current)
    return polygons


def bounds(geometry):
    points = [point for polygon in flatten(geometry) for point in polygon]
    xs = [p[0] for p in points]
    ys = [p[1] for p in points]
    return min(xs), min(ys), max(xs), max(ys)


def _cross(o, a, b):
    return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])


def _segments_cross(p1, p2, q1, q2):
    d1, d2 = _cross(q1, q2, p1), _cross(q1, q2, p2)
    d3, d4 = _cross(p1, p2, q1), _cross(p1, p2, q2)
    return ((d1 > 0) != (d2 > 0)) and ((d3 > 0) != (d4 > 0)) and 0 not in (d1, d2, d3, d4)


def _inside(point, polygons):
    """Even-odd point in polygon, over every subpath."""
    x, y = point
    inside = False
    for polygon in polygons:
        n = len(polygon)
        for i in range(n):
            (x1, y1), (x2, y2) = polygon[i], polygon[(i + 1) % n]
            if (y1 > y) != (y2 > y) and x < x1 + (y - y1) * (x2 - x1) / (y2 - y1):
                inside = not inside
    return inside


def overlap(a, b):
    """Whether two hit areas share any area (touching edges don't count)."""
    ab, bb = bounds(a), bounds(b)
    if ab[2] <= bb[0] or bb[2] <= ab[0] or ab[3] <= bb[1] or bb[3] <= ab[1]:
        return False
    pa, pb = flatten(a), flatten(b)
    for poly_a in pa:
        for i in range(len(poly_a)):
            for poly_b in pb:
                for j in range(len(poly_b)):
                    if _segments_cross(poly_a[i], poly_a[(i + 1) % len(poly_a)],
                                       poly_b[j], poly_b[(j + 1) % len(poly_b)]):
                        return True
    return _inside(pa[0][0], pb) or _inside(pb[0][0], pa)


# MARK: Reading an SVG


def elements(where, text):
    """(name, attributes, text, closing) per tag, comments dropped."""
    out = []
    for token in TOKEN.findall(text):
        if token.startswith("<!--") or token.startswith("<?"):
            continue
        if token.startswith("</"):
            out.append((token[2:-1].strip(), {}, None, True))
        elif token.startswith("<"):
            match = re.match(r"<\s*([A-Za-z]+)", token)
            if not match:
                fail(where, f"cannot read {token[:40]!r}")
            pairs = ATTRIBUTE.findall(token)
            # Whatever ATTRIBUTE didn't read (a single-quoted or unquoted
            # value, a bare word) would be dropped without a word: refuse it.
            rest = ATTRIBUTE.sub("", token[match.end():]).rstrip(">").rstrip().rstrip("/").strip()
            if rest:
                fail(where, f"<{match.group(1)}> has {rest[:40]!r} (attribute values are double-quoted)")
            attributes = {}
            for key, value in pairs:
                if key in attributes:
                    fail(where, f"{key} given twice")
                attributes[key] = value
            self_closing = token.rstrip(">").rstrip().endswith("/")
            out.append((match.group(1), attributes, None, False))
            if self_closing:
                out.append((match.group(1), {}, None, True))
        elif token.strip():
            out.append(("#text", {}, token.strip(), False))
    return out


def role(where, value):
    if value == "none":
        return None
    role_name = ROLES.get(value.upper())
    if role_name is None:
        fail(where, f"colour {value} is not a role")
    return role_name


def art(where, name, attributes, group):
    """One shape and its style, as the generator writes it."""
    allowed = set(SHAPE_ATTRIBUTES[name]) | STYLE_ATTRIBUTES | MARK_ATTRIBUTES
    if name == "rect":
        allowed |= {"rx", "ry"}
    for key in attributes:
        if key not in allowed:
            fail(where, f"<{name}> has {key}, which pictures don't use")
    for key in SHAPE_ATTRIBUTES[name]:
        if key not in attributes:
            fail(where, f"<{name}> has no {key}")
    if "fill" not in attributes:
        fail(where, f"<{name}> says no fill (write fill=\"none\")")
    if name == "path":
        geometry = ("path", parse_path(where, attributes["d"]))
    elif name == "circle":
        geometry = ("circle", *[number(where, attributes[k]) for k in ("cx", "cy", "r")])
    elif name == "ellipse":
        geometry = ("ellipse", *[number(where, attributes[k]) for k in ("cx", "cy", "rx", "ry")])
    else:
        rx = attributes.get("rx", attributes.get("ry", "0"))
        if attributes.get("ry", rx) != rx:
            fail(where, "a rect's rx and ry differ")
        geometry = ("rect", *[number(where, attributes[k]) for k in ("x", "y", "width", "height")],
                    number(where, rx))
    fill = role(where, attributes["fill"])
    stroke = role(where, attributes.get("stroke", "none"))
    width = number(where, attributes.get("stroke-width", "1")) if stroke else 0.0
    dash = []
    if "stroke-dasharray" in attributes:
        dash = [number(where, v) for v in re.split(r"[\s,]+", attributes["stroke-dasharray"].strip())]
    for key, word in (("stroke-linecap", "round"), ("stroke-linejoin", "round")):
        if key in attributes and attributes[key] != word:
            fail(where, f"{key}={attributes[key]!r} (only {word!r})")
    tag = attributes.get("data-tag")
    if tag is not None and tag not in TAGS:
        fail(where, f"data-tag={tag!r}")
    if tag is not None and group != "body":
        fail(where, "only body art is tagged")
    if attributes.get("id", "").startswith("lightbar") and tag != "lightbar":
        fail(where, f"{attributes['id']} is not tagged data-tag=\"lightbar\"")
    if tag == "deck" and name != "rect":
        fail(where, "a deck plate is a <rect>")
    owner = attributes.get("data-control")
    if owner is not None and group != "body":
        fail(where, "data-control is for body art")
    return {
        "geometry": geometry,
        "fill": fill,
        "stroke": stroke,
        "stroke_width": width,
        "opacity": number(where, attributes.get("opacity", "1")),
        "fill_opacity": number(where, attributes.get("fill-opacity", "1")),
        "stroke_opacity": number(where, attributes.get("stroke-opacity", "1")),
        "dash": dash,
        "round_caps": attributes.get("stroke-linecap") == "round",
        "round_joins": attributes.get("stroke-linejoin") == "round",
        "tag": TAGS.get(tag) if tag else None,
        "control": owner,
        "class": attributes.get("class"),
    }


def read_picture(profile, file_name, ids):
    path = os.path.join(ASSETS, file_name)
    where = f"assets/pictures/{file_name}"
    with open(path, encoding="utf-8") as f:
        text = f.read()
    items = elements(where, text)
    if not items or items[0][0] != "svg":
        fail(where, "the root is not <svg>")
    view_box = items[0][1].get("viewBox", "").split()
    if len(view_box) != 4 or [number(where, v) for v in view_box[:2]] != [0, 0]:
        fail(where, "viewBox must be \"0 0 W H\"")
    width, height = number(where, view_box[2]), number(where, view_box[3])
    body = []
    controls = {}
    order = []
    group = None
    current = None
    stack = 0
    index = 1
    while index < len(items):
        name, attributes, text_value, closing = items[index]
        index += 1
        if name == "svg" and closing:
            break
        if name == "g":
            if closing:
                stack -= 1
                if stack == 0:
                    if current is not None:
                        finish_control(where, current)
                    group, current = None, None
                continue
            if stack != 0:
                fail(where, "groups don't nest")
            # A group's transform, opacity or fill would be dropped, and
            # its art drawn somewhere else: a group carries its id only.
            for key in attributes:
                if key != "id":
                    fail(where, f"a group has {key} (only an id)")
            stack = 1
            group_id = attributes.get("id", "")
            if group_id == "body":
                if body or controls:
                    fail(where, "<g id=\"body\"> comes first, once")
                group = "body"
            elif group_id.startswith("control:"):
                control_id = group_id[len("control:"):]
                if control_id in controls:
                    fail(where, f"{control_id} is drawn twice")
                if control_id not in ids:
                    fail(where, f"{control_id} is not a {profile} control")
                group = "control"
                current = {"id": control_id, "hit": None, "details": [], "label": None}
                controls[control_id] = current
                order.append(control_id)
            else:
                fail(where, f"unknown group {group_id!r}")
            continue
        if closing:
            continue
        if group is None:
            fail(where, f"<{name}> outside a group")
        spot = f"{where} ({'body' if group == 'body' else 'control:' + current['id']})"
        if name == "text":
            if group != "control":
                fail(spot, "text outside a control")
            label_text = ""
            if index < len(items) and items[index][0] == "#text":
                label_text = items[index][2]
                index += 1
            if index >= len(items) or items[index][0] != "text" or not items[index][3]:
                fail(spot, "a label holds text only")
            index += 1
            read_label(spot, current, attributes, label_text)
            continue
        if name not in SHAPE_ATTRIBUTES:
            fail(spot, f"<{name}> is not a picture shape")
        shape = art(spot, name, attributes, group)
        if group == "body":
            if shape["class"] is not None:
                fail(spot, "body art has no class")
            if shape["control"] is not None and shape["control"] not in ids:
                fail(spot, f"data-control={shape['control']!r} is not a {profile} control")
            body.append(shape)
        elif shape["class"] == "hit":
            if current["hit"] is not None:
                fail(spot, "two hit shapes")
            if current["details"]:
                fail(spot, "the hit shape comes before the details")
            if shape["fill"] != "KeyFill" or shape["stroke"] != "KeyStroke":
                fail(spot, "the hit shape is filled in keyFill and stroked in keyStroke")
            current["hit"] = shape
        elif shape["class"] == "detail":
            if current["hit"] is None:
                fail(spot, "a detail before the hit shape")
            current["details"].append(shape)
        else:
            fail(spot, "a control's shape is class=\"hit\" or class=\"detail\"")
    missing = [i for i in ids if i not in controls]
    if missing:
        fail(where, f"no shape for {', '.join(missing)}")
    if not body:
        fail(where, "no body art")
    for control_id in order:
        x0, y0, x1, y1 = bounds(controls[control_id]["hit"]["geometry"])
        if x0 < 0 or y0 < 0 or x1 > width or y1 > height:
            fail(where, f"{control_id} leaves the canvas")
    for i, a in enumerate(order):
        for b in order[i + 1:]:
            if overlap(controls[a]["hit"]["geometry"], controls[b]["hit"]["geometry"]):
                fail(where, f"{a} and {b} overlap")
    return {
        "width": width,
        "height": height,
        "body": body,
        "controls": [controls[i] for i in ids],
    }


def read_label(where, control, attributes, text):
    for key in attributes:
        if key not in LABEL_ATTRIBUTES:
            fail(where, f"the label has {key}")
    if control["label"] is not None:
        fail(where, "two labels")
    if attributes.get("class") != "label":
        fail(where, "the text is class=\"label\"")
    if attributes.get("text-anchor") != "middle" or attributes.get("dominant-baseline") != "central":
        fail(where, "a label is centred: text-anchor=\"middle\" dominant-baseline=\"central\"")
    if role(where, attributes.get("fill", "")) != "Label":
        fail(where, "a label is filled in the label role")
    text = ENTITY.sub(lambda match: entity(where, match.group(1), match.group(2)), text)
    if not text.strip():
        fail(where, "an empty label")
    control["label"] = {
        "text": text,
        "x": number(where, attributes.get("x", "")),
        "y": number(where, attributes.get("y", "")),
        "size": number(where, attributes.get("font-size", "")),
        "opacity": number(where, attributes.get("opacity", "1")),
    }


def finish_control(where, control):
    if control["hit"] is None:
        fail(where, f"{control['id']} has no hit shape")
    if control["label"] is None:
        fail(where, f"{control['id']} has no label")


# MARK: Writing art.rs


def f32(value):
    text = repr(round(value, 3))
    if "e" in text or "E" in text:
        text = f"{value:.3f}"
    if "." not in text:
        text += ".0"
    return text


def rust_string(text):
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def path_data(segments):
    """The path data as the core keeps it: one space between each command
    and number, so the apps and the core read the same text."""
    parts = []
    for segment in segments:
        parts.append(segment[0])
        parts.extend(f32(v).removesuffix(".0") for v in segment[1:])
    return " ".join(parts)


def geometry_rust(geometry):
    kind = geometry[0]
    if kind == "path":
        return f"G::Path({rust_string(path_data(geometry[1]))})"
    if kind == "circle":
        return "G::Circle({}, {}, {})".format(*[f32(v) for v in geometry[1:]])
    if kind == "ellipse":
        return "G::Ellipse({}, {}, {}, {})".format(*[f32(v) for v in geometry[1:]])
    return "G::Rect({}, {}, {}, {}, {})".format(*[f32(v) for v in geometry[1:]])


def option_role(value):
    return f"Some(R::{value})" if value else "None"


def art_rust(shape):
    dash = "&[" + ", ".join(f32(v) for v in shape["dash"]) + "]"
    tag = f"Some(T::{shape['tag']})" if shape["tag"] else "None"
    owner = f"Some({rust_string(shape['control'])})" if shape["control"] else "None"
    return (
        f"A {{ g: {geometry_rust(shape['geometry'])}, fill: {option_role(shape['fill'])}, "
        f"stroke: {option_role(shape['stroke'])}, width: {f32(shape['stroke_width'])}, "
        f"opacity: [{f32(shape['opacity'])}, {f32(shape['fill_opacity'])}, {f32(shape['stroke_opacity'])}], "
        f"dash: {dash}, round: [{str(shape['round_caps']).lower()}, {str(shape['round_joins']).lower()}], "
        f"tag: {tag}, control: {owner} }}"
    )


def picture_rust(const, picture):
    lines = [f"pub(super) const {const}: Table = Table {{"]
    lines.append(f"    width: {f32(picture['width'])},")
    lines.append(f"    height: {f32(picture['height'])},")
    lines.append("    body: &[")
    for shape in picture["body"]:
        lines.append(f"        {art_rust(shape)},")
    lines.append("    ],")
    lines.append("    controls: &[")
    for control in picture["controls"]:
        label = control["label"]
        lines.append("        C {")
        lines.append(f"            id: {rust_string(control['id'])},")
        lines.append(f"            hit: {art_rust(control['hit'])},")
        if control["details"]:
            lines.append("            details: &[")
            for detail in control["details"]:
                lines.append(f"                {art_rust(detail)},")
            lines.append("            ],")
        else:
            lines.append("            details: &[],")
        lines.append(
            f"            label: L {{ text: {rust_string(label['text'])}, x: {f32(label['x'])}, "
            f"y: {f32(label['y'])}, size: {f32(label['size'])}, opacity: {f32(label['opacity'])} }},"
        )
        lines.append("        },")
    lines.append("    ],")
    lines.append("};")
    return "\n".join(lines)


def digest(path):
    with open(path, "rb") as f:
        data = f.read().replace(b"\r", b"")
    return hashlib.sha256(data).hexdigest()


HASH_LINE = "pub(super) const GENERATED_SHA256: &str = "


def generate():
    sources = [(name, os.path.join(ASSETS, name)) for _, name, _, _ in PICTURES]
    sources.append(("gen-pictures.py", SCRIPT))
    parts = [
        "// @generated by scripts/gen-pictures.py from assets/pictures/*.svg.",
        "// Do not edit: change the SVGs (or the generator) and run",
        "// `python3 scripts/gen-pictures.py`. DESIGN v2.73; the core's tests",
        "// check these hashes, so a stale or hand-edited file fails `cargo test`.",
        "",
        "use super::table::{Art as A, Control as C, Geometry as G, Label as L, Table};",
        "use super::{PictureRole as R, PictureTag as T};",
        "",
        "/// SHA-256 of each source (carriage returns removed), as written.",
        "#[cfg(test)]",
        f"pub(super) const SOURCE_SHA256: [(&str, &str); {len(sources)}] = [",
    ]
    for name, path in sources:
        parts.append(f"    ({rust_string(name)}, {rust_string(digest(path))}),")
    parts.append("];")
    parts.append("")
    parts.append("/// SHA-256 of this file without this line (carriage returns removed).")
    parts.append("#[cfg(test)]")
    parts.append(HASH_LINE + '"";')
    for profile, file_name, table, const in PICTURES:
        picture = read_picture(profile, file_name, control_ids(table))
        parts.append("")
        parts.append(f"/// The {profile} picture, from assets/pictures/{file_name}.")
        parts.append(picture_rust(const, picture))
    text = "\n".join(parts) + "\n"
    without = "".join(line for line in text.splitlines(keepends=True) if not line.startswith(HASH_LINE))
    own = hashlib.sha256(without.encode("utf-8")).hexdigest()
    return text.replace(HASH_LINE + '"";', HASH_LINE + rust_string(own) + ";")


def main(argv):
    check = "--check" in argv[1:]
    try:
        text = generate()
    except ArtError as error:
        print(f"gen-pictures: {error}", file=sys.stderr)
        return 1
    if check:
        try:
            with open(OUTPUT, encoding="utf-8") as f:
                current = f.read().replace("\r", "")
        except FileNotFoundError:
            current = ""
        if current != text:
            print("gen-pictures: art.rs is out of date; run python3 scripts/gen-pictures.py",
                  file=sys.stderr)
            return 1
        print("gen-pictures: art.rs is up to date")
        return 0
    os.makedirs(os.path.dirname(OUTPUT), exist_ok=True)
    with open(OUTPUT, "w", encoding="utf-8", newline="\n") as f:
        f.write(text)
    print(f"gen-pictures: wrote {os.path.relpath(OUTPUT, ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
