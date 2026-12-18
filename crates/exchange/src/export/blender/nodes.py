# Builds a .blend from the Sky Toybox export next to this script: camera, lights, sky and
# every render style of the app as node groups. Run it from Blender's Scripting tab (Run Script)
# or: blender --background --python <this file>
#
# Everything the styles need lives in nodes and drivers, so the saved file works with "Auto Run
# Python Scripts" off. Scene > Custom Properties > toybox_style picks the style; drivers pass it to
#   "Toybox Style"             the surfaces (one group per style inside)
#   "Toybox Style Compositor"  the picture (outlines, paper, dots, glow; one group per style)
#   "Brush Strokes"     the ribbons of paint of Van Gogh (geometry nodes)
# When the export was asked for one style only, the file holds just that style: no property, no
# switch, one group each for the surfaces and the picture.
# The app's shaders write the colours the screen shows, so the groups work in those values and
# only turn them into Blender's linear light at the very end.
import base64
import math
import os
import sys
from types import SimpleNamespace

import bpy
from mathutils import Vector

# The app joins the files of this folder, in the order of `SCRIPT` in blender.rs, and puts the scene
# in front of them as `SKY`.

HERE = os.path.dirname(os.path.abspath(__file__)) if '__file__' in globals() else ''
GLB = os.path.join(HERE, SKY['glb_name'])
if not os.path.isfile(GLB):
    GLB = SKY['glb_path']
ARGS = sys.argv[sys.argv.index('--') + 1:] if '--' in sys.argv else []
OUT = ARGS[0] if ARGS else os.path.join(HERE or os.path.dirname(GLB), SKY['blend_name'])

STYLE_ID = SKY['style']
STYLES = SKY['styles']                  # [id, name, label, description]; just the chosen one when SINGLE
SINGLE = bool(SKY.get('single_style')) and len(STYLES) == 1
PLAIN = len(STYLES)                     # one more entry: Blender's own materials and lights
CHOSEN = STYLES[0][1] if SINGLE else None
# Van Gogh's ribbons of paint are only built when that style can be shown.
STROKES = not SINGLE or CHOSEN == 'VanGogh'
ENV = SKY['background'] == 'environment'
LEVEL = SKY['level']
REALM = SKY.get('realm')                # the light and air of a loaded realm
REALM_SKY = bool(REALM) and SKY['background'] != 'transparent'
UNITS = 8.0                             # app units in a metre of the export
STYLED = bpy.app.version >= (5, 0, 0)   # node switches in materials and the compositor

# Node maths.
#
# `V` is a socket (or a constant) with the operators of the app's shader language, so a style
# reads like its shader and turns into Math and Vector Math nodes.


class V:
    __slots__ = ('sock', 'const', 'n')

    def __init__(self, sock=None, n=1, const=None):
        self.sock, self.n, self.const = sock, n, const

    def key(self):
        if self.sock is None:
            return ('c', self.const)
        return ('s', self.sock.node.name, self.sock.is_output, self.sock.identifier)

    def __add__(self, o): return op('add', self, o)
    def __radd__(self, o): return op('add', o, self)
    def __sub__(self, o): return op('sub', self, o)
    def __rsub__(self, o): return op('sub', o, self)
    def __mul__(self, o): return op('mul', self, o)
    def __rmul__(self, o): return op('mul', o, self)
    def __truediv__(self, o): return op('div', self, o)
    def __rtruediv__(self, o): return op('div', o, self)
    def __neg__(self): return op('mul', self, -1.0)

    def _part(self, i):
        if self.n == 1:
            return self
        if self.sock is None:
            return V(const=self.const[i])
        return V(node('ShaderNodeSeparateXYZ', {0: self}).outputs[i])

    x = r = property(lambda self: self._part(0))
    y = g = property(lambda self: self._part(1))
    z = b = property(lambda self: self._part(2))


def val(x):
    if isinstance(x, V):
        return x
    if isinstance(x, (int, float)):
        return V(const=float(x))
    if isinstance(x, (tuple, list)):
        return V(n=3, const=tuple(float(c) for c in x))
    return V(x, 1 if x.type in ('VALUE', 'INT', 'BOOLEAN') else 3)


