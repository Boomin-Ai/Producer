"""Turn data-only rig descriptions into paired, editable Producer Motion paths."""
import json
import math
import sys

from rig_physics import Bone, Cloth, Skeleton, Transform, spans


def track(keys, width, duration):
    """Linear channels keyed at local frames, holding outside the keyed range."""
    previous = -1
    if not keys:
        raise ValueError("empty track")
    for frame, *values in keys:
        if (type(frame) is not int or not previous < frame < duration
                or len(values) != width or not all(math.isfinite(v) for v in values)):
            raise ValueError("expected ordered, finite keys within this shot")
        previous = frame
    index = 0
    for frame in range(duration):
        while index+1 < len(keys) and keys[index+1][0] <= frame:
            index += 1
        a, b = keys[index], keys[min(index+1, len(keys)-1)]
        t = max(0, frame-a[0]) / max(1, b[0]-a[0])
        yield tuple(x+(y-x)*t for x,y in zip(a[1:], b[1:]))


def bake(spec):
    if spec['version'] != 'producer.rig/1':
        raise ValueError('unknown rig version')
    count, fps = spec['frames'], spec['fps']
    if (type(count) is not int or not 1 <= count <= 1800 or type(fps) is not int
            or not 1 <= fps <= 120 or not 1 <= len(spec['bones']) <= 128):
        raise ValueError('invalid frame count, fps or skeleton size')
    rig = Skeleton([Bone(b['id'], b.get('parent', ''), Transform(*b['bind']),
                         b.get('limits', (-math.pi, math.pi))) for b in spec['bones']])
    offsets = {b['id']:track(b['keys'], 3, count) for b in spec['bones'] if 'keys' in b}
    goals = [(g,track(g['keys'], 2, count)) for g in spec.get('ik', [])]
    layers = spec['layers']
    if not 1 <= len(layers) <= 16 or len(goals) > 32:
        raise ValueError('use 1–16 drawing layers and at most 32 IK goals')
    cloths = {}
    for i, layer in enumerate(layers):
        if 'cloth' in layer:
            c = layer['cloth']
            rows, cols = c['grid']
            if not (2 <= rows <= 16 and 2 <= cols <= 8):
                raise ValueError('fabric requires 2–16 rows and 2–8 columns')
            anchor = rig.rest[c['bone']]
            x,y = c['at']
            dx,dy = c['spacing']
            cloths[i] = Cloth(rows, cols, lambda r,j: anchor.apply((x+r*dx,y+j*dy)),
                              **c.get('compliance', {}))
        elif not 3 <= len(layer['nodes']) <= 32:
            raise ValueError('expected 3–32 anchors per contour')
    frames = []
    for k in range(count):
        delta = {name:Transform(*next(keys)) for name,keys in offsets.items()}
        for goal,keys in goals:
            delta = rig.reach(delta, goal['chain'], next(keys), goal.get('bend',1))
        pose = rig.pose(delta)
        frame = []
        for i, layer in enumerate(layers):
            if i not in cloths:
                frame.append(rig.path(layer['nodes'], layer['weights'], pose))
                continue
            c = layer['cloth']
            fabric = cloths[i]
            rows,cols = fabric.rows,fabric.cols
            x,y = c['at']
            pins = {j:pose[c['bone']].apply((x,y+j*c['spacing'][1])) for j in range(cols)}
            circles = [(*pose[name].apply((u,v)), radius)
                       for name,u,v,radius in c.get('collisions', [])]
            wx,wy = c.get('wind', (0,0))
            gust, hz = c.get('gust', (0,0))
            def force(index, _x, _y):
                return wx, wy+c.get('gravity',980)+gust*math.sin(math.tau*hz*k/fps-index//cols*.4)
            verts = fabric.step(pins, force, circles, fps=fps)
            frame.append(verts[::cols]+verts[cols-1::cols][::-1])
        frames.append(frame)

    cues = []
    for start, stop, paths in spans(frames, spec.get('tolerance',.7)):
        art = []
        for layer, path in zip(layers, paths):
            style = {s:layer[s] for s in ('color','accent','brush','width','strokeOnly') if s in layer}
            entry = dict(id=layer['id'], kind='path', x=.5, y=.5, size=1, width=0, detail=0)
            entry.update(style)
            entry.update(path)
            if stop-start > 1:
                entry['keyframes'] = [dict(offset=0,detail=0),dict(offset=1,detail=1)]
            art.append(entry)
        cues.append(dict(id=f"{spec['id']}-{start}", start=spec.get('start',0)+start,
                         duration=stop-start, composition=dict(layers=art)))
    return cues


if __name__ == '__main__':
    try:
        json.dump(bake(json.load(sys.stdin)), sys.stdout, allow_nan=False)
    except (KeyError, TypeError, ValueError, IndexError, OverflowError) as error:
        sys.exit('Invalid rig: '+str(error))
