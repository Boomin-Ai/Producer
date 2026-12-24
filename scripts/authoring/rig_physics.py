"""2D skeletal animation and XPBD cloth for Producer Motion authoring.

Units are chosen by the artist. Angles are radians in drawing space (+Y down).
All simulation is sampled at authoring time. Nothing executes in a saved project.
"""
from dataclasses import dataclass
from math import sin, cos, hypot, isfinite, atan2, pi
from ink_rig import correspondence, elbow


@dataclass(frozen=True)
class Transform:
    x: float = 0.
    y: float = 0.
    a: float = 0.

    def apply(self, point):
        x, y = point
        c, s = cos(self.a), sin(self.a)
        return self.x+c*x-s*y, self.y+s*x+c*y

    def inverse(self, point):
        return Transform(a=-self.a).apply((point[0]-self.x, point[1]-self.y))

    def child(self, local):
        return Transform(*self.apply((local.x, local.y)), self.a+local.a)


@dataclass(frozen=True)
class Bone:
    name: str
    parent: str
    bind: Transform
    limits: tuple = (-pi,pi)


class Skeleton:
    """Named, topologically ordered bone hierarchy with weighted bind-space deformation."""
    def __init__(self, bones):
        self.bones = {}
        for b in bones:
            if (not isinstance(b.name, str) or not b.name or b.name in self.bones
                    or (b.parent and b.parent not in self.bones)
                    or len(b.limits) != 2
                    or not all(isfinite(n) for n in (b.bind.x, b.bind.y, b.bind.a, *b.limits))
                    or not b.limits[0] <= 0 <= b.limits[1]):
                raise ValueError("invalid parent, duplicate name, or rest pose outside limits")
            self.bones[b.name] = b
        self.rest = self.pose({})

    def pose(self, offsets):
        if offsets.keys()-self.bones.keys():
            raise ValueError("unknown bone")
        result = {}
        for key, b in self.bones.items():
            p = offsets.get(key, Transform())
            if not all(isfinite(v) for v in (p.x,p.y,p.a)):
                raise ValueError("nonfinite joint")
            local = Transform(b.bind.x+p.x, b.bind.y+p.y,
                              b.bind.a+min(b.limits[1],max(b.limits[0],p.a)))
            result[key] = result.get(b.parent,Transform()).child(local)
        return result

    def reach(self, offsets, chain, target, bend=1):
        """Solve a parented two-link chain. Limits take priority over reach."""
        a,b,c = chain
        if self.bones[c].parent != b or self.bones[b].parent != a:
            raise ValueError("non-contiguous chain")
        if bend not in (-1, 1) or len(target)!=2 or not all(isfinite(v) for v in target):
            raise ValueError("invalid IK target or bend")
        offsets = dict(offsets)
        pose = self.pose(offsets)
        def xy(n):
            return pose[n].x, pose[n].y
        def length(k,j):
            return hypot(pose[j].x-pose[k].x, pose[j].y-pose[k].y)
        mid, end = elbow(xy(a),target,length(a,b),length(b,c),bend)
        for joint,child,goal in [(a,b,mid),(b,c,end)]:
            x,y = xy(joint)
            old = offsets.get(joint,Transform())
            ang = atan2(goal[1]-y,goal[0]-x)-atan2(pose[child].y-y,pose[child].x-x)
            low, high = self.bones[joint].limits
            current = min(high, max(low, old.a))
            desired = (current+ang+pi)%(2*pi)-pi
            offsets[joint]=Transform(old.x,old.y,min(high,max(low,desired)))
            pose=self.pose(offsets)
        return offsets

    def skin(self, point, weights, pose):
        if not weights or any(w<0 or not isfinite(w) for w in weights.values()) or sum(weights.values())<=0:
            raise ValueError("skin weights must be nonnegative with a positive sum")
        x = y = 0.
        for name, weight in weights.items():
            a,b = pose[name].apply(self.rest[name].inverse(point))
            x += weight*a
            y += weight*b
        return x/sum(weights.values()), y/sum(weights.values())

    def path(self, nodes, weights, pose):
        """Each anchor and its two handles use the same normalized weight map."""
        if len(nodes)!=len(weights):
            raise ValueError("one weight map per anchor")
        def sample(node,w):
            return (*self.skin(node[:2],w,pose),
                    *(None if h is None else self.skin(h,w,pose) for h in node[2:]))
        return [sample(n,w) for n,w in zip(nodes,weights)]


