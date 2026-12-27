// Compile connected components only for static indexed clips. Reduce distant
// detail by omitting entire islands, never individual triangles of a surface.
static unsigned meshRoot(unsigned *parent,unsigned i){
    while(parent[i]!=i){parent[i]=parent[parent[i]];i=parent[i];}
    return i;
}
static id<MTLBuffer> meshCoarse(id<MTLDevice> device,id<MTLBuffer> clip,float *diameter){
    const uint32_t *header=clip.contents,*indices=header+4;
    unsigned n=header[0],count=header[1];
    if(header[2]!=1||count<1500||count%3)return nil;
    const int16_t *v=(const int16_t *)(indices+count+n);
    unsigned *parent=malloc(n*sizeof(unsigned));
    simd_float3 *bounds=calloc(n*2,sizeof(simd_float3));
    if(!parent||!bounds){free(parent);free(bounds);return nil;}
    for(unsigned i=0;i<n;i++){
        parent[i]=i;
        bounds[i*2]=(simd_float3){INFINITY,INFINITY,INFINITY};
        bounds[i*2+1]=-bounds[i*2];
    }
    for(unsigned k=0;k<count;k+=3){
        unsigned a=indices[k],b=indices[k+1],c=indices[k+2];
        if(a>=n||b>=n||c>=n){free(parent);free(bounds);return nil;}
        unsigned root=meshRoot(parent,a);
        parent[meshRoot(parent,b)]=root;parent[meshRoot(parent,c)]=root;
    }
    for(unsigned i=0;i<n;i++){
        unsigned b=meshRoot(parent,i)*2;
        simd_float3 p={v[i*8],v[i*8+1],v[i*8+2]};
        bounds[b]=simd_min(bounds[b],p);bounds[b+1]=simd_max(bounds[b+1],p);
    }
    NSMutableData *reduced=[NSMutableData dataWithCapacity:count*4];
    float limit=0;
    for(unsigned k=0;k<count;k+=3){
        unsigned b=meshRoot(parent,indices[k])*2;
        float size=simd_length(bounds[b+1]-bounds[b])/8192.f;
        if(size<.034f)limit=fmaxf(limit,size);
        else [reduced appendBytes:indices+k length:12];
    }
    free(parent);free(bounds);
    if(!reduced.length||reduced.length>=count*4*.95)return nil;
    *diameter=limit;
    return [device newBufferWithBytes:reduced.bytes length:reduced.length options:MTLResourceStorageModeShared];
}

// A convex opaque panel can occlude a sphere only if every edge plane
// contains the sphere. Near-clipped, tilted and video panels are excluded.
static BOOL hiddenByPanel(NRShot shot,simd_float3 center,float radius,const NRInstance *p){
    if(p->detail.z!=2 || p->detail.w>=0 || simd_any(p->rotation.xyz!=0))return NO;
    simd_float3 a=p->position.xyz-shot.eye.xyz,b=center-shot.eye.xyz;
    float z=fabsf(a.z),depth=copysignf(1,a.z)*b.z;
    if(z<=shot.projection.z||depth-radius<=z)return NO;
    float near=simd_dot(a,shot.forward.xyz)-simd_dot(simd_abs(shot.forward.xy),p->size.xy);
    if(near<=shot.projection.z)return NO;
    for(int i=0;i<2;i++){
        float lo=a[i]-p->size[i],hi=a[i]+p->size[i];
        if(z*b[i]-lo*depth<=radius*hypotf(z,lo) ||
           hi*depth-z*b[i]<=radius*hypotf(z,hi))return NO;
    }
    return YES;
}

// Keep index locality from the mesh builder. One broad draw of a street or a
// ridge can extend behind the camera and waste most of the vertex budget.
// Bound consecutive triangle pages at load time, then submit only visible
// runs. No allocation, triangle sorting, or readback on the playback thread.
typedef struct {simd_float3 center,extent;unsigned start,count;} NRIndexPage;

// The same six camera planes serve all pages. Testing the extents instead
// of a bounding sphere matters for streets, façades and long sloping rails.
typedef struct { simd_float3 n[6], absolute[6]; float d[6]; } NRFrustum;
static inline NRFrustum meshFrustum(NRShot s){
    simd_float3 f=s.forward.xyz,r=s.right.xyz*s.projection.x,u=s.up.xyz*s.projection.y;
    NRFrustum result={.n={f,-f,f+r,f-r,f+u,f-u},.d={-s.projection.z,s.projection.w}};
    for(int i=0;i<6;i++){
        result.absolute[i]=simd_abs(result.n[i]);
        result.d[i]-=simd_dot(result.n[i],s.eye.xyz);
    }
    return result;
}
static inline BOOL meshPageVisible(const NRFrustum *f, const NRInstance *o, const NRIndexPage *page){
    simd_float3 center=o->position.xyz+page->center*o->size.xyz;
    simd_float3 extent=page->extent*simd_abs(o->size.xyz);
    for(int i=0;i<6;i++){
        if(simd_dot(f->n[i],center)+simd_dot(f->absolute[i],extent)+f->d[i]<0)return NO;
    }
    return YES;
}
static NSData *meshPages(id<MTLBuffer> clip){
    const uint32_t *h=clip.contents,*indices=h+4;
    if(h[2]!=1||h[1]<6144||h[1]%3)return nil;
    const int16_t *pose=(const int16_t *)(indices+h[1]+h[0]);
    NSMutableData *out=[NSMutableData data];
    for(unsigned i=0;i<h[1];i+=1536){
        simd_float3 lo={INFINITY,INFINITY,INFINITY},hi=-lo;
        unsigned end=MIN(i+1536,h[1]);
        for(unsigned k=i;k<end;k++){
            if(indices[k]>=h[0])return nil;
            const int16_t *p=pose+8*indices[k];
            simd_float3 v={p[0],p[1],p[2]};
            lo=simd_min(v,lo);hi=simd_max(v,hi);
        }
        NRIndexPage page={(lo+hi)/16384.f,(hi-lo)/16384.f+.001f,i,end-i};
        [out appendBytes:&page length:sizeof(page)];
    }
    return out;
}
