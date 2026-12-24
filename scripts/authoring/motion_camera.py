"""Deterministic thin-lens camera authoring for Producer Motion.

Points are in world units, positive Y down and Z forward. The camera path,
its look-at target and a focus distance in world units use the same local
frame clock. The output is ordinary inspector-editable layer data.
"""
from math import sqrt, hypot, atan2, sin, cos, tan, radians, degrees, isfinite

def _dot(a,b):
    return sum(i*j for i,j in zip(a,b))

def _unit(a):
    n=sqrt(_dot(a,a))
    if n<1e-7: raise ValueError("Camera direction is undefined")
    return tuple(x/n for x in a)

def _sub(a,b):
    return tuple(x-y for x,y in zip(a,b))

def _cross(a,b):
    x,y,z=a
    u,v,w=b
    return y*w-z*v,z*u-x*w,x*v-y*u

def path(*knots):
    """Cubic Hermite path. Pass (frame, x, y, z, ...) knots in time order."""
    if not knots or any(len(k)!=len(knots[0]) or len(k)<2 or
                        not all(map(isfinite,k)) for k in knots):
        raise ValueError("Expected finite knots of equal length")
    if any(a[0]>=b[0] for a,b in zip(knots,knots[1:])):
        raise ValueError("Knots must have increasing times")
    def sample(t):
        if t<=knots[0][0]:return knots[0][1:]
        if t>=knots[-1][0]:return knots[-1][1:]
        j=next(i for i,k in enumerate(knots) if k[0]>t)
        a,b=knots[j-1],knots[j]
        c,d=knots[max(0,j-2)],knots[min(j+1,len(knots)-1)]
        h=b[0]-a[0]
        u=(t-a[0])/h
        return tuple((1-u)**2*((1+2*u)*x+u*h*(y-pre)/(b[0]-c[0]))
                     +u**2*((3-2*u)*y-(1-u)*h*(post-x)/(d[0]-a[0]))
                     for pre,x,y,post in list(zip(c,a,b,d))[1:])
    return sample

def camera(eye, target, fov=54, roll=lambda t:0, focus=None, aperture=.25):
    """Return a camera that projects a point track to normalized image curves.

    FOV is across the short edge. Track each layer's position and radius on
    the original clock. Set aspect to the intended reference plate (w / h).
    """
    if not 1<fov<175 or aperture<0: raise ValueError("Invalid lens")
    focal=.5/tan(radians(fov*.5))
    def bake(point,radius,frames,aspect=16/9):
        if radius<=0 or aspect<=0: raise ValueError("Positive radius and aspect required")
        curves={k:[] for k in ('x','y','size','angle','blur')}
        for t in frames:
            pos=eye(t)
            direction=_sub(target(t),pos)
            forward=_unit(direction)
            right=_unit(_cross((0,1,0) if abs(forward[1])<.9999 else (0,0,1),forward))
            down=_cross(forward,right)
            offset=_sub(point(t),pos)
            distance=_dot(offset,forward)
            if distance<=.001: raise ValueError("Object behind near plane at frame %s"%t)
            scale=focal/distance
            a=radians(roll(t))
            x,y=_dot(offset,right),_dot(offset,down)
            zf=focus(t) if focus else sqrt(_dot(direction,direction))
            if zf<=0:raise ValueError("Positive focus distance required")
            blur=min(1,aperture*abs(distance/zf-1)/radius)
            data=(.5+(x*cos(a)+y*sin(a))*scale/max(1,aspect),
                  .5+(y*cos(a)-x*sin(a))*scale/max(1,1/aspect),
                  radius*scale,-degrees(a),blur)
            for k,v in zip(curves,data):
                lo,hi={'size':(0,4),'angle':(-3600,3600),'blur':(0,1)}.get(k,(-1,2))
                curves[k].append((t,round(max(lo,min(hi,v)),6)))
        if not curves['x']:raise ValueError("Choose camera samples")
        if any(a[0]>=b[0] for a,b in zip(curves['x'],curves['x'][1:])):
            raise ValueError("Frames must increase")
        return {k:v if any(j[1]!=v[0][1] for j in v) else v[0][1] for k,v in curves.items()}
    return bake
