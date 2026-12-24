// The same pinhole camera drives every surface and its mirrored rays.
// Producer supplies the camera basis once per frame, including the lens.
let origin = select(vec3<f32>(0.,0.,3.),frame.cameraEye.xyz,frame.cameraEye.w>0.);
let sideAxis = frame.cameraRight;
let topAxis = frame.cameraUp.xyz;
let off = (uv-.5)*vec2<f32>(frame.info.x/frame.info.y,-1.)*(2.*sideAxis.w);
let sight = sideAxis.xyz*off.x+topAxis*off.y-cross(sideAxis.xyz,topAxis);
