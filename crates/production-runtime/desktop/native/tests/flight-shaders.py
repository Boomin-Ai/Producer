"""Translate the bundled local surface templates for the Clang-only harness."""
from pathlib import Path
import re,sys
root=Path(__file__).resolve().parents[5]/'scripts/authoring/native-stage'
for file,name in [('lake','water'),('highland','sky'),('highland-detail','detail'),('nocturne','night')]:
 s=(root/(file+'.wgsl')).read_text()
 zenith='float3(.02,.04,.115)' if name=='night' else 'frame.params.xyz'
 s=s.replace('{{sky.zenith}}',zenith).replace('let ','auto ').replace('inverseSqrt','rsqrt')
 s=re.sub(r'vec(\d)<f32>',r'float\1',s)
 s=re.sub(r'textureSampleLevel\((input[01]),linear_sampler,(.*?),0\.\)',r'\1.sample(linear_sampler,\2,level(0.0f))',s)
 s=re.sub(r'(?<!\w)(\d+\.\d*|\.\d+)(?!\w)',r'\1f',s)
 s=s.replace('select(', 'choose(')
 Path(sys.argv[1],f'flight-{name}.metal').write_text('''#include <metal_stdlib>
using namespace metal;
struct Frame {float4 info,params,controls,pan,dj,cameraEye,cameraTarget,cameraRight,cameraUp,stageLook;};
inline float3 choose(float3 a,float3 b,bool c){return c?b:a;}
fragment float4 effect(float4 position [[position]],constant Frame& frame [[buffer(0)]],
texture2d<float> input0 [[texture(0)]],texture2d<float> input1 [[texture(1)]],sampler linear_sampler [[sampler(0)]]) {
float2 uv=position.xy/frame.info.xy;
'''+s+'}\n')