CUR = None      # the group being built


def put(sock, v):
    v = val(v)
    if v.sock is not None:
        CUR.tree.links.new(v.sock, sock)
    elif sock.type in ('VALUE', 'INT', 'BOOLEAN'):
        c = v.const if v.n == 1 else v.const[0]
        sock.default_value = int(round(c)) if sock.type == 'INT' else (c > 0.5 if sock.type == 'BOOLEAN' else c)
    elif sock.type == 'MENU':
        sock.default_value = v
    else:
        c = (v.const,) * 3 if v.n == 1 else v.const
        sock.default_value = (*c, 1.0) if sock.type == 'RGBA' else c


def node(kind, inputs=None, **props):
    """A node of the current group; asking for the same one again gives the same node."""
    inputs = {k: val(v) if not isinstance(v, str) else v for k, v in (inputs or {}).items()}
    key = (kind, tuple((k, v if isinstance(v, str) else v.key()) for k, v in inputs.items()),
           tuple(sorted((k, str(v)) for k, v in props.items())))
    if key in CUR.cache:
        return CUR.cache[key]
    nd = CUR.tree.nodes.new(kind)
    for k, v in props.items():
        setattr(nd, k, v)
    for k, v in inputs.items():
        if isinstance(v, str):
            nd.inputs[k].default_value = v
        else:
            put(nd.inputs[k], v)
    CUR.cache[key] = nd
    return nd


MATH = {'add': 'ADD', 'sub': 'SUBTRACT', 'mul': 'MULTIPLY', 'div': 'DIVIDE', 'min': 'MINIMUM', 'max': 'MAXIMUM',
        'pow': 'POWER', 'floor': 'FLOOR', 'fract': 'FRACT', 'abs': 'ABSOLUTE', 'sin': 'SINE', 'cos': 'COSINE',
        'sqrt': 'SQRT', 'exp': 'EXPONENT', 'atan2': 'ARCTAN2', 'less': 'LESS_THAN', 'greater': 'GREATER_THAN'}
VMATH = dict(MATH, fract='FRACTION')
FOLD = {'add': lambda a, b: a + b, 'sub': lambda a, b: a - b, 'mul': lambda a, b: a * b, 'div': lambda a, b: a / b if b else 0.0,
        'min': min, 'max': max, 'pow': lambda a, b: a ** b, 'floor': math.floor, 'abs': abs, 'sin': math.sin, 'cos': math.cos,
        'fract': lambda a: a - math.floor(a)}


def op(name, *args):
    args = [val(a) for a in args]
    n = max(a.n for a in args)
    if all(a.sock is None for a in args) and name in FOLD:
        if n == 1:
            return V(const=float(FOLD[name](*(a.const for a in args))))
        parts = [a.const if a.n == 3 else (a.const,) * 3 for a in args]
        return V(n=3, const=tuple(float(FOLD[name](*p)) for p in zip(*parts)))
    # Steps that change nothing.
    if len(args) == 2:
        a, b = args
        if name in ('mul', 'div') and b.const == 1.0 or name in ('add', 'sub') and b.const == 0.0:
            return a
        if name == 'mul' and a.const == 1.0 or name == 'add' and a.const == 0.0:
            return b
    if n == 1:
        nd = node('ShaderNodeMath', dict(enumerate(args)), operation=MATH[name])
    else:
        nd = node('ShaderNodeVectorMath', dict(enumerate(args)), operation=VMATH[name])
    return V(nd.outputs[0], n)


def vmin(a, b): return op('min', a, b)
def vmax(a, b): return op('max', a, b)
def power(a, b): return op('pow', a, b)
def floor(a): return op('floor', a)
def fract(a): return op('fract', a)
def vabs(a): return op('abs', a)
def sin(a): return op('sin', a)
def cos(a): return op('cos', a)
def sqrt(a): return op('sqrt', a)
def exp(a): return op('exp', a)
def rounded(a): return floor(val(a) + 0.5)