class Cloth:
    """Rectangular XPBD grid with stretch, diagonal shear and bending constraints.

    Verlet integration with fixed substeps, per-point forces, moving pins and
    circular collision proxies. Reconstruct from rest before sampling a shot.
    """
    def __init__(self, rows, cols, point, stretch=1e-7, shear=1e-5, bend=5e-4):
        if min(rows,cols)<2 or rows*cols>4096 or not all(isfinite(k) and k>=0 for k in (stretch,shear,bend)):
            raise ValueError("invalid fabric")
        self.rows,self.cols=rows,cols
        self.p=[tuple(point(r,c)) for r in range(rows) for c in range(cols)]
        self.old=self.p.copy()
        self.edges=[]
        for r in range(rows):
            for c in range(cols):
                for dr,dc,comp in [(0,1,stretch),(1,0,stretch),(1,1,shear),(1,-1,shear),(2,0,bend),(0,2,bend)]:
                    if r+dr>=rows or not 0<=c+dc<cols:continue
                    i,j=r*cols+c,(r+dr)*cols+c+dc
                    p,q=self.p[i],self.p[j]
                    self.edges.append((i,j,hypot(p[0]-q[0],p[1]-q[1]),comp))

    def step(self, pins, force, obstacles=(), fps=30, substeps=3, iterations=6, damping=.985):
        if min(fps,substeps,iterations)<=0 or not 0<=damping<=1 or any(i<0 or i>=len(self.p) for i in pins):
            raise ValueError("invalid solver settings")
        dt=1/(fps*substeps)
        fixed={i:self.p[i] for i in pins}
        p=self.p
        for sub in range(substeps):
            for i,(x,y) in enumerate(p):
                u,v=self.old[i]
                self.old[i]=x,y
                if i in pins:
                    s=(sub+1)/substeps
                    p[i]=tuple(a+(b-a)*s for a,b in zip(fixed[i],pins[i]))
                else:
                    ax,ay=force(i,x,y)
                    p[i]=(x+(x-u)*damping+ax*dt*dt,y+(y-v)*damping+ay*dt*dt)
            multipliers=[0.]*len(self.edges)
            for _ in range(iterations):
                for k,(i,j,rest,compliance) in enumerate(self.edges):
                    x,y=p[i];u,v=p[j]
                    dx,dy=x-u,y-v
                    dist=hypot(dx,dy)
                    w=(i not in pins)+(j not in pins)
                    if not w or dist<1e-9:continue
                    alpha=compliance/(dt*dt)
                    dl=(rest-dist-alpha*multipliers[k])/(w+alpha)
                    multipliers[k]+=dl
                    a,b=dx*dl/dist,dy*dl/dist
                    if i not in pins:p[i]=x+a,y+b
                    if j not in pins:p[j]=u-a,v-b
                for cx,cy,r in obstacles:
                    for i,(x,y) in enumerate(p):
                        if i in pins:continue
                        dx,dy=x-cx,y-cy
                        d=hypot(dx,dy)
                        if d<r:p[i]=(cx+dx*r/d,cy+dy*r/d) if d else (cx+r,cy)
        return self.p.copy()


def spans(samples, tolerance=.7, max_frames=12):
    """Subdivide animated contours until each linear pose pair meets its error bound."""
    if not isfinite(tolerance) or tolerance<0 or max_frames<2 or not samples or not samples[0]:
        raise ValueError("invalid sampling bounds")
    def flat(frame):
        for path in frame:
            for p in path:
                yield from p[:2]
                for handle in p[2:]:
                    yield from (handle if handle is not None else p[:2])
    def topology(frame):
        return [[tuple(h is not None for h in p[2:]) for p in path] for path in frame]
    topology0 = topology(samples[0])
    if any(topology(frame)!=topology0 for frame in samples[1:]):
        raise ValueError("inconsistent topology")
    coords=[tuple(flat(f)) for f in samples]
    if any(not isfinite(v) for row in coords for v in row):
        raise ValueError("invalid path coordinates")
    first=0
    while first<len(samples):
        last=min(len(samples)-1,first+max_frames-1)
        while last>first+1:
            peak=max(abs(x+(z-x)*(i-first)/(last-first)-y)
                     for i in range(first+1,last)
                     for x,y,z in zip(coords[first],coords[i],coords[last]))
            if peak<=tolerance:break
            last-=1
        yield first,last+1,[correspondence(a,b) for a,b in zip(samples[first],samples[last])]
        first=last+1
