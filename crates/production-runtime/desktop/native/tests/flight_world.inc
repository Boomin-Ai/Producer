// Load a trusted local Studio source directory. Only bundled shaders run here.
static NSString *studioDir, *binDir, *studioID, *title;
static void *caches[2];
static int outputPass, loopFrames,ridePass;
static NSArray *rideObjects;
typedef struct {int frame;simd_float3 eye,aim;float fov;} FlightKey;
static FlightKey route[18000];
static int keyCount;

static NSData *readBytes(NSString *path){
    NSError *error=nil;
    NSData *bytes=[NSData dataWithContentsOfFile:path options:NSDataReadingMappedIfSafe error:&error];
    if(!bytes.length)fail(@"Could not read %@ (%@)",path,error.localizedDescription?:@"empty file");
    return bytes;
}
static NSDictionary *readStudioJSON(NSString *name){
    NSError *error=nil;
    id data=[NSJSONSerialization JSONObjectWithData:readBytes([studioDir stringByAppendingPathComponent:name])
                                          options:NSJSONReadingMutableContainers error:&error];
    if(![data isKindOfClass:NSDictionary.class])fail(@"Invalid %@ (%@)",name,error.localizedDescription?:@"object required");
    return data;
}
static NSString *flightShader(NSString *name){
    NSData *text=readBytes([binDir stringByAppendingPathComponent:[name stringByAppendingPathExtension:@"metal"]]);
    NSString *str=[[NSString alloc] initWithData:text encoding:NSUTF8StringEncoding];
    if(!str)fail(@"Invalid shader %@",name);
    return str;
}
static NSData *asset(NSString *file){
    if(![file isKindOfClass:NSString.class] || !file.length || ![file.lastPathComponent isEqual:file] ||
        [file isEqual:@"."] || [file isEqual:@".."])fail(@"Invalid asset name %@",file);
    return readBytes([[studioDir stringByAppendingPathComponent:@"assets"] stringByAppendingPathComponent:file]);
}
static NSData *loadImage(NSString *name,NRText *spec){
    NSString *file=[name hasSuffix:@".png"]?name:[name stringByAppendingPathExtension:@"png"];
    NSBitmapImageRep *image=[NSBitmapImageRep imageRepWithData:asset(file)];
    NSInteger w=image.pixelsWide,h=image.pixelsHigh;
    if(w<=0||h<=0||w>4096||h>4096||w*h>8388608)fail(@"Invalid image %@",file);
    NSMutableData *rgba=[NSMutableData dataWithLength:w*h*4];
    CGColorSpaceRef space=CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx=CGBitmapContextCreate(rgba.mutableBytes,w,h,8,w*4,space,(CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    if(!ctx)fail(@"Failed to decode %@",file);
    CGContextDrawImage(ctx,CGRectMake(0,0,w,h),image.CGImage);
    CGContextRelease(ctx);CGColorSpaceRelease(space);
    *spec=(NRText){.rgba=rgba.bytes,.width=(uint32_t)w,.height=(uint32_t)h};
    return rgba;
}
static BOOL vectorValid(id values){
    if(![values isKindOfClass:NSArray.class] || [values count]!=3)return NO;
    for(id n in values)if(![n isKindOfClass:NSNumber.class]||!isfinite([n floatValue]))return NO;
    return YES;
}
static void readRoute(void){
    NSDictionary *run=readStudioJSON(@"camera-run.json");
    NSDictionary *cues=run[@"cues"],*schedule=run[@"schedule"];
    if(![cues isKindOfClass:NSDictionary.class]||!cues.count)fail(@"Expected camera-run.json cues");
    BOOL byFrame=schedule.count>0;
    NSArray *keys=[(byFrame?schedule:cues).allKeys sortedArrayUsingComparator:^NSComparisonResult(NSString *a,NSString *b){
        return [@(a.integerValue) compare:@(b.integerValue)];
    }];
    if(keys.count>18000)fail(@"Route longer than ten minutes");
    for(NSString *s in keys){
        NSString *key=byFrame?[schedule[s] description]:s;
        NSDictionary *cam=cues[key][@"camera"];
        NSInteger frame=byFrame?s.integerValue:lround(s.doubleValue*.03);
        if(frame<0||frame>=18000||(keyCount&&route[keyCount-1].frame>=frame)||
            !vectorValid(cam[@"eye"])||!vectorValid(cam[@"target"])||
            !([cam[@"fov"] floatValue]>0 && [cam[@"fov"] floatValue]<180))fail(@"Invalid camera cue %@",key);
        route[keyCount++]=(FlightKey){(int)frame,vector3(cam[@"eye"]),vector3(cam[@"target"]),[cam[@"fov"] floatValue]};
    }
    loopFrames=route[keyCount-1].frame+1;
    if([run[@"durationFrames"] intValue]>=loopFrames&&[run[@"durationFrames"] intValue]<=18000)
        loopFrames=[run[@"durationFrames"] intValue];
}
static NRDraw poseAt(int frame){
    // Integer schedule keys avoid rounding every other cue by 1/3 ms.
    int lo=0,hi=keyCount-1;
    while(hi-lo>1){int mid=(lo+hi)/2;if(route[mid].frame<=frame)lo=mid;else hi=mid;}
    FlightKey a=route[lo],b=route[hi];
    float u=(lo==hi)?0:fmaxf(0,fminf(1,(float)(frame-a.frame)/(b.frame-a.frame)));
    u=u*u*(3-2*u);
    float t=frame/30.f;
    NRDraw d={.kind=5,.source=outputPass,.accent={0,0,t,t},.opacity=1};
    // Match visuals/camera.rs, including shortest yaw, fixed tripods and exact endpoints.
    simd_float3 eye=u>=1?b.eye:a.eye,aim=u>=1?b.aim:a.aim;
    BOOL tripod=simd_all(a.eye==b.eye);
    if(u>0 && u<1 && !(tripod && simd_all(a.aim==b.aim))){
        simd_float3 da=a.eye-a.aim,db=b.eye-b.aim;
        float h0=hypotf(da.x,da.z),h1=hypotf(db.x,db.z);
        float yaw=atan2f(da.x,da.z),pitch=atan2f(da.y,h0),radius=hypotf(h0,da.y);
        float delta=fmodf(atan2f(db.x,db.z)-yaw+M_PI,2*M_PI);
        yaw+=u*((delta<0?delta+2*M_PI:delta)-M_PI);
        pitch+=u*(atan2f(db.y,h1)-pitch);
        radius+=u*(hypotf(h1,db.y)-radius);
        simd_float3 offset=radius*(simd_float3){cosf(pitch)*sinf(yaw),sinf(pitch),cosf(pitch)*cosf(yaw)};
        if(tripod)aim=eye-offset;
        else{aim=a.aim+(b.aim-a.aim)*u;eye=aim+offset;}
    }
    for(int j=0;j<3;j++){d.color[j]=eye[j];d.color_to[j]=aim[j];}
    d.color[3]=a.fov+u*(b.fov-a.fov);
    return d;
}

static void validateClip(NSData *clip,NSString *file){
    const uint32_t *header=clip.bytes;
    if(clip.length<16)fail(@"Missing clip header in %@",file);
    uint64_t v=header[0],n=header[1],poses=header[2];
    if(v<3||v>65535||n<3||n>300000||n%3||!poses||poses>600||!header[3]||header[3]>120||
       clip.length!=16+4*n+v*(4+poses*16))fail(@"Invalid clip size or frame rate in %@",file);
    for(unsigned i=0;i<n;i++)if(header[i+4]>=v)fail(@"Out of range triangle index in %@",file);
}
static void loadStudio(void){
    NSDictionary *doc=readStudioJSON(@"studio.json");
    studioID=doc[@"id"]?:studioDir.lastPathComponent;
    title=doc[@"title"]?:studioID;
    NSDictionary *nodes=doc[@"design"][@"scene"][@"objects"],*geometry=nil,*water=nil,*sky=nil;
    NSString *geoKey=nil;
    for(NSString *name in nodes){
        NSDictionary *node=nodes[name];
        if([node[@"render"][@"kind"] isEqual:@"geometry"]){
            if(geometry)fail(@"Expected one geometry pass");
            geometry=node;geoKey=name;
        }
    }
    NSMutableDictionary *scene=geometry[@"render"][@"scene"];
    NSArray *objects=scene[@"objects"];
    if(!objects.count||objects.count>NR_GEOMETRY_OBJECTS)fail(@"Expected a geometry pass with 1–%u objects",NR_GEOMETRY_OBJECTS);
    for(NSDictionary *input in geometry[@"inputs"])
        if([input[@"kind"] isEqual:@"pass"])water=nodes[input[@"id"]];
    for(NSDictionary *node in nodes.allValues){
        if(![node[@"render"][@"kind"] isEqual:@"surface"])continue;
        for(NSDictionary *input in node[@"inputs"])
            if([input[@"kind"] isEqual:@"pass"]&&[input[@"id"] isEqual:geoKey])sky=node;
    }
    NSMutableDictionary *buffers=[NSMutableDictionary new];
    BOOL needsWater=NO;
    // Keep descriptors alive through both cache preparations. Each native
    // archive takes its own duplicate. Never trust an fd from studio JSON.
    __attribute__((objc_precise_lifetime)) NSMutableDictionary *districts=[NSMutableDictionary new];
    NSUInteger uniqueClipBytes=0,districtBytes=0;
    NSUInteger i=0;
    for(NSMutableDictionary *o in objects){
        NSUInteger slot=i++;
        if([o[@"input"] intValue]==1||[o[@"reflection"][@"input"] intValue]==1)needsWater=YES;
        for(NSString *attr in @[@"position",@"scale",@"rotation",@"color"])
            if(!vectorValid(o[attr]))fail(@"Invalid %@ on %@",attr,o[@"id"]);
        [o removeObjectForKey:@"streamFd"];
        if(![o[@"mesh"] isKindOfClass:NSDictionary.class])continue;
        NSDictionary *stream=o[@"mesh"][@"streamClip"];
        if(stream){
            NSString *digest=stream[@"digest"];
            if(![digest isKindOfClass:NSString.class] || digest.length!=64 ||
               [digest rangeOfCharacterFromSet:[[NSCharacterSet characterSetWithCharactersInString:@"0123456789abcdef"] invertedSet]].location!=NSNotFound)
                fail(@"Invalid district address");
            NSFileHandle *file=districts[digest];
            if(!file){
                NSString *name=[digest stringByAppendingPathExtension:@"vclip"];
                NSString *path=[[studioDir stringByAppendingPathComponent:@"assets"] stringByAppendingPathComponent:name];
                int fd=open(path.fileSystemRepresentation,O_RDONLY|O_CLOEXEC|O_NOFOLLOW|O_NONBLOCK);
                struct stat st;
                if(fd<0 || fstat(fd,&st) || !S_ISREG(st.st_mode) || st.st_size<32768 ||
                   st.st_size>32*1024*1024 || st.st_size>160*1024*1024-districtBytes)
                    fail(@"Invalid or oversized district %@",name);
                districtBytes+=st.st_size;
                file=[[NSFileHandle alloc] initWithFileDescriptor:fd closeOnDealloc:YES];
                districts[digest]=file;
            }
            o[@"mesh"]=@"vertexClip";
            o[@"streamFd"]=@(file.fileDescriptor);
            o[@"directory"]=stream[@"directory"];
            continue;
        }
        NSDictionary *clip=o[@"mesh"][@"vertexClip"];
        if(!clip)fail(@"Expected a vertexClip mesh on %@",o[@"id"]);
        NSString *file=doc[@"geometry"][o[@"id"]]?:[clip[@"digest"] stringByAppendingPathExtension:@"vclip"];
        o[@"phase"]=clip[@"phase"]?:@0;
        o[@"mesh"]=@"vertexClip";
        if(buffers[file])o[@"sharedBuffer"]=buffers[file];
        else @autoreleasepool{
            NSData *bytes=asset(file);
            if(bytes.length>NR_GEOMETRY_CLIP_BYTES-uniqueClipBytes)fail(@"World vertex clips exceed 64 MiB");
            uniqueClipBytes+=bytes.length;
            validateClip(bytes,file);
            o[@"vertices"]=[bytes base64EncodedStringWithOptions:0];
            buffers[file]=@(slot);
        }
    }
    if(!needsWater)water=nil;
    NSString *probeName=scene[@"environment"]?:doc[@"images"][@"environment"];
    if([probeName isKindOfClass:NSString.class]){
        NRText size={0};
        NSData *probe=loadImage(doc[@"images"][probeName]?:probeName,&size);
        scene[@"probe"]=@{@"width":@(size.width),@"height":@(size.height),@"pixels":[probe base64EncodedStringWithOptions:0]};
    }
    NRText images[2]={0};
    __attribute__((objc_precise_lifetime)) NSData *cloud=nil;
    if((water||sky)&&doc[@"images"][@"clouds"])cloud=loadImage(doc[@"images"][@"clouds"],&images[0]);
    __attribute__((objc_precise_lifetime)) NSData *poster=nil;
    if(doc[@"images"][@"billboard"])poster=loadImage(doc[@"images"][@"billboard"],&images[1]);
    int texture=cloud?8:-1;
    NSData *data=[NSJSONSerialization dataWithJSONObject:scene options:0 error:nil];
    NSString *json=[[NSString alloc]initWithData:data encoding:NSUTF8StringEncoding];
    NSString *metal=flightShader(@"geometry");
    NSString *lake=water?flightShader(@"flight-water"):nil;
    BOOL night=[scene[@"lightColor"][1] floatValue]<.45f;
    BOOL detail=[sky[@"render"][@"shader"] containsString:@"let grain="];
    NSString *effect=sky?flightShader(night?@"flight-night":detail?@"flight-detail":@"flight-sky"):nil;
    if(!night && vectorValid(scene[@"lightDirection"])){
        simd_float3 sun=simd_normalize(vector3(scene[@"lightDirection"]));
        NSString *literal=[NSString stringWithFormat:@"float3(%.7ff,%.7ff,%.7ff)",sun.x,sun.y,sun.z];
        effect=[effect stringByReplacingOccurrencesOfString:@"float3(-.8f,.66f,-.45f)" withString:literal];
    }
    NSArray *zenith=sky[@"properties"][@"zenith"];
    if(!vectorValid(zenith))zenith=@[@.045,@.296,@.592];
    NRGraphSpec passes[3]={0};
    int n=0;
    if(water)passes[n++]=(NRGraphSpec){.source=lake.UTF8String,.entry="effect",.inputs={texture,-1}};
    int g=n;
    passes[n++]=(NRGraphSpec){.source=metal.UTF8String,.geometry=json.UTF8String,.inputs={-1,poster?9:(water?136:-1)}};
    if(sky)passes[n++]=(NRGraphSpec){.source=effect.UTF8String,.entry="effect",.inputs={136+g,texture},
        .params={[zenith[0] floatValue],[zenith[1] floatValue],[zenith[2] floatValue]}};
    outputPass=n-1;
    for(int k=0;k<2;k++){
        for(int j=0;j<n;j++){passes[j].width=widths[k];passes[j].height=heights[k];}
        char error[4096]={};
        caches[k]=nr_text_cache(images,poster?2:(cloud?1:0),passes,n,error,sizeof(error));
        if(!caches[k])fail(@"Cannot prepare %@, %dx%d. %s",studioID,widths[k],heights[k],error);
    }
    NRVisualResources *resources=(__bridge NRVisualResources*)caches[0];
    rideObjects=objects;ridePass=g;
    NRGeometry *geo=resources.passes[g]->geometry;
    unsigned reduced=0;
    for(unsigned slot=0;slot<NR_GEOMETRY_OBJECTS;slot++)if(geo->coarse[slot])reduced++;
    printf("%s: %lu objects, %lu resident meshes, %lu disk districts, %u with alternate indices, %d camera cues, %d frames, %s%s%s\n",
        studioID.UTF8String,(unsigned long)objects.count,(unsigned long)geo->imported.count,(unsigned long)districts.count,reduced,keyCount,loopFrames,
        water?"water + ":"","geometry",!sky?"":night?" + night":detail?" + detail":" + sky");
    fflush(stdout);
}