def vec3(a, b=None, c=None):
    if b is None:
        a = val(a)
        return a if a.n == 3 else vec3(a, a, a)
    a, b, c = val(a), val(b), val(c)
    if a.sock is None and b.sock is None and c.sock is None:
        return V(n=3, const=(a.const, b.const, c.const))
    return V(node('ShaderNodeCombineXYZ', {0: a, 1: b, 2: c}).outputs[0], 3)


def vec2(a, b):
    return vec3(a, b, 0.0)


def clamp(x, lo=0.0, hi=1.0):
    return vmin(vmax(x, lo), hi)


def step(edge, x):
    return 1.0 - op('less', x, edge)


def mix(a, b, t):
    a, b, t = val(a), val(b), val(t)
    if t.n == 3 or (a.sock is None and b.sock is None and t.sock is None):
        return a + (b - a) * t
    n = max(a.n, b.n)
    if n == 1:
        return V(node('ShaderNodeMix', {0: t, 2: a, 3: b}, data_type='FLOAT', clamp_factor=False).outputs[0])
    return V(node('ShaderNodeMix', {0: t, 4: a, 5: b}, data_type='VECTOR', clamp_factor=False).outputs[1], 3)


def smoothstep(lo, hi, x):
    if isinstance(lo, (int, float)) and lo == hi:
        return step(lo, x)
    return V(node('ShaderNodeMapRange', {0: x, 1: lo, 2: hi, 3: 0.0, 4: 1.0}, interpolation_type='SMOOTHSTEP').outputs[0])


def dot(a, b): return V(node('ShaderNodeVectorMath', {0: a, 1: b}, operation='DOT_PRODUCT').outputs[1])
def length(a): return V(node('ShaderNodeVectorMath', {0: a}, operation='LENGTH').outputs[1])
def normalize(a): return V(node('ShaderNodeVectorMath', {0: a}, operation='NORMALIZE').outputs[0], 3)
def cross(a, b): return V(node('ShaderNodeVectorMath', {0: a, 1: b}, operation='CROSS_PRODUCT').outputs[0], 3)
def reflect(a, n): return V(node('ShaderNodeVectorMath', {0: a, 1: n}, operation='REFLECT').outputs[0], 3)


LUM = (0.299, 0.587, 0.114)


def luma(c): return dot(c, LUM)


def to_linear(c):
    """The linear light that shows as display value `c`."""
    c = clamp(c)
    return mix3(c / 12.92, power((c + 0.055) / 1.055, 2.4), op('greater', c.x, 0.04045), op('greater', c.y, 0.04045),
                op('greater', c.z, 0.04045))


def mix3(a, b, x, y, z):
    return a + (b - a) * vec3(x, y, z)


def white(p):
    """Random 0..1 for the whole-number cell `p`: one number and three."""
    nd = node('ShaderNodeTexWhiteNoise', {'Vector': p}, noise_dimensions='3D')
    return V(nd.outputs['Value']), V(nd.outputs['Color'], 3)


SOCKETS = {'f': 'NodeSocketFloat', 'i': 'NodeSocketInt', 'v': 'NodeSocketVector', 'c': 'NodeSocketColor',
           's': 'NodeSocketShader', 'g': 'NodeSocketGeometry', 'b': 'NodeSocketBool'}
GROUP_NODE = {'ShaderNodeTree': 'ShaderNodeGroup', 'CompositorNodeTree': 'CompositorNodeGroup',
              'GeometryNodeTree': 'GeometryNodeGroup'}


