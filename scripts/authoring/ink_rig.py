"""Deterministic drawing helpers. Emit data for Producer's native Motion paths.
Coordinates can be in any uniform design units. Convert to short-side units
at the boundary with correspondence(). No scripts run in a studio document.
"""
from math import atan2, cos, sin, hypot, isfinite


def elbow(shoulder, target, upper, lower, bend=1):
    """Two-link IK. Return elbow and wrist, clamping unreachable targets."""
    if min(upper, lower) <= 0:
        raise ValueError("positive bone lengths required")
    x, y = shoulder
    dx, dy = target[0]-x, target[1]-y
    a = atan2(dy, dx)
    d = max(abs(upper-lower), min(upper+lower, hypot(dx, dy)))
    u = (upper**2-lower**2+d*d)/(2*d) if d else 0
    v = (1 if bend >= 0 else -1) * max(0, upper**2-u*u)**.5
    c, s = cos(a), sin(a)
    return (x+c*u-s*v, y+s*u+c*v), (x+c*d, y+s*d)


def follow(points, stiffness=.18, damping=.79):
    """Bake a damped follower over a fixed frame sequence for seek-safe playback."""
    if not 0 < stiffness <= 1 or not 0 <= damping < 1:
        raise ValueError("unstable spring")
    it = iter(points)
    x, y = next(it)
    yield x, y
    vx = vy = 0
    for tx, ty in it:
        vx = damping*vx + (tx-x)*stiffness
        vy = damping*vy + (ty-y)*stiffness
        x, y = x+vx, y+vy
        yield x, y


def nib(a, b, c, d, width):
    """Cubic tapered stroke with a split curvature and pointed tip."""
    def offset(p, q, w):
        x, y = q[0]-p[0], q[1]-p[1]
        f = w / max(1e-8, hypot(x, y))
        return -y*f, x*f
    def add(p, v, k):
        return p[0]+k*v[0], p[1]+k*v[1]
    u, v = offset(a, c, width), offset(b, d, width*.38)
    def half(a,b):
        return ((a[0]+b[0])*.5,(a[1]+b[1])*.5)
    p,q = add(b, u, -1),add(c, v, -1)
    l,r = half(half(a,p),half(p,q)),half(half(p,q),half(q,d))
    return [(*a,half(a,p),add(b,u,1)), (*d,add(c,v,1),half(q,d)),
            (*half(l,r),r,l)]


def correspondence(base, target=None, *, scale=.001, transform=lambda x,y:(x,y)):
    """Serialize paired cubic anchors without resampling or changing winding."""
    def pt(xy):
        x,y = transform(*xy)
        if not all(isfinite(z) and abs(z*scale) <= 4 for z in [x,y]):
            raise ValueError("path outside Motion range")
        return [round(x*scale, 7), round(y*scale, 7)]
    def node(p):
        x, y = pt(p[:2])
        result = dict(x=x, y=y)
        for k, h in zip(["incoming","outgoing"], p[2:]):
            if h is not None:
                result[k] = pt(h)
        return result
    if not 3 <= len(base) <= 32 or (target is not None and len(target) != len(base)):
        raise ValueError("supply 3 to 32 matching anchors")
    out = dict(nodes=[node(p) for p in base])
    if target is not None:
        out["pose"] = [node(p) for p in target]
    return out
