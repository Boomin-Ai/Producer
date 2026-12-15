// Sony Technical Summary for S-Gamut3.Cine/S-Log3, Appendix 1 and 2.
// https://pro.sony/s3/cms-static-content/uploadfile/06/1237494271406.pdf
// Opt-in. AVFoundation delivers expanded RGB from video-range camera input.
// Undo that expansion before decoding S-Log3. Work in linear light for the
// D65 primary conversion. Apply exposure in stops before the SDR highlight shoulder.
"inline float3 producer_slog3(float3 rgb, float gain) {\n"
"  float3 code=rgb*876.0f+64.0f;\n"
"  float3 cine=select((code-95.0f)*(0.01125f/76.21029469f),\n"
"    0.19f*pow(float3(10.0f),(code-420.0f)/261.5f)-0.01f, code>=171.21029469f);\n"
"  float3 linear709=float3(dot(cine,float3(1.62694741f,-0.54013854f,-0.08680887f)),\n"
"    dot(cine,float3(-0.17851553f,1.41794093f,-0.23942540f)),\n"
"    dot(cine,float3(-0.04443612f,-0.19591997f,1.24035608f)));\n"
"  linear709=max(linear709*gain,float3(0.0f));\n"
"  float3 shoulder=max(linear709-0.4f,float3(0.0f));\n"
"  linear709=min(linear709,float3(0.4f))+(0.6f*shoulder)/(0.6f+shoulder);\n"
"  return select(linear709*4.5f,1.099f*pow(linear709,float3(0.45f))-0.099f,linear709>=0.018f);\n"
"}\n"
