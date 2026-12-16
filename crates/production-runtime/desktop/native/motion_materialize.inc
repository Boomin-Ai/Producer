static BOOL materialize(MCFrame frame, uint32_t seed, float seconds,
                        const float *layers, MCLayer *params) {
    if (!layers || !frame.width || !frame.height || !frame.count ||
        frame.count>16 || frame.width>8192 || frame.height>8192 ||
        !isfinite(seconds) || fabsf(seconds)>1e7f) return NO;
    float side = (float)MIN(frame.width, frame.height);
    for (uint32_t i=0; i<frame.count; ++i) {
        MCLayer *p = &params[i];
        const float *v = layers+i*16;
        for (unsigned j=0; j<16; j++) if (!isfinite(v[j]) || fabsf(v[j])>1e6f) return NO;
        if (v[0]<0.f || v[0]>11.f || v[0]!=floorf(v[0]) || v[15]<0.f ||
            fabsf(v[1])>4.f || fabsf(v[2])>4.f || fabsf(v[7])>10.f) return NO;
        p->kind = (uint)v[0];
        p->x = v[1] * frame.width;
        p->y = v[2] * frame.height;
        p->size = v[3]>0.f ? fmaxf(v[3],.25f / side) : 0.f;
        p->opacity = sat(v[5]);
        p->width = sat(v[6]);
        // Preserve zero exactly so static backgrounds have stable cache keys.
        p->stationary = v[7]==0.f;
        p->time = v[7]==0.f ? 0.f : seconds * v[7];
        p->detail = sat(v[8]);
        p->color = clampRgb(V3(v[9],v[10],v[11]));
        p->accent = clampRgb(V3(v[12],v[13],v[14]));
        p->seed = seed + (uint32_t)v[15]*0x7f4a7c15u;
        p->unit = 1.f / side;
        p->angle = v[4] * .01745329252f;
        if (p->kind==4) p->angle += fmodf(p->time,1.f)*6.283185307f;
        p->c = cosf(p->angle);
        p->s = sinf(p->angle);
    }
    return YES;
}

static const MCLayer *visibleMotion(MCFrame *frame, const MCLayer *params) {
    // Materialize all authored layer IDs before culling covered layers.
    for(uint i=frame->count-1;i>0;--i) {
        if(params[i].kind<=1 && params[i].opacity==1.f && params[i].size>0.f) {
            frame->count-=i;
            return params+i;
        }
    }
    return params;
}