class Group:
    """Builds a node group: `with Group(kind, name, inputs, outputs) as g`."""

    def __init__(self, kind, name, inputs, outputs, about=''):
        self.tree = bpy.data.node_groups.new(name, kind)
        self.tree.use_fake_user = True
        self.tree.description = about
        self.cache = {}
        for n, t, *default in inputs:
            s = self.tree.interface.new_socket(n, in_out='INPUT', socket_type=SOCKETS[t])
            if default:
                s.default_value = (*default[0], 1.0) if t == 'c' else default[0]
        for n, t in outputs:
            self.tree.interface.new_socket(n, in_out='OUTPUT', socket_type=SOCKETS[t])
        self.source = self.tree.nodes.new('NodeGroupInput')
        self.sink = self.tree.nodes.new('NodeGroupOutput')

    def __enter__(self):
        global CUR
        self.outer, CUR = CUR, self
        return self

    def __exit__(self, *exc):
        global CUR
        if exc[0] is None:
            tidy(self.tree)
        CUR = self.outer

    def __getitem__(self, name):
        return val(self.source.outputs[name])

    def __setitem__(self, name, v):
        put(self.sink.inputs[name], v)


class Wiring:
    """Adds nodes to a tree that exists already (a material, the world)."""

    def __init__(self, tree):
        self.tree, self.cache = tree, {}

    def __enter__(self):
        global CUR
        self.outer, CUR = CUR, self
        return self

    def __exit__(self, *exc):
        global CUR
        CUR = self.outer


def use(group, **inputs):
    """Puts `group` in the current one; `_` in a keyword stands for a space."""
    tree = group.tree
    inputs = {k.replace('_', ' '): v for k, v in inputs.items()}
    nd = node(GROUP_NODE[tree.bl_idname], {}, node_tree=tree, name=tree.name + str(len(CUR.cache)))
    nd.label = tree.name
    for k, v in inputs.items():
        put(nd.inputs[k], v)
    return nd


def outs(nd):
    return SimpleNamespace(**{s.name.replace(' ', '_').lower(): val(s) for s in nd.outputs if s.enabled})


def tidy(tree):
    """Drops nodes nothing uses and lays the rest out in columns, left to right."""
    sources = {}
    for l in tree.links:
        sources.setdefault(l.to_node.name, set()).add(l.from_node.name)
    depth = {}
    ends = [n.name for n in tree.nodes if n.bl_idname in ('NodeGroupOutput', 'ShaderNodeOutputMaterial', 'ShaderNodeOutputWorld',
                                                              'ShaderNodeOutputAOV')]
    front = [(n, 0) for n in ends]
    while front:
        later = {}
        for n, d in front:
            if depth.get(n, -1) < d:
                depth[n] = d
                for s in sources.get(n, ()):
                    later[s] = max(later.get(s, 0), d + 1)
        front = list(later.items())
    rows = {}
    for n in list(tree.nodes):
        if n.name not in depth:
            if n.bl_idname != 'NodeGroupInput':
                tree.nodes.remove(n)
            continue
        d = depth[n.name]
        n.location = (-220.0 * d, -190.0 * rows.get(d, 0))
        rows[d] = rows.get(d, 0) + 1
    for n in tree.nodes:
        n.select = False


def driven(owner, path, index, expr, **targets):
    """Drives a value with plain sums and products of properties, which need no Python."""
    fc = owner.driver_add(path, index) if index is not None else owner.driver_add(path)
    d = fc.driver
    d.type = 'SCRIPTED'
    for name, (kind, ident, data_path) in targets.items():
        v = d.variables.new()
        v.name = name
        v.type = 'SINGLE_PROP'
        v.targets[0].id_type = kind
        v.targets[0].id = ident
        v.targets[0].data_path = data_path
    d.expression = expr
    return fc


def style_index():
    """The chosen style's number, as a node of the current group."""
    nd = CUR.tree.nodes.new('ShaderNodeValue')
    nd.name = nd.label = 'Chosen Style'
    nd.outputs[0].default_value = STYLE_ID
    driven(nd.outputs[0], 'default_value', None, 'style', style=('SCENE', bpy.context.scene, '["toybox_style"]'))
    return V(nd.outputs[0])


def pick(index, branches):
    """The colour of branch number `index`."""
    nd = CUR.tree.nodes.new('GeometryNodeIndexSwitch')
    nd.data_type = 'RGBA'
    while len(nd.index_switch_items) < len(branches):
        nd.index_switch_items.new()
    put(nd.inputs[0], index)
    for i, b in enumerate(branches):
        put(nd.inputs[1 + i], b)
    return V(nd.outputs[0], 3)
