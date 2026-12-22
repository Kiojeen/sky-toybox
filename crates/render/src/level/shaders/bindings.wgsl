// What every pass of the level renderer reads, with `common.wgsl`.
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var samp: sampler;
@group(0) @binding(2) var<storage, read> objects: array<Object>;
@group(0) @binding(3) var<storage, read> layers: array<Layer>;
// The luminance the eye was used to at the end of the last frame, log2 in red (u_averageLum).
@group(0) @binding(4) var adapted: texture_2d<f32>;
